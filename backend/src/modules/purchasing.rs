use super::{common::*, fulfillment::*};
use crate::{audit, auth::Auth, db::{self, Tx}, error::*, state::AppState, util::*};
use axum::{extract::{Path, Query as AxQuery, State}, http::StatusCode, routing::{get, post}, Json, Router};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use uuid::Uuid;

pub async fn po_send(tx: &mut Tx, po: Uuid) -> AppResult<()> {
    let (status, supplier, order, no): (String, Uuid, Option<Uuid>, String) = sqlx::query_as("SELECT status, supplier_id, order_id, po_no FROM purchase_orders WHERE id = $1 FOR UPDATE").bind(po).fetch_one(&mut **tx).await?;
    if status != "draft" { return Err(conflict("Only draft purchase orders can be sent")); }
    sqlx::query("UPDATE purchase_orders SET status = 'sent', sent_at = now() WHERE id = $1").bind(po).execute(&mut **tx).await?;
    let user: Option<Uuid> = sqlx::query_scalar("SELECT user_id FROM supplier_profiles WHERE id = $1").bind(supplier).fetch_one(&mut **tx).await?;
    let tenant: Uuid = sqlx::query_scalar("SELECT app_tenant()").fetch_one(&mut **tx).await?;
    if let Some(u) = user { notify_user(tx, u, Some(tenant), "purchase_order", "New purchase order", &no, "/supplier/purchase-orders").await?; }
    if let Some(o) = order { sqlx::query("UPDATE customer_orders SET status = 'processing' WHERE id = $1 AND status = 'confirmed'").bind(o).execute(&mut **tx).await?; }
    Ok(())
}

pub async fn po_shipped_effects(tx: &mut Tx, po: Uuid, carrier: Option<&str>, tracking: Option<&str>, by: Option<Uuid>) -> AppResult<()> {
    let (kind, order, supplier): (String, Option<Uuid>, Uuid) = sqlx::query_as("SELECT fulfillment_type, order_id, supplier_id FROM purchase_orders WHERE id = $1").bind(po).fetch_one(&mut **tx).await?;
    if kind == "dropship" {
        let order = order.ok_or_else(|| conflict("Dropship purchase order has no customer order"))?;
        let items: Vec<(Uuid, i32)> = sqlx::query_as("SELECT l.order_item_id, l.qty FROM order_item_po_links l JOIN purchase_order_items pi ON pi.id = l.po_item_id WHERE pi.po_id = $1").bind(po).fetch_all(&mut **tx).await?;
        fulfill_items(tx, order, &items, carrier, tracking, Some(supplier), Some(po), "shipped", by).await?;
        ensure_payable(tx, po).await?;
        let tenant: Uuid = sqlx::query_scalar("SELECT app_tenant()").fetch_one(&mut **tx).await?;
        notify_owner(tx, tenant, "shipment", "Supplier shipped an order", tracking.unwrap_or("No tracking number"), "/app/shipments").await?;
    }
    Ok(())
}

async fn remaining_for_item(tx: &mut Tx, item: Uuid) -> AppResult<i32> {
    Ok(sqlx::query_scalar("SELECT i.qty - coalesce((SELECT sum(l.qty) FROM order_item_po_links l JOIN purchase_order_items pi ON pi.id = l.po_item_id JOIN purchase_orders po ON po.id = pi.po_id WHERE l.order_item_id = i.id AND po.status NOT IN ('cancelled','rejected')),0)::int FROM customer_order_items i WHERE i.id = $1").bind(item).fetch_one(&mut **tx).await?)
}

#[derive(Deserialize)]
struct Assign { order_item_id: Uuid, supplier_id: Uuid, qty: i32 }
#[derive(Deserialize, Default)]
struct PoFromOrder { assignments: Option<Vec<Assign>>, send: Option<bool>, notes: Option<String>, expected_date: Option<chrono::NaiveDate> }

async fn create_for_order(State(st): State<AppState>, a: Auth, Path(order): Path<Uuid>, body: Option<Json<PoFromOrder>>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("purchasing.create")?;
    let b = body.map(|j| j.0).unwrap_or_default();
    let send = b.send.unwrap_or(true);
    if send { a.require("purchasing.process")?; }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (status, ship_name, ship_phone, ship_address): (String, String, String, Value) = sqlx::query_as("SELECT status, ship_name, ship_phone, ship_address FROM customer_orders WHERE id = $1 FOR UPDATE").bind(order).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if !matches!(status.as_str(), "confirmed" | "processing" | "partially_shipped") { return Err(conflict("Confirm the order before sending it to suppliers")); }
    let mut plan: BTreeMap<Uuid, Vec<(Uuid, Uuid, i32)>> = BTreeMap::new();
    match b.assignments {
        Some(list) if !list.is_empty() => {
            for s in list {
                if s.qty <= 0 { return Err(invalid("Quantity must be positive")); }
                let (variant,): (Uuid,) = sqlx::query_as("SELECT variant_id FROM customer_order_items WHERE id = $1 AND order_id = $2").bind(s.order_item_id).bind(order).fetch_optional(&mut *tx).await?.ok_or_else(|| invalid("Item does not belong to this order"))?;
                plan.entry(s.supplier_id).or_default().push((s.order_item_id, variant, s.qty));
            }
        }
        _ => {
            let items: Vec<(Uuid, Uuid, String)> = sqlx::query_as("SELECT i.id, i.variant_id, i.sku FROM customer_order_items i JOIN product_variants v ON v.id = i.variant_id AND v.tenant_id = i.tenant_id JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE i.order_id = $1 AND p.inventory_method <> 'merchant' ORDER BY i.id").bind(order).fetch_all(&mut *tx).await?;
            let mut missing = vec![];
            for (item, variant, sku) in items {
                let rem = remaining_for_item(&mut tx, item).await?;
                if rem <= 0 { continue; }
                let sup: Option<Uuid> = sqlx::query_scalar("SELECT l.supplier_id FROM product_supplier_links l JOIN merchant_suppliers ms ON ms.supplier_id = l.supplier_id AND ms.tenant_id = l.tenant_id AND ms.is_active WHERE l.variant_id = $1 AND l.active ORDER BY l.is_preferred DESC, l.supplier_cost LIMIT 1").bind(variant).fetch_optional(&mut *tx).await?;
                match sup { Some(s) => plan.entry(s).or_default().push((item, variant, rem)), None => missing.push(sku) }
            }
            if !missing.is_empty() { return Err(conflict(format!("No active supplier is linked for: {}", missing.join(", ")))); }
        }
    }
    if plan.is_empty() { return Err(conflict("Nothing left to order from suppliers")); }
    let mut created = vec![];
    for (supplier, lines) in plan {
        let (terms, supplier_user): (i32, Option<Uuid>) = sqlx::query_as("SELECT ms.payment_terms_days, sp.user_id FROM merchant_suppliers ms JOIN supplier_profiles sp ON sp.id = ms.supplier_id WHERE ms.supplier_id = $1 AND ms.is_active").bind(supplier).fetch_optional(&mut *tx).await?.ok_or_else(|| invalid("Supplier is not linked to your business or is inactive"))?;
        let no = next_no(&mut tx, "po", "PO").await?;
        let po: Uuid = sqlx::query_scalar("INSERT INTO purchase_orders (po_no, supplier_id, order_id, fulfillment_type, submission_method, payment_terms_days, ship_to, notes, expected_date, created_by) VALUES ($1,$2,$3,'dropship',$4,$5,$6,$7,$8,$9) RETURNING id")
            .bind(&no).bind(supplier).bind(order).bind(if supplier_user.is_some() { "platform" } else { "manual" }).bind(terms).bind(json!({ "name": ship_name, "phone": ship_phone, "address": ship_address })).bind(&b.notes).bind(b.expected_date).bind(a.user.id).fetch_one(&mut *tx).await?;
        let mut total = Decimal::ZERO;
        for (item, variant, qty) in lines {
            if qty > remaining_for_item(&mut tx, item).await? { return Err(conflict("Quantity is more than what is left to order")); }
            let (sku, name, base_cost): (String, String, Decimal) = sqlx::query_as("SELECT sku, product_name || ' / ' || variant_name, unit_cost FROM customer_order_items WHERE id = $1").bind(item).fetch_one(&mut *tx).await?;
            let link: Option<(Decimal, Option<Uuid>, Option<String>)> = sqlx::query_as("SELECT supplier_cost, supplier_product_id, supplier_sku FROM product_supplier_links WHERE variant_id = $1 AND supplier_id = $2 AND active").bind(variant).bind(supplier).fetch_optional(&mut *tx).await?;
            let (cost, sp_id, sup_sku) = link.unwrap_or((base_cost, None, None));
            let line = cost * Decimal::from(qty);
            total += line;
            let po_item: Uuid = sqlx::query_scalar("INSERT INTO purchase_order_items (po_id, variant_id, supplier_product_id, product_name, sku, qty, unit_cost, line_total) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id")
                .bind(po).bind(variant).bind(sp_id).bind(name).bind(sup_sku.unwrap_or(sku)).bind(qty).bind(cost).bind(line).fetch_one(&mut *tx).await?;
            sqlx::query("INSERT INTO order_item_po_links (order_item_id, po_item_id, qty) VALUES ($1,$2,$3)").bind(item).bind(po_item).bind(qty).execute(&mut *tx).await?;
        }
        sqlx::query("UPDATE purchase_orders SET total_cost = $2 WHERE id = $1").bind(po).bind(total).execute(&mut *tx).await?;
        if send { po_send(&mut tx, po).await?; }
        audit::log(&mut tx, &a, "purchase_order.create", "purchase_order", Some(&po.to_string()), json!({ "po_no": no, "order_id": order, "supplier_id": supplier, "total": total, "sent": send })).await?;
        created.push(json!({ "id": po, "po_no": no, "supplier_id": supplier, "total_cost": total, "status": if send { "sent" } else { "draft" } }));
    }
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "purchase_orders": created }))))
}

#[derive(Deserialize)]
struct StockItem { variant_id: Uuid, qty: i32, unit_cost: Option<Decimal> }
#[derive(Deserialize)]
struct StockPo { supplier_id: Uuid, items: Vec<StockItem>, expected_date: Option<chrono::NaiveDate>, notes: Option<String>, send: Option<bool> }

async fn create_stock(State(st): State<AppState>, a: Auth, Json(b): Json<StockPo>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("purchasing.create")?;
    let send = b.send.unwrap_or(false);
    if send { a.require("purchasing.process")?; }
    if b.items.is_empty() { return Err(invalid("Add at least one item")); }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (terms, supplier_user): (i32, Option<Uuid>) = sqlx::query_as("SELECT ms.payment_terms_days, sp.user_id FROM merchant_suppliers ms JOIN supplier_profiles sp ON sp.id = ms.supplier_id WHERE ms.supplier_id = $1 AND ms.is_active").bind(b.supplier_id).fetch_optional(&mut *tx).await?.ok_or_else(|| invalid("Supplier is not linked to your business or is inactive"))?;
    let no = next_no(&mut tx, "po", "PO").await?;
    let po: Uuid = sqlx::query_scalar("INSERT INTO purchase_orders (po_no, supplier_id, fulfillment_type, submission_method, payment_terms_days, notes, expected_date, created_by) VALUES ($1,$2,'stock',$3,$4,$5,$6,$7) RETURNING id")
        .bind(&no).bind(b.supplier_id).bind(if supplier_user.is_some() { "platform" } else { "manual" }).bind(terms).bind(&b.notes).bind(b.expected_date).bind(a.user.id).fetch_one(&mut *tx).await?;
    let mut total = Decimal::ZERO;
    for it in &b.items {
        if it.qty <= 0 { return Err(invalid("Quantity must be positive")); }
        let (sku, name, cost): (String, String, Decimal) = sqlx::query_as("SELECT v.sku, p.name || ' / ' || v.name, coalesce((SELECT l.supplier_cost FROM product_supplier_links l WHERE l.variant_id = v.id AND l.supplier_id = $2 AND l.active), v.cost_price) FROM product_variants v JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE v.id = $1").bind(it.variant_id).bind(b.supplier_id).fetch_optional(&mut *tx).await?.ok_or_else(|| invalid("Unknown product variant"))?;
        let cost = it.unit_cost.unwrap_or(cost);
        if cost < Decimal::ZERO { return Err(invalid("Cost cannot be negative")); }
        let line = cost * Decimal::from(it.qty);
        total += line;
        sqlx::query("INSERT INTO purchase_order_items (po_id, variant_id, product_name, sku, qty, unit_cost, line_total) VALUES ($1,$2,$3,$4,$5,$6,$7)").bind(po).bind(it.variant_id).bind(name).bind(sku).bind(it.qty).bind(cost).bind(line).execute(&mut *tx).await?;
    }
    sqlx::query("UPDATE purchase_orders SET total_cost = $2 WHERE id = $1").bind(po).bind(total).execute(&mut *tx).await?;
    if send { po_send(&mut tx, po).await?; }
    audit::log(&mut tx, &a, "purchase_order.create", "purchase_order", Some(&po.to_string()), json!({ "po_no": no, "type": "stock", "total": total })).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": po, "po_no": no, "total_cost": total }))))
}

async fn list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("purchasing.view")?;
    let (page, per) = page_params(&q);
    let status = q.get("status").cloned().filter(|s| !s.is_empty());
    let supplier: Option<Uuid> = q.get("supplier_id").and_then(|v| v.parse().ok());
    let order: Option<Uuid> = q.get("order_id").and_then(|v| v.parse().ok());
    let term = q.get("q").filter(|s| !s.is_empty()).map(|s| format!("%{}%", esc_like(s)));
    let filt = "($1::text IS NULL OR po.status = $1) AND ($2::uuid IS NULL OR po.supplier_id = $2) AND ($3::uuid IS NULL OR po.order_id = $3) AND ($4::text IS NULL OR po.po_no ILIKE $4 OR sp.name ILIKE $4)";
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM purchase_orders po JOIN supplier_profiles sp ON sp.id = po.supplier_id WHERE {filt}")).bind(&status).bind(supplier).bind(order).bind(&term).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(&format!("SELECT to_jsonb(po) || jsonb_build_object('supplier', sp.name, 'order_no', o.order_no) FROM purchase_orders po JOIN supplier_profiles sp ON sp.id = po.supplier_id LEFT JOIN customer_orders o ON o.id = po.order_id WHERE {filt} ORDER BY po.created_at DESC LIMIT $5 OFFSET $6"))
        .bind(&status).bind(supplier).bind(order).bind(&term).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

pub async fn po_detail_json(tx: &mut Tx, id: Uuid) -> AppResult<Value> {
    sqlx::query_scalar(
        "SELECT to_jsonb(po) || jsonb_build_object('supplier', sp.name, 'supplier_registered', sp.user_id IS NOT NULL, 'order_no', o.order_no, \
         'items', (SELECT coalesce(jsonb_agg(to_jsonb(i) ORDER BY i.id), '[]') FROM purchase_order_items i WHERE i.po_id = po.id), \
         'shipments', (SELECT coalesce(jsonb_agg(to_jsonb(s) ORDER BY s.created_at), '[]') FROM shipments s WHERE s.po_id = po.id), \
         'payable', (SELECT to_jsonb(p) FROM payables p WHERE p.po_id = po.id)) \
         FROM purchase_orders po JOIN supplier_profiles sp ON sp.id = po.supplier_id LEFT JOIN customer_orders o ON o.id = po.order_id WHERE po.id = $1").bind(id).fetch_optional(&mut **tx).await?.ok_or(AppError::NotFound)
}

async fn detail(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    a.require("purchasing.view")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v = po_detail_json(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct PoTransition { to: String, reason: Option<String>, carrier: Option<String>, tracking_no: Option<String> }

async fn transition(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<PoTransition>) -> AppResult<Json<Value>> {
    a.require("purchasing.process")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (status, registered): (String, bool) = sqlx::query_as("SELECT po.status, sp.user_id IS NOT NULL FROM purchase_orders po JOIN supplier_profiles sp ON sp.id = po.supplier_id WHERE po.id = $1 FOR UPDATE OF po").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    let to = b.to.as_str();
    let ok = match (status.as_str(), to) {
        ("draft", "sent") | ("draft", "cancelled") | ("sent", "cancelled") | ("accepted", "cancelled") | ("received", "closed") => true,
        ("sent", "accepted") | ("sent", "rejected") | ("accepted", "shipped") => !registered,
        _ => false,
    };
    if !ok { return Err(conflict(if registered && matches!(to, "accepted" | "rejected" | "shipped") { "The supplier updates this status from their own account".to_string() } else { format!("A {status} purchase order cannot move to {to}") })); }
    match to {
        "sent" => po_send(&mut tx, id).await?,
        "shipped" => {
            sqlx::query("UPDATE purchase_orders SET status = 'shipped', shipped_at = now() WHERE id = $1").bind(id).execute(&mut *tx).await?;
            po_shipped_effects(&mut tx, id, b.carrier.as_deref(), b.tracking_no.as_deref(), Some(a.user.id)).await?;
        }
        _ => {
            if to == "rejected" && b.reason.as_deref().map(|r| r.trim().is_empty()).unwrap_or(true) { return Err(invalid("A reason is required")); }
            sqlx::query("UPDATE purchase_orders SET status = $2, rejected_reason = CASE WHEN $2 = 'rejected' THEN $3 ELSE rejected_reason END, accepted_at = CASE WHEN $2 = 'accepted' THEN now() ELSE accepted_at END WHERE id = $1").bind(id).bind(to).bind(&b.reason).execute(&mut *tx).await?;
        }
    }
    audit::log(&mut tx, &a, "purchase_order.status_changed", "purchase_order", Some(&id.to_string()), json!({ "from": status, "to": to, "reason": b.reason })).await?;
    let v = po_detail_json(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn shipments_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("shipments.view")?;
    let (page, per) = page_params(&q);
    let status = q.get("status").cloned().filter(|s| !s.is_empty());
    let term = q.get("q").filter(|s| !s.is_empty()).map(|s| format!("%{}%", esc_like(s)));
    let filt = "($1::text IS NULL OR s.status = $1) AND ($2::text IS NULL OR s.shipment_no ILIKE $2 OR s.tracking_no ILIKE $2 OR o.order_no ILIKE $2)";
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM shipments s LEFT JOIN customer_orders o ON o.id = s.order_id WHERE {filt}")).bind(&status).bind(&term).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(&format!("SELECT to_jsonb(s) || jsonb_build_object('order_no', o.order_no, 'supplier', sp.name, 'po_no', po.po_no, 'events', (SELECT coalesce(jsonb_agg(to_jsonb(e) ORDER BY e.at), '[]') FROM shipment_events e WHERE e.shipment_id = s.id)) FROM shipments s LEFT JOIN customer_orders o ON o.id = s.order_id LEFT JOIN supplier_profiles sp ON sp.id = s.supplier_id LEFT JOIN purchase_orders po ON po.id = s.po_id WHERE {filt} ORDER BY s.created_at DESC LIMIT $3 OFFSET $4"))
        .bind(&status).bind(&term).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

#[derive(Deserialize)]
struct ShipUpdate { status: Option<String>, carrier: Option<String>, tracking_no: Option<String>, note: Option<String> }

async fn shipment_update(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<ShipUpdate>) -> AppResult<Json<Value>> {
    a.require("shipments.edit")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    update_shipment(&mut tx, id, b.status.as_deref(), b.carrier.as_deref(), b.tracking_no.as_deref(), b.note.as_deref(), Some(a.user.id), true).await?;
    audit::log(&mut tx, &a, "shipment.updated", "shipment", Some(&id.to_string()), json!({ "status": b.status, "tracking_no": b.tracking_no })).await?;
    let v: Value = sqlx::query_scalar("SELECT to_jsonb(s) FROM shipments s WHERE id = $1").bind(id).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(v))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/m/orders/{id}/purchase-orders", post(create_for_order))
        .route("/m/purchase-orders", get(list).post(create_stock))
        .route("/m/purchase-orders/{id}", get(detail))
        .route("/m/purchase-orders/{id}/transition", post(transition))
        .route("/m/shipments", get(shipments_list))
        .route("/m/shipments/{id}", axum::routing::patch(shipment_update))
}
