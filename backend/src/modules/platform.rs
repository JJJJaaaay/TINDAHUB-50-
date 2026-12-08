use super::common::*;
use crate::{audit, auth::Auth, db, error::*, state::AppState, util::*};
use axum::{extract::{Path, Query as AxQuery, State}, routing::{get, post}, Json, Router};
use chrono::{Datelike, Months, NaiveDate};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

fn admin(a: &Auth) -> AppResult<db::DbCtx> {
    a.require_role(&["platform_admin"])?;
    Ok(a.db_ctx())
}

async fn dashboard(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let v: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object( \
           'merchants', (SELECT count(*) FROM tenants), \
           'merchants_by_status', (SELECT coalesce(jsonb_object_agg(status, c), '{}') FROM (SELECT status, count(*) c FROM tenants GROUP BY status) x), \
           'suppliers', (SELECT count(*) FROM supplier_profiles WHERE user_id IS NOT NULL), \
           'suppliers_pending', (SELECT count(*) FROM supplier_profiles WHERE status = 'pending' AND user_id IS NOT NULL), \
           'orders', (SELECT count(*) FROM customer_orders), \
           'gmv', (SELECT coalesce(sum(grand_total),0) FROM customer_orders WHERE status <> 'cancelled'), \
           'pos_sales', (SELECT coalesce(sum(grand_total),0) FROM pos_sales WHERE status = 'completed'), \
           'active_subscriptions', (SELECT count(*) FROM subscriptions WHERE status = 'active' AND period_end >= current_date), \
           'subscription_revenue', (SELECT coalesce(sum(amount),0) FROM subscriptions WHERE status <> 'cancelled'), \
           'recent_audit', (SELECT coalesce(jsonb_agg(to_jsonb(al)), '[]') FROM (SELECT at, actor_role, action, resource_type FROM audit_logs ORDER BY id DESC LIMIT 8) al))",
    ).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn tenants_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let (page, per) = page_params(&q);
    let status = q.get("status").cloned().filter(|s| !s.is_empty());
    let term = q.get("q").filter(|s| !s.is_empty()).map(|s| format!("%{}%", esc_like(s)));
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM tenants t WHERE ($1::text IS NULL OR t.status = $1) AND ($2::text IS NULL OR t.name ILIKE $2 OR t.slug ILIKE $2)").bind(&status).bind(&term).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', t.id, 'name', t.name, 'slug', t.slug, 'status', t.status, 'status_reason', t.status_reason, 'business_type', t.business_type, 'created_at', t.created_at, 'approved_at', t.approved_at, \
         'owner_name', u.full_name, 'owner_email', u.email, 'plan', p.name) \
         FROM tenants t JOIN users u ON u.id = t.owner_user_id LEFT JOIN subscription_plans p ON p.id = t.plan_id \
         WHERE ($1::text IS NULL OR t.status = $1) AND ($2::text IS NULL OR t.name ILIKE $2 OR t.slug ILIKE $2) ORDER BY t.created_at DESC LIMIT $3 OFFSET $4")
        .bind(&status).bind(&term).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

#[derive(Deserialize, Default)]
struct ReasonReq { reason: Option<String> }

async fn tenant_action(State(st): State<AppState>, a: Auth, Path((id, action)): Path<(Uuid, String)>, body: Option<Json<ReasonReq>>) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let reason = body.and_then(|b| b.0.reason);
    let (from, to): (&[&str], &str) = match action.as_str() {
        "approve" => (&["pending"], "active"),
        "reject" => (&["pending"], "rejected"),
        "suspend" => (&["active"], "suspended"),
        "reactivate" => (&["suspended", "deactivated"], "active"),
        "deactivate" => (&["active", "suspended"], "deactivated"),
        _ => return Err(AppError::NotFound),
    };
    if matches!(action.as_str(), "reject" | "suspend" | "deactivate") && reason.as_deref().map(|r| r.trim().is_empty()).unwrap_or(true) {
        return Err(invalid("A reason is required"));
    }
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let cur: (String, Uuid) = sqlx::query_as("SELECT status, owner_user_id FROM tenants WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if !from.contains(&cur.0.as_str()) {
        return Err(conflict(format!("A {} business cannot be {}", cur.0, to)));
    }
    sqlx::query("UPDATE tenants SET status = $2, status_reason = $3, approved_at = CASE WHEN $2 = 'active' AND approved_at IS NULL THEN now() ELSE approved_at END, approved_by = CASE WHEN $2 = 'active' AND approved_by IS NULL THEN $4 ELSE approved_by END WHERE id = $1")
        .bind(id).bind(to).bind(&reason).bind(a.user.id).execute(&mut *tx).await?;
    if to != "active" {
        sqlx::query("UPDATE sessions SET active_tenant_id = NULL WHERE active_tenant_id = $1").bind(id).execute(&mut *tx).await?;
    }
    notify_user(&mut tx, cur.1, Some(id), "platform", &format!("Your business was {}", match to { "active" => "approved", "rejected" => "rejected", "suspended" => "suspended", _ => "deactivated" }), reason.as_deref().unwrap_or(""), "/app").await?;
    audit::log(&mut tx, &a, &format!("merchant.{action}"), "tenant", Some(&id.to_string()), json!({ "from": cur.0, "to": to, "reason": reason })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id, "status": to })))
}

#[derive(Deserialize)]
struct ResetPw { password: String }

async fn reset_user_password(st: &AppState, a: &Auth, user: Uuid, password: String, action: &str, resource: &str, id: Uuid) -> AppResult<Json<Value>> {
    let ctx = admin(a)?;
    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1").bind(user).fetch_optional(&st.pool).await?.ok_or(AppError::NotFound)?;
    crate::security::validate_password(&password, &email)?;
    let hash = crate::security::hash_password(password).await?;
    sqlx::query("UPDATE users SET password_hash = $2, failed_logins = 0, locked_until = NULL WHERE id = $1").bind(user).bind(hash).execute(&st.pool).await?;
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL").bind(user).execute(&st.pool).await?;
    let mut tx = db::begin(&st.pool, &ctx).await?;
    audit::log(&mut tx, a, action, resource, Some(&id.to_string()), json!({ "user_id": user })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

async fn reset_owner_password(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<ResetPw>) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let owner: Uuid = sqlx::query_scalar("SELECT owner_user_id FROM tenants WHERE id = $1").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    tx.commit().await?;
    reset_user_password(&st, &a, owner, b.password, "merchant.owner_password_reset", "tenant", id).await
}

async fn reset_supplier_password(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<ResetPw>) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let user: Option<Uuid> = sqlx::query_scalar("SELECT user_id FROM supplier_profiles WHERE id = $1").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    tx.commit().await?;
    let user = user.ok_or_else(|| conflict("This supplier has no login account"))?;
    reset_user_password(&st, &a, user, b.password, "supplier.password_reset", "supplier", id).await
}

async fn suppliers_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let (page, per) = page_params(&q);
    let status = q.get("status").cloned().filter(|s| !s.is_empty());
    let term = q.get("q").filter(|s| !s.is_empty()).map(|s| format!("%{}%", esc_like(s)));
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM supplier_profiles s WHERE ($1::text IS NULL OR s.status = $1) AND ($2::text IS NULL OR s.name ILIKE $2 OR s.email ILIKE $2)").bind(&status).bind(&term).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', s.id, 'name', s.name, 'kind', s.kind, 'supplier_type', s.supplier_type, 'email', s.email, 'phone', s.phone, 'status', s.status, 'registered', s.user_id IS NOT NULL, 'created_at', s.created_at, \
         'products', (SELECT count(*) FROM supplier_products sp WHERE sp.supplier_id = s.id), 'merchants', (SELECT count(*) FROM merchant_suppliers ms WHERE ms.supplier_id = s.id)) \
         FROM supplier_profiles s WHERE ($1::text IS NULL OR s.status = $1) AND ($2::text IS NULL OR s.name ILIKE $2 OR s.email ILIKE $2) ORDER BY s.created_at DESC LIMIT $3 OFFSET $4")
        .bind(&status).bind(&term).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

async fn supplier_action(State(st): State<AppState>, a: Auth, Path((id, action)): Path<(Uuid, String)>) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let (from, to): (&[&str], &str) = match action.as_str() {
        "approve" => (&["pending"], "active"),
        "suspend" => (&["active"], "suspended"),
        "reactivate" => (&["suspended"], "active"),
        _ => return Err(AppError::NotFound),
    };
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let (status, user): (String, Option<Uuid>) = sqlx::query_as("SELECT status, user_id FROM supplier_profiles WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if !from.contains(&status.as_str()) { return Err(conflict(format!("A {status} supplier cannot be {to}"))); }
    sqlx::query("UPDATE supplier_profiles SET status = $2 WHERE id = $1").bind(id).bind(to).execute(&mut *tx).await?;
    if let Some(u) = user { notify_user(&mut tx, u, None, "platform", &format!("Your supplier account is now {to}"), "", "/supplier").await?; }
    audit::log(&mut tx, &a, &format!("supplier.{action}"), "supplier", Some(&id.to_string()), json!({ "to": to })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id, "status": to })))
}

#[derive(Deserialize)]
struct SubReq { tenant_id: Uuid, plan_id: Uuid, periods: Option<u32>, payment_method: Option<String>, reference: Option<String> }

async fn subscriptions_create(State(st): State<AppState>, a: Auth, Json(b): Json<SubReq>) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let periods = b.periods.unwrap_or(1);
    if periods == 0 || periods > 36 { return Err(invalid("periods must be between 1 and 36")); }
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let (price, interval, active): (Decimal, String, bool) = sqlx::query_as("SELECT price, billing_interval, active FROM subscription_plans WHERE id = $1").bind(b.plan_id).fetch_optional(&mut *tx).await?.ok_or_else(|| invalid("Unknown plan"))?;
    if !active { return Err(conflict("That plan is not active")); }
    let owner: Uuid = sqlx::query_scalar("SELECT owner_user_id FROM tenants WHERE id = $1").bind(b.tenant_id).fetch_optional(&mut *tx).await?.ok_or_else(|| invalid("Unknown business"))?;
    let latest_end: Option<NaiveDate> = sqlx::query_scalar("SELECT max(period_end) FROM subscriptions WHERE tenant_id = $1 AND status = 'active'").bind(b.tenant_id).fetch_one(&mut *tx).await?;
    let today = chrono::Utc::now().date_naive();
    let start = latest_end.filter(|d| *d >= today).map(|d| d + chrono::Days::new(1)).unwrap_or(today);
    let months = if interval == "yearly" { 12 * periods } else { periods };
    let end = start.checked_add_months(Months::new(months)).and_then(|d| d.pred_opt()).ok_or_else(|| invalid("Invalid period"))?;
    let amount = price * Decimal::from(periods);
    let sub: Value = sqlx::query_scalar("INSERT INTO subscriptions (tenant_id, plan_id, period_start, period_end, amount, payment_method, reference) VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING to_jsonb(subscriptions)")
        .bind(b.tenant_id).bind(b.plan_id).bind(start).bind(end).bind(amount).bind(&b.payment_method).bind(&b.reference).fetch_one(&mut *tx).await?;
    sqlx::query("UPDATE tenants SET plan_id = $2 WHERE id = $1").bind(b.tenant_id).bind(b.plan_id).execute(&mut *tx).await?;
    notify_user(&mut tx, owner, Some(b.tenant_id), "subscription", "Subscription recorded", &format!("Active until {end}"), "/app/settings").await?;
    audit::log(&mut tx, &a, "subscription.create", "subscription", sub.get("id").and_then(|v| v.as_str()), json!({ "tenant_id": b.tenant_id, "plan_id": b.plan_id, "amount": amount, "year": start.year() })).await?;
    tx.commit().await?;
    Ok(Json(sub))
}

async fn subscriptions_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let (page, per) = page_params(&q);
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM subscriptions").fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', s.id, 'tenant', t.name, 'tenant_id', t.id, 'plan', p.name, 'status', CASE WHEN s.status = 'active' AND s.period_end < current_date THEN 'expired' ELSE s.status END, 'period_start', s.period_start, 'period_end', s.period_end, 'amount', s.amount, 'payment_method', s.payment_method, 'reference', s.reference, 'test_mode', s.test_mode) \
         FROM subscriptions s JOIN tenants t ON t.id = s.tenant_id JOIN subscription_plans p ON p.id = s.plan_id ORDER BY s.created_at DESC LIMIT $1 OFFSET $2")
        .bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

async fn subscription_cancel(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let n = sqlx::query("UPDATE subscriptions SET status = 'cancelled' WHERE id = $1 AND status = 'active'").bind(id).execute(&mut *tx).await?.rows_affected();
    if n == 0 { return Err(conflict("Only active subscriptions can be cancelled")); }
    audit::log(&mut tx, &a, "subscription.cancel", "subscription", Some(&id.to_string()), json!({})).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

async fn transactions(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let (page, per) = page_params(&q);
    let from = parse_date(&q, "from")?;
    let to = parse_date(&q, "to")?;
    let kind = q.get("type").map(|s| s.as_str()).unwrap_or("orders");
    let (count_sql, sql) = match kind {
        "orders" => (
            "SELECT count(*) FROM customer_orders o WHERE ($1::date IS NULL OR o.placed_at::date >= $1) AND ($2::date IS NULL OR o.placed_at::date <= $2)",
            "SELECT jsonb_build_object('type','order','merchant', t.name, 'reference', o.order_no, 'amount', o.grand_total, 'status', o.status, 'payment_status', o.payment_status, 'method', o.payment_method, 'at', o.placed_at) \
             FROM customer_orders o JOIN tenants t ON t.id = o.tenant_id WHERE ($1::date IS NULL OR o.placed_at::date >= $1) AND ($2::date IS NULL OR o.placed_at::date <= $2) ORDER BY o.placed_at DESC LIMIT $3 OFFSET $4",
        ),
        "payments" => (
            "SELECT count(*) FROM payments p WHERE ($1::date IS NULL OR p.created_at::date >= $1) AND ($2::date IS NULL OR p.created_at::date <= $2)",
            "SELECT jsonb_build_object('type','payment','merchant', t.name, 'reference', coalesce(o.order_no, ps.receipt_no), 'amount', p.amount, 'status', p.status, 'method', p.method, 'test_mode', p.test_mode, 'at', p.created_at) \
             FROM payments p JOIN tenants t ON t.id = p.tenant_id LEFT JOIN customer_orders o ON o.id = p.order_id LEFT JOIN pos_sales ps ON ps.id = p.pos_sale_id \
             WHERE ($1::date IS NULL OR p.created_at::date >= $1) AND ($2::date IS NULL OR p.created_at::date <= $2) ORDER BY p.created_at DESC LIMIT $3 OFFSET $4",
        ),
        "pos" => (
            "SELECT count(*) FROM pos_sales s WHERE ($1::date IS NULL OR s.created_at::date >= $1) AND ($2::date IS NULL OR s.created_at::date <= $2)",
            "SELECT jsonb_build_object('type','pos','merchant', t.name, 'reference', s.receipt_no, 'amount', s.grand_total, 'status', s.status, 'method', s.payment_method, 'at', s.created_at) \
             FROM pos_sales s JOIN tenants t ON t.id = s.tenant_id WHERE ($1::date IS NULL OR s.created_at::date >= $1) AND ($2::date IS NULL OR s.created_at::date <= $2) ORDER BY s.created_at DESC LIMIT $3 OFFSET $4",
        ),
        _ => return Err(invalid("type must be orders, payments, or pos")),
    };
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let total: i64 = sqlx::query_scalar(count_sql).bind(from).bind(to).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(sql).bind(from).bind(to).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    audit::log(&mut tx, &a, "admin.view_transactions", "platform", None, json!({ "type": kind })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

async fn marketplace(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let (page, per) = page_params(&q);
    let term = q.get("q").filter(|s| !s.is_empty()).map(|s| format!("%{}%", esc_like(s)));
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM products p JOIN tenants t ON t.id = p.tenant_id WHERE p.status = 'active' AND ($1::text IS NULL OR p.name ILIKE $1 OR t.name ILIKE $1)").bind(&term).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', p.id, 'name', p.name, 'merchant', t.name, 'merchant_status', t.status, 'slug', t.slug, 'image', p.image_urls[1], 'min_price', (SELECT min(selling_price) FROM product_variants v WHERE v.product_id = p.id AND v.active), 'max_price', (SELECT max(selling_price) FROM product_variants v WHERE v.product_id = p.id AND v.active), 'variants', (SELECT count(*) FROM product_variants v WHERE v.product_id = p.id)) \
         FROM products p JOIN tenants t ON t.id = p.tenant_id WHERE p.status = 'active' AND ($1::text IS NULL OR p.name ILIKE $1 OR t.name ILIKE $1) ORDER BY p.created_at DESC LIMIT $2 OFFSET $3")
        .bind(&term).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

async fn audit_search(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    let ctx = if a.user.role == "platform_admin" { a.db_ctx() } else { a.require("audit.view")?; a.db_ctx() };
    let (page, per) = page_params(&q);
    let from = parse_date(&q, "from")?;
    let to = parse_date(&q, "to")?;
    let action = q.get("action").cloned().filter(|s| !s.is_empty()).map(|s| format!("{}%", esc_like(&s)));
    let term = q.get("q").cloned().filter(|s| !s.is_empty()).map(|s| format!("%{}%", esc_like(&s)));
    let tenant_filter: Option<Uuid> = if a.user.role == "platform_admin" { q.get("tenant_id").and_then(|v| v.parse().ok()) } else { None };
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let filt = "($1::text IS NULL OR l.action LIKE $1) AND ($2::text IS NULL OR l.resource_type ILIKE $2 OR l.resource_id ILIKE $2 OR l.detail::text ILIKE $2 OR u.email ILIKE $2) AND ($3::date IS NULL OR l.at::date >= $3) AND ($4::date IS NULL OR l.at::date <= $4) AND ($5::uuid IS NULL OR l.tenant_id = $5)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM audit_logs l LEFT JOIN users u ON u.id = l.actor_user_id WHERE {filt}")).bind(&action).bind(&term).bind(from).bind(to).bind(tenant_filter).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(&format!(
        "SELECT jsonb_build_object('id', l.id, 'at', l.at, 'actor', u.email, 'actor_role', l.actor_role, 'tenant', t.name, 'action', l.action, 'resource_type', l.resource_type, 'resource_id', l.resource_id, 'detail', l.detail, 'ip', l.ip) \
         FROM audit_logs l LEFT JOIN users u ON u.id = l.actor_user_id LEFT JOIN tenants t ON t.id = l.tenant_id WHERE {filt} ORDER BY l.id DESC LIMIT $6 OFFSET $7"))
        .bind(&action).bind(&term).bind(from).bind(to).bind(tenant_filter).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

async fn settings_get(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let v: Value = sqlx::query_scalar("SELECT coalesce(jsonb_object_agg(key, value), '{}') FROM platform_settings").fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn public_settings(State(st): State<AppState>) -> AppResult<Json<Value>> {
    let v: Value = sqlx::query_scalar("SELECT coalesce(jsonb_object_agg(key, value), '{}') FROM platform_settings WHERE key IN ('payment_methods','shipping_kinds','platform_name','maintenance_notice')").fetch_one(&st.pool).await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct SettingReq { key: String, value: Value }

async fn settings_put(State(st): State<AppState>, a: Auth, Json(b): Json<SettingReq>) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    match b.key.as_str() {
        "payment_methods" => {
            let ok = b.value.as_array().map(|arr| !arr.is_empty() && arr.iter().all(|m| m.as_str().map(|s| ["cod", "gcash", "maya", "card", "bank_transfer"].contains(&s)).unwrap_or(false))).unwrap_or(false);
            if !ok { return Err(invalid("payment_methods must be a non-empty list of cod, gcash, maya, card, bank_transfer")); }
        }
        "shipping_kinds" => {
            let ok = b.value.as_array().map(|arr| !arr.is_empty() && arr.iter().all(|m| m.as_str().map(|s| ["standard", "express", "same_day", "local", "pickup", "custom"].contains(&s)).unwrap_or(false))).unwrap_or(false);
            if !ok { return Err(invalid("shipping_kinds contains unsupported values")); }
        }
        "platform_name" | "maintenance_notice" => { if !b.value.is_string() { return Err(invalid("value must be text")); } }
        "require_supplier_approval" => { if !b.value.is_boolean() { return Err(invalid("value must be true or false")); } }
        _ => return Err(invalid("Unknown setting")),
    }
    let mut tx = db::begin(&st.pool, &ctx).await?;
    sqlx::query("INSERT INTO platform_settings (key, value) VALUES ($1,$2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()").bind(&b.key).bind(&b.value).execute(&mut *tx).await?;
    audit::log(&mut tx, &a, "platform.setting_changed", "platform_setting", Some(&b.key), json!({ "value": b.value })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

async fn platform_report(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<axum::response::Response> {
    use axum::response::IntoResponse;
    let ctx = admin(&a)?;
    let from = parse_date(&q, "from")?;
    let to = parse_date(&q, "to")?;
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('merchant', t.name, 'status', t.status, 'plan', p.name, \
          'orders', (SELECT count(*) FROM customer_orders o WHERE o.tenant_id = t.id AND ($1::date IS NULL OR o.placed_at::date >= $1) AND ($2::date IS NULL OR o.placed_at::date <= $2)), \
          'order_sales', (SELECT coalesce(sum(o.grand_total),0) FROM customer_orders o WHERE o.tenant_id = t.id AND o.status <> 'cancelled' AND ($1::date IS NULL OR o.placed_at::date >= $1) AND ($2::date IS NULL OR o.placed_at::date <= $2)), \
          'pos_sales', (SELECT coalesce(sum(s.grand_total),0) FROM pos_sales s WHERE s.tenant_id = t.id AND s.status = 'completed' AND ($1::date IS NULL OR s.created_at::date >= $1) AND ($2::date IS NULL OR s.created_at::date <= $2)), \
          'subscription_paid', (SELECT coalesce(sum(sb.amount),0) FROM subscriptions sb WHERE sb.tenant_id = t.id AND sb.status <> 'cancelled' AND ($1::date IS NULL OR sb.created_at::date >= $1) AND ($2::date IS NULL OR sb.created_at::date <= $2))) \
         FROM tenants t LEFT JOIN subscription_plans p ON p.id = t.plan_id ORDER BY t.name")
        .bind(from).bind(to).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    if q.get("format").map(|f| f == "csv").unwrap_or(false) {
        return Ok(csv_response("platform-report.csv", &["merchant", "status", "plan", "orders", "order_sales", "pos_sales", "subscription_paid"], &rows));
    }
    let total_sales = rows.iter().map(|r| crate::util::dec(&r["order_sales"]) + crate::util::dec(&r["pos_sales"])).sum::<Decimal>();
    Ok(Json(json!({ "rows": rows, "summary": { "merchants": rows.len(), "total_sales": total_sales } })).into_response())
}

async fn backup_create(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let url = st.cfg.backup_url.clone().ok_or_else(|| conflict("Backups are not configured. Set BACKUP_DATABASE_URL to an owner-level connection string."))?;
    std::fs::create_dir_all(&st.cfg.backup_dir).map_err(|e| anyhow::anyhow!("{e}"))?;
    let filename = format!("tindahub-{}.dump", chrono::Utc::now().format("%Y%m%d-%H%M%S"));
    let path = std::path::Path::new(&st.cfg.backup_dir).join(&filename);
    let output = tokio::process::Command::new(&st.cfg.pg_dump).arg("--format=custom").arg("--no-owner").arg("--file").arg(&path).arg(&url).output().await.map_err(|e| anyhow::anyhow!("pg_dump failed to start: {e}"))?;
    if !output.status.success() {
        tracing::error!("pg_dump: {}", String::from_utf8_lossy(&output.stderr));
        return Err(AppError::Internal(anyhow::anyhow!("pg_dump failed")));
    }
    let size = std::fs::metadata(&path).map(|m| m.len() as i64).unwrap_or(0);
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let row: Value = sqlx::query_scalar("INSERT INTO platform_backups (filename, size_bytes, created_by) VALUES ($1,$2,$3) RETURNING to_jsonb(platform_backups)").bind(&filename).bind(size).bind(a.user.id).fetch_one(&mut *tx).await?;
    audit::log(&mut tx, &a, "platform.backup_created", "backup", Some(&filename), json!({ "size": size })).await?;
    tx.commit().await?;
    Ok(Json(row))
}

async fn backup_list(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    let ctx = admin(&a)?;
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(b) FROM platform_backups b ORDER BY created_at DESC LIMIT 50").fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "restore_note": "Restore is a deliberate command-line operation: see docs/OPERATIONS.md" })))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/dashboard", get(dashboard))
        .route("/admin/tenants", get(tenants_list))
        .route("/admin/tenants/{id}/{action}", post(tenant_action))
        .route("/admin/tenants/{id}/reset-owner-password", post(reset_owner_password))
        .route("/admin/suppliers/{id}/reset-password", post(reset_supplier_password))
        .route("/admin/suppliers", get(suppliers_list))
        .route("/admin/suppliers/{id}/{action}", post(supplier_action))
        .route("/admin/subscriptions", get(subscriptions_list).post(subscriptions_create))
        .route("/admin/subscriptions/{id}/cancel", post(subscription_cancel))
        .route("/admin/transactions", get(transactions))
        .route("/admin/marketplace", get(marketplace))
        .route("/admin/audit", get(audit_search))
        .route("/admin/settings", get(settings_get).put(settings_put))
        .route("/admin/reports/platform", get(platform_report))
        .route("/admin/backups", get(backup_list).post(backup_create))
        .route("/platform-settings", get(public_settings))
        .route("/m/audit", get(audit_search))
}
