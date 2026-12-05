use super::common::*;
use crate::{audit, auth::Auth, db::{self, Tx}, error::*, state::AppState, util::*};
use axum::{extract::{Path, Query as AxQuery, State}, http::StatusCode, routing::{get, post}, Json, Router};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Deserialize, Clone)]
pub struct ReturnItem { pub order_item_id: Uuid, pub qty: i32 }

pub async fn create_return(tx: &mut Tx, order: Uuid, reason: &str, items: &[ReturnItem], restock: bool, location: Option<Uuid>, by: Option<Uuid>) -> AppResult<(Uuid, String)> {
    if reason.trim().is_empty() { return Err(invalid("A reason is required")); }
    if items.is_empty() { return Err(invalid("Choose at least one item")); }
    let status: String = sqlx::query_scalar("SELECT status FROM customer_orders WHERE id = $1 FOR UPDATE").bind(order).fetch_optional(&mut **tx).await?.ok_or(AppError::NotFound)?;
    if !matches!(status.as_str(), "delivered" | "completed") { return Err(conflict("Only delivered orders can be returned")); }
    let no = next_no(tx, "return", "RET").await?;
    let id: Uuid = sqlx::query_scalar("INSERT INTO order_returns (return_no, order_id, reason, restock, restock_location_id, created_by) VALUES ($1,$2,$3,$4,$5,$6) RETURNING id").bind(&no).bind(order).bind(reason.trim()).bind(restock).bind(location).bind(by).fetch_one(&mut **tx).await?;
    for it in items {
        if it.qty <= 0 { return Err(invalid("Quantity must be positive")); }
        let (shipped, returned): (i32, i64) = sqlx::query_as("SELECT i.shipped_qty, coalesce((SELECT sum(ri.qty) FROM order_return_items ri JOIN order_returns r ON r.id = ri.return_id WHERE ri.order_item_id = i.id AND r.status <> 'rejected' AND r.id <> $3),0)::bigint FROM customer_order_items i WHERE i.id = $1 AND i.order_id = $2")
            .bind(it.order_item_id).bind(order).bind(id).fetch_optional(&mut **tx).await?.ok_or_else(|| invalid("Item does not belong to this order"))?;
        if it.qty as i64 + returned > shipped as i64 { return Err(conflict("Return quantity is more than what was delivered")); }
        sqlx::query("INSERT INTO order_return_items (return_id, order_item_id, qty) VALUES ($1,$2,$3)").bind(id).bind(it.order_item_id).bind(it.qty).execute(&mut **tx).await?;
    }
    Ok((id, no))
}

#[derive(Deserialize)]
struct ReturnReq { reason: String, items: Vec<ReturnItem>, restock: Option<bool>, restock_location_id: Option<Uuid> }

async fn return_create(State(st): State<AppState>, a: Auth, Path(order): Path<Uuid>, Json(b): Json<ReturnReq>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("refunds.create")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (id, no) = create_return(&mut tx, order, &b.reason, &b.items, b.restock.unwrap_or(false), b.restock_location_id, Some(a.user.id)).await?;
    audit::log(&mut tx, &a, "return.create", "return", Some(&id.to_string()), json!({ "return_no": no, "order_id": order })).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id, "return_no": no }))))
}

async fn returns_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("refunds.view")?;
    let (page, per) = page_params(&q);
    let status = q.get("status").cloned().filter(|s| !s.is_empty());
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM order_returns r WHERE ($1::text IS NULL OR r.status = $1)").bind(&status).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(r) || jsonb_build_object('order_no', o.order_no, 'customer', c.name, 'items', (SELECT coalesce(jsonb_agg(jsonb_build_object('order_item_id', ri.order_item_id, 'qty', ri.qty, 'name', i.product_name || ' / ' || i.variant_name)), '[]') FROM order_return_items ri JOIN customer_order_items i ON i.id = ri.order_item_id WHERE ri.return_id = r.id)) FROM order_returns r JOIN customer_orders o ON o.id = r.order_id JOIN customers c ON c.id = o.customer_id WHERE ($1::text IS NULL OR r.status = $1) ORDER BY r.created_at DESC LIMIT $2 OFFSET $3")
        .bind(&status).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

#[derive(Deserialize)]
struct RetTransition { to: String }

async fn return_transition(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<RetTransition>) -> AppResult<Json<Value>> {
    a.require("refunds.process")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (status, order, restock, loc): (String, Uuid, bool, Option<Uuid>) = sqlx::query_as("SELECT status, order_id, restock, restock_location_id FROM order_returns WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    let ok = matches!((status.as_str(), b.to.as_str()), ("requested", "approved") | ("requested", "rejected") | ("approved", "received") | ("received", "closed"));
    if !ok { return Err(conflict(format!("A {status} return cannot move to {}", b.to))); }
    if b.to == "received" {
        let lines: Vec<(Uuid, Uuid, i32)> = sqlx::query_as("SELECT ri.order_item_id, i.variant_id, ri.qty FROM order_return_items ri JOIN customer_order_items i ON i.id = ri.order_item_id WHERE ri.return_id = $1").bind(id).fetch_all(&mut *tx).await?;
        if restock {
            let target = match loc { Some(l) => l, None => default_location(&mut tx, "storage").await? };
            for (_, variant, qty) in &lines {
                if inventory_method(&mut tx, *variant).await? == "merchant" {
                    adjust_stock(&mut tx, *variant, target, *qty, "return", Some("return"), Some(id), None, Some(a.user.id)).await?;
                }
            }
        }
        let (shipped, returned): (i64, i64) = sqlx::query_as("SELECT (SELECT coalesce(sum(shipped_qty),0) FROM customer_order_items WHERE order_id = $1)::bigint, (SELECT coalesce(sum(ri.qty),0) FROM order_return_items ri JOIN order_returns r ON r.id = ri.return_id WHERE r.order_id = $1 AND r.status IN ('received','closed') OR r.id = $2 AND r.order_id = $1)::bigint").bind(order).bind(id).fetch_one(&mut *tx).await?;
        if shipped > 0 && returned >= shipped { sqlx::query("UPDATE customer_orders SET status = 'returned' WHERE id = $1").bind(order).execute(&mut *tx).await?; }
    }
    sqlx::query("UPDATE order_returns SET status = $2 WHERE id = $1").bind(id).bind(&b.to).execute(&mut *tx).await?;
    audit::log(&mut tx, &a, "return.status_changed", "return", Some(&id.to_string()), json!({ "from": status, "to": b.to })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id, "status": b.to })))
}

#[derive(Deserialize)]
struct RefundReq { amount: Decimal, reason: Option<String>, return_id: Option<Uuid> }

async fn refund_create(State(st): State<AppState>, a: Auth, Path(order): Path<Uuid>, Json(b): Json<RefundReq>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("refunds.create")?;
    if b.amount <= Decimal::ZERO { return Err(invalid("Amount must be greater than zero")); }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (pid, amount, refunded): (Uuid, Decimal, Decimal) = sqlx::query_as("SELECT id, amount, refunded_amount FROM payments WHERE order_id = $1 AND status IN ('paid','partially_refunded') ORDER BY created_at LIMIT 1 FOR UPDATE").bind(order).fetch_optional(&mut *tx).await?.ok_or_else(|| conflict("This order has no paid payment to refund"))?;
    let pending: Decimal = sqlx::query_scalar("SELECT coalesce(sum(amount),0) FROM refunds WHERE payment_id = $1 AND status = 'pending'").bind(pid).fetch_one(&mut *tx).await?;
    if refunded + pending + b.amount > amount { return Err(conflict("Refund is more than the amount paid that is still refundable")); }
    let id: Uuid = sqlx::query_scalar("INSERT INTO refunds (payment_id, order_id, return_id, amount, reason, created_by) VALUES ($1,$2,$3,$4,$5,$6) RETURNING id").bind(pid).bind(order).bind(b.return_id).bind(b.amount).bind(&b.reason).bind(a.user.id).fetch_one(&mut *tx).await?;
    audit::log(&mut tx, &a, "refund.create", "refund", Some(&id.to_string()), json!({ "order_id": order, "amount": b.amount })).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

async fn refunds_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("refunds.view")?;
    let (page, per) = page_params(&q);
    let status = q.get("status").cloned().filter(|s| !s.is_empty());
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM refunds r WHERE ($1::text IS NULL OR r.status = $1)").bind(&status).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(r) || jsonb_build_object('order_no', o.order_no, 'method', p.method, 'test_mode', p.test_mode) FROM refunds r JOIN payments p ON p.id = r.payment_id LEFT JOIN customer_orders o ON o.id = r.order_id WHERE ($1::text IS NULL OR r.status = $1) ORDER BY r.created_at DESC LIMIT $2 OFFSET $3")
        .bind(&status).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

#[derive(Deserialize)]
struct RefundAction { action: String }

async fn refund_process(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<RefundAction>) -> AppResult<Json<Value>> {
    a.require("refunds.approve")?;
    let tenant = a.tenant_id()?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (status, pid, order, amount): (String, Uuid, Option<Uuid>, Decimal) = sqlx::query_as("SELECT status, payment_id, order_id, amount FROM refunds WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if status != "pending" { return Err(conflict("This refund was already handled")); }
    match b.action.as_str() {
        "reject" => { sqlx::query("UPDATE refunds SET status = 'rejected', processed_at = now() WHERE id = $1").bind(id).execute(&mut *tx).await?; }
        "process" => {
            let (pamount, refunded): (Decimal, Decimal) = sqlx::query_as("SELECT amount, refunded_amount FROM payments WHERE id = $1 FOR UPDATE").bind(pid).fetch_one(&mut *tx).await?;
            let new_total = refunded + amount;
            if new_total > pamount { return Err(conflict("Refund is more than the amount paid")); }
            let pstatus = if new_total == pamount { "refunded" } else { "partially_refunded" };
            sqlx::query("UPDATE payments SET refunded_amount = $2, status = $3 WHERE id = $1").bind(pid).bind(new_total).bind(pstatus).execute(&mut *tx).await?;
            sqlx::query("UPDATE refunds SET status = 'processed', processed_at = now() WHERE id = $1").bind(id).execute(&mut *tx).await?;
            if let Some(o) = order {
                let (no, tax, grand, user): (String, Decimal, Decimal, Option<Uuid>) = sqlx::query_as("UPDATE customer_orders SET payment_status = $2 WHERE id = $1 RETURNING order_no, tax_total, grand_total, user_id").bind(o).bind(pstatus).fetch_one(&mut *tx).await?;
                let tax_part = if grand.is_zero() { Decimal::ZERO } else { round2(tax * amount / grand) };
                add_income(&mut tx, "order", o, &format!("Refund for order {no}"), -amount, -tax_part, Some(a.user.id)).await?;
                notify_owner(&mut tx, tenant, "refund", "Refund processed", &format!("{no}: {amount}"), "/app/refunds").await?;
                if let Some(u) = user { notify_user(&mut tx, u, Some(tenant), "refund", "Your refund was processed", &no, "/me/orders").await?; }
            }
        }
        _ => return Err(invalid("action must be process or reject")),
    }
    audit::log(&mut tx, &a, &format!("refund.{}", b.action), "refund", Some(&id.to_string()), json!({ "amount": amount })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id, "ok": true })))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/m/orders/{id}/returns", post(return_create))
        .route("/m/orders/{id}/refunds", post(refund_create))
        .route("/m/returns", get(returns_list))
        .route("/m/returns/{id}/transition", post(return_transition))
        .route("/m/refunds", get(refunds_list))
        .route("/m/refunds/{id}/process", post(refund_process))
}
