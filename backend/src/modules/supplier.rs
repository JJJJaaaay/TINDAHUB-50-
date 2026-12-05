use super::{common::*, fulfillment::*, purchasing::*};
use crate::{audit, auth::Auth, db::{self, set_ctx}, error::*, state::AppState, util::*};
use axum::{extract::{Path, Query as AxQuery, State}, routing::{get, patch, post}, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

async fn dashboard(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    let sid = a.supplier_id()?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object( \
          'purchase_orders', (SELECT coalesce(jsonb_object_agg(status, c), '{}') FROM (SELECT status, count(*) c FROM purchase_orders WHERE supplier_id = $1 GROUP BY status) x), \
          'open_shipments', (SELECT count(*) FROM shipments WHERE supplier_id = $1 AND status IN ('pending','packed','shipped','in_transit')), \
          'low_stock', (SELECT count(*) FROM supplier_products WHERE supplier_id = $1 AND active AND stock_qty <= min_order_qty), \
          'products', (SELECT count(*) FROM supplier_products WHERE supplier_id = $1), \
          'amount_owed', (SELECT coalesce(sum(amount - amount_paid),0) FROM payables WHERE supplier_id = $1 AND status IN ('open','partial')), \
          'paid_out', (SELECT coalesce(sum(amount),0) FROM payable_payments WHERE supplier_id = $1))").bind(sid).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn profile_get(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    a.require_role(&["supplier"])?;
    let sid = a.supplier.as_ref().map(|s| s.0).ok_or_else(|| forbidden("No supplier profile"))?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar("SELECT to_jsonb(s) FROM supplier_profiles s WHERE id = $1").bind(sid).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(v))
}

const PROFILE_COLS: &[&str] = &["name", "kind", "supplier_type", "contact_name", "email", "phone", "address", "business_reg_no", "payout_details"];

async fn profile_update(State(st): State<AppState>, a: Auth, Json(body): Json<Value>) -> AppResult<Json<Value>> {
    a.require_role(&["supplier"])?;
    let sid = a.supplier.as_ref().map(|s| s.0).ok_or_else(|| forbidden("No supplier profile"))?;
    let obj = body.as_object().ok_or_else(|| bad("Body must be an object"))?;
    if obj.is_empty() || obj.keys().any(|k| !PROFILE_COLS.contains(&k.as_str())) { return Err(invalid("Unknown or read-only fields")); }
    let sets: Vec<String> = obj.keys().map(|c| format!("{c} = r.{c}")).collect();
    let sql = format!("UPDATE supplier_profiles AS x SET {} FROM jsonb_populate_record(NULL::supplier_profiles, $1::jsonb) AS r WHERE x.id = $2 RETURNING to_jsonb(x)", sets.join(", "));
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar(&sql).bind(&body).bind(sid).fetch_one(&mut *tx).await?;
    audit::log(&mut tx, &a, "supplier.profile_updated", "supplier", Some(&sid.to_string()), body).await?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn po_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    let sid = a.supplier_id()?;
    let (page, per) = page_params(&q);
    let status = q.get("status").cloned().filter(|s| !s.is_empty());
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM purchase_orders WHERE supplier_id = $1 AND ($2::text IS NULL OR status = $2)").bind(sid).bind(&status).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('id', po.id, 'po_no', po.po_no, 'status', po.status, 'merchant', (SELECT name FROM store_public_info(po.tenant_id)), 'total_cost', po.total_cost, 'fulfillment_type', po.fulfillment_type, 'sent_at', po.sent_at, 'expected_date', po.expected_date, 'items', (SELECT count(*) FROM purchase_order_items i WHERE i.po_id = po.id)) FROM purchase_orders po WHERE po.supplier_id = $1 AND ($2::text IS NULL OR po.status = $2) ORDER BY po.created_at DESC LIMIT $3 OFFSET $4")
        .bind(sid).bind(&status).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

async fn po_get(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    a.supplier_id()?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar("SELECT to_jsonb(po) - 'created_by' || jsonb_build_object('merchant', (SELECT name FROM store_public_info(po.tenant_id)), 'items', (SELECT coalesce(jsonb_agg(to_jsonb(i) ORDER BY i.id), '[]') FROM purchase_order_items i WHERE i.po_id = po.id), 'shipments', (SELECT coalesce(jsonb_agg(to_jsonb(s) ORDER BY s.created_at), '[]') FROM shipments s WHERE s.po_id = po.id)) FROM purchase_orders po WHERE po.id = $1")
        .bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    tx.commit().await?;
    Ok(Json(v))
}

#[derive(Deserialize, Default)]
struct PoAction { reason: Option<String>, carrier: Option<String>, tracking_no: Option<String> }

async fn po_action(State(st): State<AppState>, a: Auth, Path((id, action)): Path<(Uuid, String)>, body: Option<Json<PoAction>>) -> AppResult<Json<Value>> {
    let sid = a.supplier_id()?;
    let b = body.map(|j| j.0).unwrap_or_default();
    let ctx = a.db_ctx();
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let (tenant, status, no, kind): (Uuid, String, String, String) = sqlx::query_as("SELECT tenant_id, status, po_no, fulfillment_type FROM purchase_orders WHERE id = $1 AND supplier_id = $2 FOR UPDATE").bind(id).bind(sid).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    let to = match (status.as_str(), action.as_str()) {
        ("sent", "accept") => "accepted",
        ("sent", "reject") => "rejected",
        ("accepted", "ship") => "shipped",
        _ => return Err(conflict(format!("A {status} purchase order cannot be {action}ed"))),
    };
    if to == "rejected" && b.reason.as_deref().map(|r| r.trim().is_empty()).unwrap_or(true) { return Err(invalid("A reason is required")); }
    if to == "shipped" && kind == "dropship" && b.tracking_no.as_deref().map(|t| t.trim().is_empty()).unwrap_or(true) { return Err(invalid("A tracking number is required")); }
    sqlx::query("UPDATE purchase_orders SET status = $2, rejected_reason = CASE WHEN $2 = 'rejected' THEN $3 ELSE rejected_reason END, accepted_at = CASE WHEN $2 = 'accepted' THEN now() ELSE accepted_at END, shipped_at = CASE WHEN $2 = 'shipped' THEN now() ELSE shipped_at END WHERE id = $1")
        .bind(id).bind(to).bind(&b.reason).execute(&mut *tx).await?;
    if to == "shipped" {
        sqlx::query("UPDATE supplier_products sp SET stock_qty = greatest(sp.stock_qty - x.q, 0) FROM (SELECT supplier_product_id AS id, sum(qty)::int AS q FROM purchase_order_items WHERE po_id = $1 AND supplier_product_id IS NOT NULL GROUP BY supplier_product_id) x WHERE sp.id = x.id").bind(id).execute(&mut *tx).await?;
    }
    audit::log_raw(&mut tx, Some(a.user.id), Some("supplier"), Some(tenant), &format!("purchase_order.supplier_{action}"), "purchase_order", Some(&id.to_string()), json!({ "po_no": no, "reason": b.reason, "tracking_no": b.tracking_no }), a.ip.as_deref()).await?;
    set_ctx(&mut tx, &ctx.service(tenant)).await?;
    if to == "shipped" {
        po_shipped_effects(&mut tx, id, b.carrier.as_deref(), b.tracking_no.as_deref(), Some(a.user.id)).await?;
    } else {
        notify_owner(&mut tx, tenant, "purchase_order", &format!("Purchase order {to}"), &no, "/app/purchasing").await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "id": id, "status": to })))
}

async fn shipments_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    let sid = a.supplier_id()?;
    let (page, per) = page_params(&q);
    let status = q.get("status").cloned().filter(|s| !s.is_empty());
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM shipments WHERE supplier_id = $1 AND ($2::text IS NULL OR status = $2)").bind(sid).bind(&status).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(s) - 'tenant_id' || jsonb_build_object('po_no', (SELECT po_no FROM purchase_orders po WHERE po.id = s.po_id), 'events', (SELECT coalesce(jsonb_agg(to_jsonb(e) - 'tenant_id' ORDER BY e.at), '[]') FROM shipment_events e WHERE e.shipment_id = s.id)) FROM shipments s WHERE s.supplier_id = $1 AND ($2::text IS NULL OR s.status = $2) ORDER BY s.created_at DESC LIMIT $3 OFFSET $4")
        .bind(sid).bind(&status).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

#[derive(Deserialize)]
struct ShipPatch { status: Option<String>, carrier: Option<String>, tracking_no: Option<String>, note: Option<String> }

async fn shipment_patch(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<ShipPatch>) -> AppResult<Json<Value>> {
    let sid = a.supplier_id()?;
    let ctx = a.db_ctx();
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let tenant: Uuid = sqlx::query_scalar("SELECT tenant_id FROM shipments WHERE id = $1 AND supplier_id = $2").bind(id).bind(sid).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    set_ctx(&mut tx, &ctx.service(tenant)).await?;
    update_shipment(&mut tx, id, b.status.as_deref(), b.carrier.as_deref(), b.tracking_no.as_deref(), b.note.as_deref(), Some(a.user.id), false).await?;
    audit::log_raw(&mut tx, Some(a.user.id), Some("supplier"), Some(tenant), "shipment.supplier_update", "shipment", Some(&id.to_string()), json!({ "status": b.status, "tracking_no": b.tracking_no }), a.ip.as_deref()).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id, "ok": true })))
}

async fn payouts(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    let sid = a.supplier_id()?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object( \
          'summary', jsonb_build_object('owed', (SELECT coalesce(sum(amount - amount_paid),0) FROM payables WHERE supplier_id = $1 AND status IN ('open','partial')), 'paid', (SELECT coalesce(sum(amount),0) FROM payable_payments WHERE supplier_id = $1)), \
          'payables', (SELECT coalesce(jsonb_agg(jsonb_build_object('id', p.id, 'merchant', (SELECT name FROM store_public_info(p.tenant_id)), 'description', p.description, 'amount', p.amount, 'amount_paid', p.amount_paid, 'due_date', p.due_date, 'status', p.status) ORDER BY p.created_at DESC), '[]') FROM payables p WHERE p.supplier_id = $1), \
          'payments', (SELECT coalesce(jsonb_agg(jsonb_build_object('id', pp.id, 'merchant', (SELECT name FROM store_public_info(pp.tenant_id)), 'amount', pp.amount, 'method', pp.method, 'reference', pp.reference, 'paid_at', pp.paid_at) ORDER BY pp.created_at DESC), '[]') FROM payable_payments pp WHERE pp.supplier_id = $1))").bind(sid).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn inventory(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    let sid = a.supplier_id()?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(p) - 'attributes' || jsonb_build_object('committed', (SELECT coalesce(sum(i.qty),0) FROM purchase_order_items i JOIN purchase_orders po ON po.id = i.po_id WHERE i.supplier_product_id = p.id AND po.status IN ('sent','accepted')), 'low', p.stock_qty <= p.min_order_qty) FROM supplier_products p WHERE p.supplier_id = $1 ORDER BY p.name").bind(sid).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows })))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/s/dashboard", get(dashboard))
        .route("/s/profile", get(profile_get).patch(profile_update))
        .route("/s/purchase-orders", get(po_list))
        .route("/s/purchase-orders/{id}", get(po_get))
        .route("/s/purchase-orders/{id}/{action}", post(po_action))
        .route("/s/shipments", get(shipments_list))
        .route("/s/shipments/{id}", patch(shipment_patch))
        .route("/s/payouts", get(payouts))
        .route("/s/inventory", get(inventory))
}
