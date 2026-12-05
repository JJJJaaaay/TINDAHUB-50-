use super::common::*;
use crate::{audit, auth::Auth, db::{self, Tx}, error::*, state::AppState, util::*};
use axum::{extract::{Path, Query as AxQuery, State}, routing::{get, post}, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

async fn members(tx: &mut Tx, criteria: &Value) -> AppResult<Vec<Value>> {
    let min_spent = criteria.get("min_total_spent").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let min_orders = criteria.get("min_orders").and_then(|v| v.as_i64()).unwrap_or(0);
    let tag = criteria.get("tag").and_then(|v| v.as_str()).map(|s| s.to_string());
    let inactive = criteria.get("inactive_days").and_then(|v| v.as_i64());
    let source = criteria.get("source").and_then(|v| v.as_str()).map(|s| s.to_string());
    Ok(sqlx::query_scalar(
        "WITH s AS (SELECT c.id, c.name, c.email, c.user_id, c.tags, c.source, c.loyalty_points, \
           (SELECT coalesce(sum(o.grand_total),0) FROM customer_orders o WHERE o.customer_id = c.id AND o.status NOT IN ('cancelled','returned'))::float8 AS spent, \
           (SELECT count(*) FROM customer_orders o WHERE o.customer_id = c.id AND o.status NOT IN ('cancelled'))::bigint AS orders, \
           (SELECT max(o.placed_at) FROM customer_orders o WHERE o.customer_id = c.id) AS last_order FROM customers c WHERE c.is_active) \
         SELECT to_jsonb(s) FROM s WHERE s.spent >= $1 AND s.orders >= $2 AND ($3::text IS NULL OR $3 = ANY(s.tags)) AND ($4::text IS NULL OR s.source = $4) AND ($5::bigint IS NULL OR s.last_order IS NULL OR s.last_order < now() - make_interval(days => $5::int)) ORDER BY s.name LIMIT 5000")
        .bind(min_spent).bind(min_orders).bind(tag).bind(source).bind(inactive).fetch_all(&mut **tx).await?)
}

async fn segment_members(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    a.require("crm.view")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let criteria: Value = sqlx::query_scalar("SELECT criteria FROM segments WHERE id = $1").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    let rows = members(&mut tx, &criteria).await?;
    tx.commit().await?;
    Ok(Json(json!({ "count": rows.len(), "data": rows })))
}

async fn campaign_send(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    a.require("crm.process")?;
    let tenant = a.tenant_id()?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (status, channel, segment, subject, body): (String, String, Option<Uuid>, String, String) = sqlx::query_as("SELECT status, channel, segment_id, subject, body FROM campaigns WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if status != "draft" { return Err(conflict("This campaign was already sent")); }
    if channel == "email" { return Err(conflict("Email sending is not configured on this platform. Use in-app messages or mark a manual campaign")); }
    let criteria: Value = match segment { Some(s) => sqlx::query_scalar("SELECT criteria FROM segments WHERE id = $1").bind(s).fetch_one(&mut *tx).await?, None => json!({}) };
    let rows = members(&mut tx, &criteria).await?;
    let mut delivered = 0;
    if channel == "in_app" {
        for r in &rows {
            if let Some(uid) = r.get("user_id").and_then(|v| v.as_str()).and_then(|s| s.parse::<Uuid>().ok()) {
                notify_user(&mut tx, uid, Some(tenant), "campaign", &subject, &body, "/me/notifications").await?;
                delivered += 1;
            }
        }
    }
    sqlx::query("UPDATE campaigns SET status = 'sent', sent_at = now(), recipients_count = $2 WHERE id = $1").bind(id).bind(if channel == "in_app" { delivered } else { rows.len() as i32 }).execute(&mut *tx).await?;
    audit::log(&mut tx, &a, "campaign.sent", "campaign", Some(&id.to_string()), json!({ "channel": channel, "audience": rows.len(), "delivered": delivered })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "audience": rows.len(), "delivered": delivered, "channel": channel })))
}

async fn threads_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("crm.view")?;
    let status = q.get("status").cloned().filter(|s| !s.is_empty());
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('id', t.id, 'subject', t.subject, 'status', t.status, 'customer', c.name, 'email', c.email, 'order_no', o.order_no, 'updated_at', t.updated_at, 'messages', (SELECT count(*) FROM support_messages m WHERE m.thread_id = t.id), 'last_from', (SELECT sender_kind FROM support_messages m WHERE m.thread_id = t.id ORDER BY m.at DESC LIMIT 1)) FROM support_threads t JOIN customers c ON c.id = t.customer_id LEFT JOIN customer_orders o ON o.id = t.order_id WHERE ($1::text IS NULL OR t.status = $1) ORDER BY t.updated_at DESC LIMIT 100").bind(&status).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows })))
}

async fn thread_get(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    a.require("crm.view")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar("SELECT jsonb_build_object('id', t.id, 'subject', t.subject, 'status', t.status, 'customer', c.name, 'email', c.email, 'order_no', o.order_no, 'messages', (SELECT coalesce(jsonb_agg(jsonb_build_object('from', m.sender_kind, 'body', m.body, 'at', m.at) ORDER BY m.at), '[]') FROM support_messages m WHERE m.thread_id = t.id)) FROM support_threads t JOIN customers c ON c.id = t.customer_id LEFT JOIN customer_orders o ON o.id = t.order_id WHERE t.id = $1").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    tx.commit().await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct Reply { body: String }

async fn thread_reply(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<Reply>) -> AppResult<Json<Value>> {
    a.require("crm.edit")?;
    let tenant = a.tenant_id()?;
    if b.body.trim().is_empty() || b.body.len() > 4000 { return Err(invalid("Message is required")); }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (user, subject): (Option<Uuid>, String) = sqlx::query_as("SELECT user_id, subject FROM support_threads WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    sqlx::query("INSERT INTO support_messages (thread_id, sender_kind, sender_user_id, body) VALUES ($1,'staff',$2,$3)").bind(id).bind(a.user.id).bind(b.body.trim()).execute(&mut *tx).await?;
    sqlx::query("UPDATE support_threads SET status = 'pending', updated_at = now() WHERE id = $1").bind(id).execute(&mut *tx).await?;
    if let Some(u) = user { notify_user(&mut tx, u, Some(tenant), "support", "The store replied to your message", &subject, "/me/support").await?; }
    audit::log(&mut tx, &a, "support.reply", "support_thread", Some(&id.to_string()), json!({})).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ThreadStatus { status: String }

async fn thread_status(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<ThreadStatus>) -> AppResult<Json<Value>> {
    a.require("crm.edit")?;
    if !matches!(b.status.as_str(), "open" | "pending" | "closed") { return Err(invalid("Invalid status")); }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let n = sqlx::query("UPDATE support_threads SET status = $2 WHERE id = $1").bind(id).bind(&b.status).execute(&mut *tx).await?.rows_affected();
    if n == 0 { return Err(AppError::NotFound); }
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

async fn loyalty_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("crm.view")?;
    let (page, per) = page_params(&q);
    let term = q.get("q").filter(|s| !s.is_empty()).map(|s| format!("%{}%", esc_like(s)));
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM customers WHERE $1::text IS NULL OR name ILIKE $1 OR email ILIKE $1").bind(&term).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('id', c.id, 'name', c.name, 'email', c.email, 'points', c.loyalty_points, 'earned', (SELECT coalesce(sum(points) FILTER (WHERE points > 0),0) FROM loyalty_ledger l WHERE l.customer_id = c.id), 'redeemed', (SELECT coalesce(-sum(points) FILTER (WHERE points < 0),0) FROM loyalty_ledger l WHERE l.customer_id = c.id)) FROM customers c WHERE $1::text IS NULL OR c.name ILIKE $1 OR c.email ILIKE $1 ORDER BY c.loyalty_points DESC, c.name LIMIT $2 OFFSET $3").bind(&term).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

#[derive(Deserialize)]
struct Adjust { customer_id: Uuid, points: i32, reason: String }

async fn loyalty_adjust(State(st): State<AppState>, a: Auth, Json(b): Json<Adjust>) -> AppResult<Json<Value>> {
    a.require("crm.process")?;
    if b.points == 0 || b.points.abs() > 1_000_000 || b.reason.trim().is_empty() { return Err(invalid("Points and a reason are required")); }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    award_points(&mut tx, b.customer_id, b.points, b.reason.trim(), Some("manual"), None, Some(a.user.id)).await?;
    audit::log(&mut tx, &a, "loyalty.adjusted", "customer", Some(&b.customer_id.to_string()), json!({ "points": b.points, "reason": b.reason })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

async fn automation_run(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    a.require("crm.process")?;
    let tenant = a.tenant_id()?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (action, config, active): (String, Value, bool) = sqlx::query_as("SELECT action, config, active FROM automation_rules WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if !active { return Err(conflict("Activate the automation before running it")); }
    let customers: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM customers WHERE is_active").fetch_all(&mut *tx).await?;
    let mut affected = 0;
    match action.as_str() {
        "award_points" => { let pts = config.get("points").and_then(|v| v.as_i64()).unwrap_or(0) as i32; if pts <= 0 { return Err(invalid("The automation needs a positive points value")); } for c in &customers { award_points(&mut tx, *c, pts, "Automation run", Some("automation"), Some(id), Some(a.user.id)).await?; affected += 1; } }
        "add_tag" => { let tag = config.get("tag").and_then(|v| v.as_str()).ok_or_else(|| invalid("The automation needs a tag"))?; affected = sqlx::query("UPDATE customers SET tags = array_append(tags, $1) WHERE is_active AND NOT ($1 = ANY(tags))").bind(tag).execute(&mut *tx).await?.rows_affected() as i32; }
        _ => { notify_owner(&mut tx, tenant, "automation", "Automation ran", config.get("message").and_then(|v| v.as_str()).unwrap_or("Automation ran"), "/app/crm/automations").await?; affected = 1; }
    }
    sqlx::query("UPDATE automation_rules SET run_count = run_count + 1, last_run_at = now() WHERE id = $1").bind(id).execute(&mut *tx).await?;
    audit::log(&mut tx, &a, "automation.run", "automation", Some(&id.to_string()), json!({ "affected": affected })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "affected": affected })))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/m/crm/segments/{id}/members", get(segment_members))
        .route("/m/crm/campaigns/{id}/send", post(campaign_send))
        .route("/m/crm/threads", get(threads_list))
        .route("/m/crm/threads/{id}", get(thread_get).patch(thread_status))
        .route("/m/crm/threads/{id}/reply", post(thread_reply))
        .route("/m/crm/loyalty", get(loyalty_list))
        .route("/m/crm/loyalty/adjust", post(loyalty_adjust))
        .route("/m/crm/automations/{id}/run", post(automation_run))
}

