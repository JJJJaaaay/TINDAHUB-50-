use super::{common::*, fulfillment::*};
use crate::{audit, auth::Auth, db, error::*, state::AppState, util::*};
use axum::{extract::{Path, Query as AxQuery, State}, http::StatusCode, routing::{get, patch, post}, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Deserialize)]
struct RecvLine { po_item_id: Uuid, qty: i32 }
#[derive(Deserialize)]
struct RecvReq { po_id: Uuid, location_id: Option<Uuid>, lines: Vec<RecvLine>, notes: Option<String> }

async fn receive(State(st): State<AppState>, a: Auth, Json(b): Json<RecvReq>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("warehouse.process")?;
    if b.lines.is_empty() { return Err(invalid("Add at least one line")); }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (status, kind, method): (String, String, String) = sqlx::query_as("SELECT status, fulfillment_type, submission_method FROM purchase_orders WHERE id = $1 FOR UPDATE").bind(b.po_id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if kind != "stock" { return Err(conflict("Dropship purchase orders ship straight to the customer and are not received here")); }
    let ok = matches!(status.as_str(), "accepted" | "shipped") || (status == "sent" && method == "manual");
    if !ok { return Err(conflict(format!("A {status} purchase order cannot be received"))); }
    let loc = match b.location_id { Some(l) => l, None => default_location(&mut tx, "receiving").await? };
    let no = next_no(&mut tx, "receipt", "GRN").await?;
    let rid: Uuid = sqlx::query_scalar("INSERT INTO goods_receipts (receipt_no, po_id, location_id, notes, received_by) VALUES ($1,$2,$3,$4,$5) RETURNING id").bind(&no).bind(b.po_id).bind(loc).bind(&b.notes).bind(a.user.id).fetch_one(&mut *tx).await?;
    for l in &b.lines {
        if l.qty <= 0 { return Err(invalid("Quantity must be positive")); }
        let (variant, qty, got): (Uuid, i32, i32) = sqlx::query_as("SELECT variant_id, qty, received_qty FROM purchase_order_items WHERE id = $1 AND po_id = $2 FOR UPDATE").bind(l.po_item_id).bind(b.po_id).fetch_optional(&mut *tx).await?.ok_or_else(|| invalid("Line does not belong to this purchase order"))?;
        if got + l.qty > qty { return Err(conflict("Received quantity is more than ordered")); }
        sqlx::query("UPDATE purchase_order_items SET received_qty = received_qty + $2 WHERE id = $1").bind(l.po_item_id).bind(l.qty).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO goods_receipt_items (receipt_id, po_item_id, variant_id, qty) VALUES ($1,$2,$3,$4)").bind(rid).bind(l.po_item_id).bind(variant).bind(l.qty).execute(&mut *tx).await?;
        if inventory_method(&mut tx, variant).await? == "merchant" { adjust_stock(&mut tx, variant, loc, l.qty, "receiving", Some("goods_receipt"), Some(rid), None, Some(a.user.id)).await?; }
    }
    let open: i64 = sqlx::query_scalar("SELECT count(*) FROM purchase_order_items WHERE po_id = $1 AND received_qty < qty").bind(b.po_id).fetch_one(&mut *tx).await?;
    if open == 0 {
        sqlx::query("UPDATE purchase_orders SET status = 'received', received_at = now() WHERE id = $1").bind(b.po_id).execute(&mut *tx).await?;
        ensure_payable(&mut tx, b.po_id).await?;
    }
    audit::log(&mut tx, &a, "wms.receive", "goods_receipt", Some(&rid.to_string()), json!({ "receipt_no": no, "po_id": b.po_id, "complete": open == 0 })).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": rid, "receipt_no": no, "po_complete": open == 0 }))))
}

async fn receipts_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("warehouse.view")?;
    let (page, per) = page_params(&q);
    let pending = q.get("pending_putaway").map(|v| v == "true").unwrap_or(false);
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM goods_receipts r WHERE ($1::boolean IS NOT TRUE OR r.status = 'received')").bind(pending).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(r) || jsonb_build_object('po_no', po.po_no, 'supplier', sp.name, 'location', l.code, 'items', (SELECT coalesce(jsonb_agg(jsonb_build_object('id', i.id, 'variant_id', i.variant_id, 'sku', pi.sku, 'name', pi.product_name, 'qty', i.qty, 'putaway_qty', i.putaway_qty) ORDER BY i.id), '[]') FROM goods_receipt_items i JOIN purchase_order_items pi ON pi.id = i.po_item_id WHERE i.receipt_id = r.id)) FROM goods_receipts r JOIN purchase_orders po ON po.id = r.po_id JOIN supplier_profiles sp ON sp.id = po.supplier_id JOIN warehouse_locations l ON l.id = r.location_id WHERE ($1::boolean IS NOT TRUE OR r.status = 'received') ORDER BY r.received_at DESC LIMIT $2 OFFSET $3")
        .bind(pending).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

#[derive(Deserialize)]
struct PutReq { receipt_item_id: Uuid, to_location_id: Uuid, qty: i32 }

async fn putaway(State(st): State<AppState>, a: Auth, Json(b): Json<PutReq>) -> AppResult<Json<Value>> {
    a.require("warehouse.process")?;
    if b.qty <= 0 { return Err(invalid("Quantity must be positive")); }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (rid, variant, qty, done, from): (Uuid, Uuid, i32, i32, Uuid) = sqlx::query_as("SELECT i.receipt_id, i.variant_id, i.qty, i.putaway_qty, r.location_id FROM goods_receipt_items i JOIN goods_receipts r ON r.id = i.receipt_id WHERE i.id = $1 FOR UPDATE OF i").bind(b.receipt_item_id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if done + b.qty > qty { return Err(conflict("Put-away quantity is more than what was received")); }
    let active: bool = sqlx::query_scalar("SELECT active FROM warehouse_locations WHERE id = $1").bind(b.to_location_id).fetch_optional(&mut *tx).await?.ok_or_else(|| invalid("Unknown location"))?;
    if !active { return Err(conflict("That location is not active")); }
    if inventory_method(&mut tx, variant).await? == "merchant" && from != b.to_location_id {
        adjust_stock(&mut tx, variant, from, -b.qty, "putaway", Some("goods_receipt"), Some(rid), None, Some(a.user.id)).await?;
        adjust_stock(&mut tx, variant, b.to_location_id, b.qty, "putaway", Some("goods_receipt"), Some(rid), None, Some(a.user.id)).await?;
    }
    sqlx::query("INSERT INTO putaways (receipt_item_id, to_location_id, qty, created_by) VALUES ($1,$2,$3,$4)").bind(b.receipt_item_id).bind(b.to_location_id).bind(b.qty).bind(a.user.id).execute(&mut *tx).await?;
    sqlx::query("UPDATE goods_receipt_items SET putaway_qty = putaway_qty + $2 WHERE id = $1").bind(b.receipt_item_id).bind(b.qty).execute(&mut *tx).await?;
    let open: i64 = sqlx::query_scalar("SELECT count(*) FROM goods_receipt_items WHERE receipt_id = $1 AND putaway_qty < qty").bind(rid).fetch_one(&mut *tx).await?;
    if open == 0 { sqlx::query("UPDATE goods_receipts SET status = 'put_away' WHERE id = $1").bind(rid).execute(&mut *tx).await?; }
    audit::log(&mut tx, &a, "wms.putaway", "goods_receipt_item", Some(&b.receipt_item_id.to_string()), json!({ "qty": b.qty, "to": b.to_location_id })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true, "receipt_complete": open == 0 })))
}

#[derive(Deserialize)]
struct PickReq { order_id: Uuid }

async fn pick_create(State(st): State<AppState>, a: Auth, Json(b): Json<PickReq>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("warehouse.create")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let status: String = sqlx::query_scalar("SELECT status FROM customer_orders WHERE id = $1 FOR UPDATE").bind(b.order_id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if !matches!(status.as_str(), "confirmed" | "processing" | "partially_shipped") { return Err(conflict("Only confirmed orders can be picked")); }
    if sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM pick_lists WHERE order_id = $1 AND status IN ('pending','picking','picked'))").bind(b.order_id).fetch_one(&mut *tx).await? { return Err(conflict("This order already has an open pick list")); }
    let items: Vec<(Uuid, Uuid, i32, i32)> = sqlx::query_as("SELECT i.id, i.variant_id, i.qty - i.shipped_qty - coalesce((SELECT sum(si.qty) FROM shipment_items si JOIN shipments s ON s.id = si.shipment_id WHERE si.order_item_id = i.id AND s.status IN ('pending','packed')),0)::int, 0 FROM customer_order_items i WHERE i.order_id = $1 AND i.qty > i.shipped_qty ORDER BY i.id").bind(b.order_id).fetch_all(&mut *tx).await?;
    let no = next_no(&mut tx, "pick", "PCK").await?;
    let pid: Uuid = sqlx::query_scalar("INSERT INTO pick_lists (pick_no, order_id, assigned_to) VALUES ($1,$2,$3) RETURNING id").bind(&no).bind(b.order_id).bind(a.user.id).fetch_one(&mut *tx).await?;
    let mut count = 0;
    for (item, variant, need, _) in items {
        if need <= 0 || inventory_method(&mut tx, variant).await? != "merchant" { continue; }
        let mut left = need;
        let locs: Vec<(Uuid, i32)> = sqlx::query_as("SELECT i.location_id, i.on_hand FROM inventory i JOIN warehouse_locations l ON l.id = i.location_id AND l.tenant_id = i.tenant_id WHERE i.variant_id = $1 AND l.kind = 'storage' AND i.on_hand > 0 ORDER BY i.on_hand DESC").bind(variant).fetch_all(&mut *tx).await?;
        for (loc, on_hand) in locs {
            if left == 0 { break; }
            let take = on_hand.min(left);
            sqlx::query("INSERT INTO pick_list_items (pick_list_id, order_item_id, variant_id, location_id, qty) VALUES ($1,$2,$3,$4,$5)").bind(pid).bind(item).bind(variant).bind(loc).bind(take).execute(&mut *tx).await?;
            left -= take; count += 1;
        }
        if left > 0 { return Err(conflict("Not enough stock in storage locations to pick this order")); }
    }
    if count == 0 { return Err(conflict("This order has no warehouse-managed items to pick")); }
    audit::log(&mut tx, &a, "wms.pick_list_created", "pick_list", Some(&pid.to_string()), json!({ "pick_no": no, "order_id": b.order_id })).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": pid, "pick_no": no }))))
}

async fn pick_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("warehouse.view")?;
    let status = q.get("status").cloned().filter(|s| !s.is_empty());
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(p) || jsonb_build_object('order_no', o.order_no, 'ship_name', o.ship_name, 'items', (SELECT coalesce(jsonb_agg(jsonb_build_object('id', i.id, 'sku', v.sku, 'name', oi.product_name || ' / ' || oi.variant_name, 'location', l.code, 'qty', i.qty, 'picked_qty', i.picked_qty) ORDER BY l.code), '[]') FROM pick_list_items i JOIN customer_order_items oi ON oi.id = i.order_item_id JOIN product_variants v ON v.id = i.variant_id JOIN warehouse_locations l ON l.id = i.location_id WHERE i.pick_list_id = p.id)) FROM pick_lists p JOIN customer_orders o ON o.id = p.order_id WHERE ($1::text IS NULL OR p.status = $1) ORDER BY p.created_at DESC LIMIT 100").bind(&status).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows })))
}

#[derive(Deserialize)]
struct PickLine { id: Uuid, picked_qty: i32 }
#[derive(Deserialize)]
struct PickDo { lines: Vec<PickLine> }

async fn pick_do(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<PickDo>) -> AppResult<Json<Value>> {
    a.require("warehouse.process")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let status: String = sqlx::query_scalar("SELECT status FROM pick_lists WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if !matches!(status.as_str(), "pending" | "picking") { return Err(conflict("This pick list is already finished")); }
    for l in &b.lines {
        let n = sqlx::query("UPDATE pick_list_items SET picked_qty = $3 WHERE id = $1 AND pick_list_id = $2 AND $3 >= 0 AND $3 <= qty").bind(l.id).bind(id).bind(l.picked_qty).execute(&mut *tx).await?.rows_affected();
        if n == 0 { return Err(invalid("Invalid pick line or quantity")); }
    }
    let open: i64 = sqlx::query_scalar("SELECT count(*) FROM pick_list_items WHERE pick_list_id = $1 AND picked_qty < qty").bind(id).fetch_one(&mut *tx).await?;
    let new = if open == 0 { "picked" } else { "picking" };
    sqlx::query("UPDATE pick_lists SET status = $2 WHERE id = $1").bind(id).bind(new).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "status": new })))
}

#[derive(Deserialize, Default)]
struct PackReq { carrier: Option<String>, tracking_no: Option<String> }

async fn pack(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, body: Option<Json<PackReq>>) -> AppResult<Json<Value>> {
    a.require("warehouse.process")?;
    let b = body.map(|j| j.0).unwrap_or_default();
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (status, order): (String, Uuid) = sqlx::query_as("SELECT status, order_id FROM pick_lists WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if status != "picked" { return Err(conflict("Finish picking before packing")); }
    let items: Vec<(Uuid, i32)> = sqlx::query_as("SELECT order_item_id, sum(picked_qty)::int FROM pick_list_items WHERE pick_list_id = $1 GROUP BY order_item_id").bind(id).fetch_all(&mut *tx).await?;
    let ship = fulfill_items(&mut tx, order, &items, b.carrier.as_deref(), b.tracking_no.as_deref(), None, None, "packed", Some(a.user.id)).await?;
    sqlx::query("UPDATE pick_lists SET status = 'packed' WHERE id = $1").bind(id).execute(&mut *tx).await?;
    sqlx::query("UPDATE customer_orders SET status = 'processing' WHERE id = $1 AND status = 'confirmed'").bind(order).execute(&mut *tx).await?;
    audit::log(&mut tx, &a, "wms.packed", "pick_list", Some(&id.to_string()), json!({ "shipment_id": ship })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "shipment_id": ship })))
}

#[derive(Deserialize)]
struct TItem { variant_id: Uuid, qty: i32 }
#[derive(Deserialize)]
struct TransferReq { from_location_id: Uuid, to_location_id: Uuid, items: Vec<TItem>, notes: Option<String> }

async fn transfer_create(State(st): State<AppState>, a: Auth, Json(b): Json<TransferReq>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("warehouse.process")?;
    if b.from_location_id == b.to_location_id { return Err(invalid("Choose two different locations")); }
    if b.items.is_empty() { return Err(invalid("Add at least one item")); }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let no = next_no(&mut tx, "transfer", "TRF").await?;
    let id: Uuid = sqlx::query_scalar("INSERT INTO stock_transfers (transfer_no, from_location_id, to_location_id, notes, created_by) VALUES ($1,$2,$3,$4,$5) RETURNING id").bind(&no).bind(b.from_location_id).bind(b.to_location_id).bind(&b.notes).bind(a.user.id).fetch_one(&mut *tx).await?;
    for it in &b.items {
        if it.qty <= 0 { return Err(invalid("Quantity must be positive")); }
        sqlx::query("INSERT INTO stock_transfer_items (transfer_id, variant_id, qty) VALUES ($1,$2,$3)").bind(id).bind(it.variant_id).bind(it.qty).execute(&mut *tx).await?;
        adjust_stock(&mut tx, it.variant_id, b.from_location_id, -it.qty, "transfer", Some("stock_transfer"), Some(id), None, Some(a.user.id)).await?;
        adjust_stock(&mut tx, it.variant_id, b.to_location_id, it.qty, "transfer", Some("stock_transfer"), Some(id), None, Some(a.user.id)).await?;
    }
    audit::log(&mut tx, &a, "wms.transfer", "stock_transfer", Some(&id.to_string()), json!({ "transfer_no": no })).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id, "transfer_no": no }))))
}

async fn transfers_list(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    a.require("warehouse.view")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(t) || jsonb_build_object('from', f.code, 'to', d.code, 'items', (SELECT coalesce(jsonb_agg(jsonb_build_object('sku', v.sku, 'qty', i.qty)), '[]') FROM stock_transfer_items i JOIN product_variants v ON v.id = i.variant_id WHERE i.transfer_id = t.id)) FROM stock_transfers t JOIN warehouse_locations f ON f.id = t.from_location_id JOIN warehouse_locations d ON d.id = t.to_location_id ORDER BY t.created_at DESC LIMIT 100").fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows })))
}

#[derive(Deserialize)]
struct CountReq { location_id: Uuid, notes: Option<String> }

async fn count_create(State(st): State<AppState>, a: Auth, Json(b): Json<CountReq>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("warehouse.create")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let no = next_no(&mut tx, "count", "CC").await?;
    let id: Uuid = sqlx::query_scalar("INSERT INTO cycle_counts (count_no, location_id, notes, started_by) VALUES ($1,$2,$3,$4) RETURNING id").bind(&no).bind(b.location_id).bind(&b.notes).bind(a.user.id).fetch_one(&mut *tx).await?;
    sqlx::query("INSERT INTO cycle_count_lines (count_id, variant_id, system_qty) SELECT $1, variant_id, on_hand FROM inventory WHERE location_id = $2").bind(id).bind(b.location_id).execute(&mut *tx).await?;
    audit::log(&mut tx, &a, "wms.cycle_count_started", "cycle_count", Some(&id.to_string()), json!({ "count_no": no })).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id, "count_no": no }))))
}

async fn counts_list(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    a.require("warehouse.view")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(c) || jsonb_build_object('location', l.code, 'lines', (SELECT coalesce(jsonb_agg(jsonb_build_object('variant_id', ln.variant_id, 'sku', v.sku, 'name', p.name || ' / ' || v.name, 'system_qty', ln.system_qty, 'counted_qty', ln.counted_qty, 'variance', ln.counted_qty - ln.system_qty) ORDER BY v.sku), '[]') FROM cycle_count_lines ln JOIN product_variants v ON v.id = ln.variant_id JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE ln.count_id = c.id)) FROM cycle_counts c JOIN warehouse_locations l ON l.id = c.location_id ORDER BY c.created_at DESC LIMIT 50").fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows })))
}

#[derive(Deserialize)]
struct CountLine { variant_id: Uuid, counted_qty: i32 }
#[derive(Deserialize)]
struct CountLines { lines: Vec<CountLine> }

async fn count_lines(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<CountLines>) -> AppResult<Json<Value>> {
    a.require("warehouse.process")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let status: String = sqlx::query_scalar("SELECT status FROM cycle_counts WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if status != "open" { return Err(conflict("This count is already completed")); }
    for l in &b.lines {
        if l.counted_qty < 0 { return Err(invalid("Counted quantity cannot be negative")); }
        let n = sqlx::query("UPDATE cycle_count_lines SET counted_qty = $3 WHERE count_id = $1 AND variant_id = $2").bind(id).bind(l.variant_id).bind(l.counted_qty).execute(&mut *tx).await?.rows_affected();
        if n == 0 { return Err(invalid("Item is not part of this count")); }
    }
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

async fn count_complete(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    a.require("warehouse.approve")?;
    let tenant = a.tenant_id()?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (status, loc): (String, Uuid) = sqlx::query_as("SELECT status, location_id FROM cycle_counts WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if status != "open" { return Err(conflict("This count is already completed")); }
    let uncounted: i64 = sqlx::query_scalar("SELECT count(*) FROM cycle_count_lines WHERE count_id = $1 AND counted_qty IS NULL").bind(id).fetch_one(&mut *tx).await?;
    if uncounted > 0 { return Err(conflict(format!("{uncounted} items have not been counted yet"))); }
    let lines: Vec<(Uuid, i32, i32)> = sqlx::query_as("SELECT variant_id, system_qty, counted_qty FROM cycle_count_lines WHERE count_id = $1 AND counted_qty <> system_qty").bind(id).fetch_all(&mut *tx).await?;
    let adjusted = lines.len();
    for (v, sys, counted) in lines {
        adjust_stock(&mut tx, v, loc, counted - sys, "cycle_count", Some("cycle_count"), Some(id), None, Some(a.user.id)).await?;
        low_stock_check(&mut tx, tenant, v).await?;
    }
    sqlx::query("UPDATE cycle_counts SET status = 'completed', completed_at = now() WHERE id = $1").bind(id).execute(&mut *tx).await?;
    audit::log(&mut tx, &a, "wms.cycle_count_completed", "cycle_count", Some(&id.to_string()), json!({ "adjusted_lines": adjusted })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "adjusted_lines": adjusted })))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/m/wms/receipts", get(receipts_list).post(receive))
        .route("/m/wms/putaways", post(putaway))
        .route("/m/wms/pick-lists", get(pick_list).post(pick_create))
        .route("/m/wms/pick-lists/{id}/pick", post(pick_do))
        .route("/m/wms/pick-lists/{id}/pack", post(pack))
        .route("/m/wms/transfers", get(transfers_list).post(transfer_create))
        .route("/m/wms/cycle-counts", get(counts_list).post(count_create))
        .route("/m/wms/cycle-counts/{id}/lines", patch(count_lines))
        .route("/m/wms/cycle-counts/{id}/complete", post(count_complete))
}

