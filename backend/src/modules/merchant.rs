use super::common::*;
use crate::{audit, auth::Auth, db::{self}, error::*, rbac, security as sec, state::AppState, util::*};
use axum::{extract::{Path, Query as AxQuery, State}, http::StatusCode, routing::{get, patch, post}, Json, Router};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

const STORE_COLS: &[&str] = &["name", "tagline", "logo_url", "banner_url", "description", "contact_email", "phone", "address", "policies", "theme_color", "is_published"];
const SETTINGS_COLS: &[&str] = &["currency", "tax_name", "tax_rate", "tax_inclusive", "fiscal_year_start_month", "payment_terms_days", "low_stock_default", "out_of_stock_behavior", "reservation_rule", "auto_confirm_orders", "loyalty_points_per_peso", "loyalty_peso_per_point", "enabled_payment_methods", "bank_transfer_instructions", "notify_prefs"];

async fn singleton_get(st: &AppState, a: &Auth, table: &str, perm: &str) -> AppResult<Json<Value>> {
    a.require(perm)?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar(&format!("SELECT to_jsonb(t) FROM {table} t LIMIT 1")).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn singleton_update(st: &AppState, a: &Auth, table: &str, cols: &[&str], body: Value, action: &str) -> AppResult<Json<Value>> {
    a.require("settings.edit")?;
    let obj = body.as_object().ok_or_else(|| bad("Body must be an object"))?;
    if obj.is_empty() || obj.keys().any(|k| !cols.contains(&k.as_str())) { return Err(invalid("Unknown or read-only fields")); }
    if table == "stores" && obj.get("is_published").and_then(|v| v.as_bool()) == Some(true) { a.tenant_id()?; }
    let sets: Vec<String> = obj.keys().map(|c| format!("{c} = r.{c}")).collect();
    let sql = format!("UPDATE {t} AS x SET {s}, updated_at = now() FROM jsonb_populate_record(NULL::{t}, $1::jsonb) AS r RETURNING to_jsonb(x)", t = table, s = sets.join(", "));
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar(&sql).bind(&body).fetch_one(&mut *tx).await?;
    if let Some(methods) = obj.get("enabled_payment_methods") {
        let ok = methods.as_array().map(|m| m.iter().all(|x| x.as_str().map(|s| ["cod", "gcash", "maya", "card", "bank_transfer"].contains(&s)).unwrap_or(false))).unwrap_or(false);
        if !ok { return Err(invalid("Unsupported payment method")); }
    }
    audit::log(&mut tx, a, action, table, None, body).await?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn store_get(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> { singleton_get(&st, &a, "stores", "settings.view").await }
async fn store_update(State(st): State<AppState>, a: Auth, Json(b): Json<Value>) -> AppResult<Json<Value>> { singleton_update(&st, &a, "stores", STORE_COLS, b, "store.updated").await }
async fn settings_get(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> { singleton_get(&st, &a, "tenant_settings", "settings.view").await }
async fn settings_update(State(st): State<AppState>, a: Auth, Json(b): Json<Value>) -> AppResult<Json<Value>> { singleton_update(&st, &a, "tenant_settings", SETTINGS_COLS, b, "settings.updated").await }

async fn permissions_catalog(a: Auth) -> AppResult<Json<Value>> {
    a.require_merchant()?;
    Ok(Json(json!({ "resources": rbac::RESOURCES, "actions": rbac::ACTIONS, "yours": a.permissions_list() })))
}

#[derive(Deserialize)]
struct RoleReq { name: String, description: Option<String>, permissions: Vec<String> }

fn check_grantable(a: &Auth, perms: &[String]) -> AppResult<()> {
    let mine = a.permissions_list();
    for p in perms {
        if !rbac::is_valid(p) { return Err(invalid(format!("Unknown permission: {p}"))); }
        if !mine.contains(p) { return Err(forbidden(format!("You cannot grant a permission you do not have: {p}"))); }
    }
    Ok(())
}

async fn roles_list(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    a.require("staff.view")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(r) - 'tenant_id' || jsonb_build_object('members', (SELECT count(*) FROM tenant_memberships m WHERE m.role_id = r.id)) FROM roles r WHERE r.tenant_id IS NOT NULL ORDER BY r.name").fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows })))
}

async fn role_create(State(st): State<AppState>, a: Auth, Json(b): Json<RoleReq>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("staff.create")?;
    if b.name.trim().is_empty() || b.name.len() > 60 { return Err(invalid("Role name is required")); }
    check_grantable(&a, &b.permissions)?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar("INSERT INTO roles (name, description, permissions) VALUES ($1,$2,$3) RETURNING to_jsonb(roles) - 'tenant_id'").bind(b.name.trim()).bind(&b.description).bind(&b.permissions).fetch_one(&mut *tx).await?;
    audit::log(&mut tx, &a, "role.create", "role", v["id"].as_str(), json!({ "name": b.name, "permissions": b.permissions })).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(v)))
}

async fn role_update(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<RoleReq>) -> AppResult<Json<Value>> {
    a.require("staff.edit")?;
    check_grantable(&a, &b.permissions)?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar("UPDATE roles SET name = $2, description = $3, permissions = $4 WHERE id = $1 AND tenant_id IS NOT NULL RETURNING to_jsonb(roles) - 'tenant_id'").bind(id).bind(b.name.trim()).bind(&b.description).bind(&b.permissions).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    audit::log(&mut tx, &a, "role.permissions_changed", "role", Some(&id.to_string()), json!({ "name": b.name, "permissions": b.permissions })).await?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn role_delete(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    a.require("staff.delete")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let n = sqlx::query("DELETE FROM roles WHERE id = $1 AND tenant_id IS NOT NULL").bind(id).execute(&mut *tx).await?.rows_affected();
    if n == 0 { return Err(AppError::NotFound); }
    audit::log(&mut tx, &a, "role.delete", "role", Some(&id.to_string()), json!({})).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn staff_list(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    a.require("staff.view")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<(Uuid, String, String, String, String, Option<Uuid>, Option<String>, Option<chrono::DateTime<chrono::Utc>>)> = sqlx::query_as("SELECT m.id, u.full_name, u.email, m.kind, m.status, m.role_id, r.name, u.last_login_at FROM tenant_memberships m JOIN users u ON u.id = m.user_id LEFT JOIN roles r ON r.id = m.role_id ORDER BY m.kind, u.full_name").fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let data: Vec<Value> = rows.into_iter().map(|(id, name, email, kind, status, role_id, role, last)| json!({ "id": id, "full_name": name, "email": email, "kind": kind, "status": status, "role_id": role_id, "role": role, "last_login_at": last })).collect();
    Ok(Json(json!({ "data": data })))
}

#[derive(Deserialize)]
struct StaffReq { email: String, full_name: String, password: String, role_id: Uuid, phone: Option<String> }

async fn staff_create(State(st): State<AppState>, a: Auth, Json(b): Json<StaffReq>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("staff.create")?;
    let tenant = a.tenant_id()?;
    let email = b.email.trim().to_lowercase();
    if !email.contains('@') || email.len() > 254 || b.full_name.trim().len() < 2 { return Err(invalid("A valid name and email are required")); }
    sec::validate_password(&b.password, &email)?;
    let hash = sec::hash_password(b.password).await?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let perms: Vec<String> = sqlx::query_scalar("SELECT permissions FROM roles WHERE id = $1 AND tenant_id IS NOT NULL").bind(b.role_id).fetch_optional(&mut *tx).await?.ok_or_else(|| invalid("Unknown role"))?;
    check_grantable(&a, &perms)?;
    let uid: Uuid = sqlx::query_scalar("INSERT INTO users (email, password_hash, full_name, phone, role) VALUES ($1,$2,$3,$4,'staff') RETURNING id").bind(&email).bind(hash).bind(b.full_name.trim()).bind(&b.phone).fetch_one(&mut *tx).await
        .map_err(|e| match AppError::from(e) { AppError::Conflict(_) => conflict("That email address is already registered"), o => o })?;
    let mid: Uuid = sqlx::query_scalar("INSERT INTO tenant_memberships (user_id, kind, role_id) VALUES ($1,'staff',$2) RETURNING id").bind(uid).bind(b.role_id).fetch_one(&mut *tx).await?;
    audit::log(&mut tx, &a, "staff.create", "membership", Some(&mid.to_string()), json!({ "email": email, "role_id": b.role_id, "tenant": tenant })).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": mid, "user_id": uid }))))
}

#[derive(Deserialize)]
struct StaffPatch { role_id: Option<Uuid>, status: Option<String> }

async fn staff_update(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<StaffPatch>) -> AppResult<Json<Value>> {
    a.require("staff.edit")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (kind, user): (String, Uuid) = sqlx::query_as("SELECT kind, user_id FROM tenant_memberships WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if kind == "owner" { return Err(forbidden("The business owner cannot be changed here")); }
    if let Some(role) = b.role_id {
        let perms: Vec<String> = sqlx::query_scalar("SELECT permissions FROM roles WHERE id = $1 AND tenant_id IS NOT NULL").bind(role).fetch_optional(&mut *tx).await?.ok_or_else(|| invalid("Unknown role"))?;
        check_grantable(&a, &perms)?;
        sqlx::query("UPDATE tenant_memberships SET role_id = $2 WHERE id = $1").bind(id).bind(role).execute(&mut *tx).await?;
    }
    if let Some(status) = &b.status {
        if !matches!(status.as_str(), "active" | "disabled") { return Err(invalid("status must be active or disabled")); }
        sqlx::query("UPDATE tenant_memberships SET status = $2 WHERE id = $1").bind(id).bind(status).execute(&mut *tx).await?;
        if status == "disabled" { sqlx::query("UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL").bind(user).execute(&st.pool).await?; }
    }
    audit::log(&mut tx, &a, "staff.access_changed", "membership", Some(&id.to_string()), json!({ "role_id": b.role_id, "status": b.status })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ResetReq { password: String }

async fn staff_reset_password(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<ResetReq>) -> AppResult<Json<Value>> {
    a.require("staff.edit")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (kind, user): (String, Uuid) = sqlx::query_as("SELECT kind, user_id FROM tenant_memberships WHERE id = $1").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if kind != "staff" { return Err(forbidden("Only staff passwords can be reset here")); }
    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1").bind(user).fetch_one(&st.pool).await?;
    sec::validate_password(&b.password, &email)?;
    let hash = sec::hash_password(b.password).await?;
    sqlx::query("UPDATE users SET password_hash = $2, failed_logins = 0, locked_until = NULL WHERE id = $1").bind(user).bind(hash).execute(&st.pool).await?;
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL").bind(user).execute(&st.pool).await?;
    audit::log(&mut tx, &a, "staff.password_reset", "membership", Some(&id.to_string()), json!({ "user_id": user })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

async fn suppliers_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("suppliers.view")?;
    let term = q.get("q").filter(|s| !s.is_empty()).map(|s| format!("%{}%", esc_like(s)));
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', ms.id, 'supplier_id', sp.id, 'name', sp.name, 'nickname', ms.nickname, 'kind', sp.kind, 'supplier_type', sp.supplier_type, 'contact_name', sp.contact_name, 'email', sp.email, 'phone', sp.phone, 'address', sp.address, 'registered', sp.user_id IS NOT NULL, 'supplier_status', sp.status, 'is_active', ms.is_active, 'payment_terms_days', ms.payment_terms_days, 'notes', ms.notes, \
          'owed', (SELECT coalesce(sum(p.amount - p.amount_paid),0) FROM payables p WHERE p.supplier_id = sp.id AND p.status IN ('open','partial')), 'linked_products', (SELECT count(*) FROM product_supplier_links l WHERE l.supplier_id = sp.id)) \
         FROM merchant_suppliers ms JOIN supplier_profiles sp ON sp.id = ms.supplier_id WHERE ($1::text IS NULL OR sp.name ILIKE $1 OR ms.nickname ILIKE $1) ORDER BY sp.name").bind(&term).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows })))
}

#[derive(Deserialize)]
struct SupplierReq { name: String, kind: Option<String>, supplier_type: Option<String>, contact_name: Option<String>, email: Option<String>, phone: Option<String>, address: Option<String>, notes: Option<String>, payment_terms_days: Option<i32> }

async fn supplier_create(State(st): State<AppState>, a: Auth, Json(b): Json<SupplierReq>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("suppliers.create")?;
    if b.name.trim().is_empty() { return Err(invalid("Supplier name is required")); }
    let tenant = a.tenant_id()?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let sid: Uuid = sqlx::query_scalar("INSERT INTO supplier_profiles (created_by_tenant, name, kind, supplier_type, contact_name, email, phone, address, status) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'active') RETURNING id")
        .bind(tenant).bind(b.name.trim()).bind(b.kind.unwrap_or_else(|| "business".into())).bind(b.supplier_type.unwrap_or_else(|| "other".into())).bind(&b.contact_name).bind(&b.email).bind(&b.phone).bind(&b.address).fetch_one(&mut *tx).await?;
    let id: Uuid = sqlx::query_scalar("INSERT INTO merchant_suppliers (supplier_id, notes, payment_terms_days) VALUES ($1,$2,coalesce($3, 30)) RETURNING id").bind(sid).bind(&b.notes).bind(b.payment_terms_days).fetch_one(&mut *tx).await?;
    audit::log(&mut tx, &a, "supplier.create", "supplier", Some(&sid.to_string()), json!({ "name": b.name })).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id, "supplier_id": sid }))))
}

#[derive(Deserialize)]
struct LinkReq { supplier_id: Uuid, nickname: Option<String>, payment_terms_days: Option<i32> }

async fn supplier_link(State(st): State<AppState>, a: Auth, Json(b): Json<LinkReq>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("suppliers.create")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM supplier_profiles WHERE id = $1 AND status = 'active')").bind(b.supplier_id).fetch_one(&mut *tx).await?;
    if !ok { return Err(invalid("Supplier not found or not active")); }
    let id: Uuid = sqlx::query_scalar("INSERT INTO merchant_suppliers (supplier_id, nickname, payment_terms_days) VALUES ($1,$2,coalesce($3,30)) RETURNING id").bind(b.supplier_id).bind(&b.nickname).bind(b.payment_terms_days).fetch_one(&mut *tx).await?;
    audit::log(&mut tx, &a, "supplier.linked", "supplier", Some(&b.supplier_id.to_string()), json!({})).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

#[derive(Deserialize)]
struct SupplierPatch { nickname: Option<String>, notes: Option<String>, payment_terms_days: Option<i32>, is_active: Option<bool>, name: Option<String>, contact_name: Option<String>, email: Option<String>, phone: Option<String>, address: Option<String> }

async fn supplier_update(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<SupplierPatch>) -> AppResult<Json<Value>> {
    a.require("suppliers.edit")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (sid, user): (Uuid, Option<Uuid>) = sqlx::query_as("SELECT ms.supplier_id, sp.user_id FROM merchant_suppliers ms JOIN supplier_profiles sp ON sp.id = ms.supplier_id WHERE ms.id = $1").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    sqlx::query("UPDATE merchant_suppliers SET nickname = coalesce($2, nickname), notes = coalesce($3, notes), payment_terms_days = coalesce($4, payment_terms_days), is_active = coalesce($5, is_active) WHERE id = $1").bind(id).bind(&b.nickname).bind(&b.notes).bind(b.payment_terms_days).bind(b.is_active).execute(&mut *tx).await?;
    if user.is_none() {
        sqlx::query("UPDATE supplier_profiles SET name = coalesce($2, name), contact_name = coalesce($3, contact_name), email = coalesce($4, email), phone = coalesce($5, phone), address = coalesce($6, address) WHERE id = $1").bind(sid).bind(&b.name).bind(&b.contact_name).bind(&b.email).bind(&b.phone).bind(&b.address).execute(&mut *tx).await?;
    }
    audit::log(&mut tx, &a, "supplier.updated", "supplier", Some(&sid.to_string()), json!({ "is_active": b.is_active, "terms": b.payment_terms_days })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

async fn supplier_directory(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("suppliers.view")?;
    let term = q.get("q").filter(|s| !s.is_empty()).map(|s| format!("%{}%", esc_like(s)));
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('id', sp.id, 'name', sp.name, 'supplier_type', sp.supplier_type, 'kind', sp.kind, 'address', sp.address, 'linked', EXISTS (SELECT 1 FROM merchant_suppliers ms WHERE ms.supplier_id = sp.id)) FROM supplier_profiles sp WHERE sp.user_id IS NOT NULL AND sp.status = 'active' AND ($1::text IS NULL OR sp.name ILIKE $1) ORDER BY sp.name LIMIT 100").bind(&term).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows })))
}

async fn supplier_catalog(State(st): State<AppState>, a: Auth, Path(supplier): Path<Uuid>) -> AppResult<Json<Value>> {
    a.require("suppliers.view")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('id', id, 'sku', sku, 'name', name, 'description', description, 'unit_cost', unit_cost, 'stock_qty', stock_qty, 'min_order_qty', min_order_qty, 'image_url', image_url) FROM supplier_products WHERE supplier_id = $1 AND active ORDER BY name").bind(supplier).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows })))
}

async fn inventory_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("inventory.view")?;
    let (page, per) = page_params(&q);
    let term = q.get("q").filter(|s| !s.is_empty()).map(|s| format!("%{}%", esc_like(s)));
    let low_only = q.get("low").map(|v| v == "true").unwrap_or(false);
    let base = "WITH inv AS (SELECT v.id AS variant_id, v.sku, p.id AS product_id, p.name AS product, v.name AS variant, p.inventory_method, v.selling_price, v.cost_price, p.status, \
        (SELECT coalesce(sum(i.on_hand),0) FROM inventory i WHERE i.variant_id = v.id)::bigint AS on_hand, (SELECT coalesce(sum(i.reserved),0) FROM inventory i WHERE i.variant_id = v.id)::bigint AS reserved, variant_available(v.id) AS available, \
        coalesce(v.low_stock_threshold, (SELECT low_stock_default FROM tenant_settings LIMIT 1)) AS threshold, \
        (SELECT jsonb_build_object('supplier', sp.name, 'cost', l.supplier_cost, 'stock', coalesce(l.supplier_stock, s.stock_qty)) FROM product_supplier_links l JOIN supplier_profiles sp ON sp.id = l.supplier_id LEFT JOIN supplier_products s ON s.id = l.supplier_product_id WHERE l.variant_id = v.id AND l.active ORDER BY l.is_preferred DESC, l.supplier_cost LIMIT 1) AS preferred_supplier \
        FROM product_variants v JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE v.active AND ($1::text IS NULL OR v.sku ILIKE $1 OR p.name ILIKE $1 OR v.name ILIKE $1)) ";
    let filt = "($2::boolean IS NOT TRUE OR (available IS NOT NULL AND available <= threshold))";
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let total: i64 = sqlx::query_scalar(&format!("{base} SELECT count(*) FROM inv WHERE {filt}")).bind(&term).bind(low_only).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(&format!("{base} SELECT to_jsonb(inv) || jsonb_build_object('low', available IS NOT NULL AND available <= threshold) FROM inv WHERE {filt} ORDER BY product, variant LIMIT $3 OFFSET $4")).bind(&term).bind(low_only).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

async fn inventory_detail(State(st): State<AppState>, a: Auth, Path(variant): Path<Uuid>) -> AppResult<Json<Value>> {
    a.require("inventory.view")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar("SELECT jsonb_build_object('locations', (SELECT coalesce(jsonb_agg(jsonb_build_object('location_id', l.id, 'code', l.code, 'name', l.name, 'kind', l.kind, 'on_hand', coalesce(i.on_hand,0), 'reserved', coalesce(i.reserved,0)) ORDER BY l.code), '[]') FROM warehouse_locations l LEFT JOIN inventory i ON i.location_id = l.id AND i.variant_id = $1 WHERE l.active), \
        'movements', (SELECT coalesce(jsonb_agg(jsonb_build_object('at', m.created_at, 'delta', m.qty_delta, 'reason', m.reason, 'location', l.code, 'note', m.note) ORDER BY m.created_at DESC), '[]') FROM (SELECT * FROM stock_movements WHERE variant_id = $1 ORDER BY created_at DESC LIMIT 30) m JOIN warehouse_locations l ON l.id = m.location_id))").bind(variant).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct AdjustReq { variant_id: Uuid, location_id: Uuid, delta: i32, reason: Option<String>, note: Option<String> }

async fn inventory_adjust(State(st): State<AppState>, a: Auth, Json(b): Json<AdjustReq>) -> AppResult<Json<Value>> {
    a.require("inventory.process")?;
    let tenant = a.tenant_id()?;
    if b.delta == 0 || b.delta.abs() > 1_000_000 { return Err(invalid("Adjustment must be a non-zero number")); }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    if inventory_method(&mut tx, b.variant_id).await? != "merchant" { return Err(conflict("Stock is only tracked here for merchant-managed products")); }
    let reason = if b.reason.as_deref() == Some("initial") { "initial" } else { "adjustment" };
    adjust_stock(&mut tx, b.variant_id, b.location_id, b.delta, reason, None, None, b.note.as_deref(), Some(a.user.id)).await?;
    low_stock_check(&mut tx, tenant, b.variant_id).await?;
    audit::log(&mut tx, &a, "inventory.adjusted", "variant", Some(&b.variant_id.to_string()), json!({ "delta": b.delta, "location_id": b.location_id, "note": b.note })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct RepriceReq { product_ids: Option<Vec<Uuid>> }

async fn reprice(State(st): State<AppState>, a: Auth, body: Option<Json<RepriceReq>>) -> AppResult<Json<Value>> {
    a.require("products.edit")?;
    let ids = body.and_then(|b| b.0.product_ids);
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<(Uuid, Uuid, String, Decimal, Decimal)> = sqlx::query_as(
        "SELECT v.id, p.id, p.pricing_method, p.markup_value, coalesce((SELECT l.supplier_cost FROM product_supplier_links l WHERE l.variant_id = v.id AND l.active ORDER BY l.is_preferred DESC, l.supplier_cost LIMIT 1), v.cost_price) \
         FROM product_variants v JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE p.pricing_method <> 'manual' AND ($1::uuid[] IS NULL OR p.id = ANY($1))").bind(&ids).fetch_all(&mut *tx).await?;
    let mut changed = 0;
    for (vid, _, method, markup, cost) in rows {
        let price = round2(if method == "fixed_markup" { cost + markup } else { cost * (Decimal::from(100) + markup) / Decimal::from(100) });
        let n = sqlx::query("UPDATE product_variants SET selling_price = $2, cost_price = $3 WHERE id = $1 AND (selling_price <> $2 OR cost_price <> $3)").bind(vid).bind(price).bind(cost).execute(&mut *tx).await?.rows_affected();
        changed += n;
    }
    audit::log(&mut tx, &a, "pricing.reprice", "product", None, json!({ "variants_changed": changed })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "variants_changed": changed })))
}

async fn dashboard(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    a.require_merchant()?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object( \
          'sales_today', (SELECT coalesce(sum(grand_total),0) FROM customer_orders WHERE status NOT IN ('cancelled') AND placed_at::date = current_date) + (SELECT coalesce(sum(grand_total),0) FROM pos_sales WHERE status = 'completed' AND created_at::date = current_date), \
          'sales_30d', (SELECT coalesce(sum(grand_total),0) FROM customer_orders WHERE status NOT IN ('cancelled') AND placed_at >= now() - interval '30 days') + (SELECT coalesce(sum(grand_total),0) FROM pos_sales WHERE status = 'completed' AND created_at >= now() - interval '30 days'), \
          'orders_by_status', (SELECT coalesce(jsonb_object_agg(status, c), '{}') FROM (SELECT status, count(*) c FROM customer_orders GROUP BY status) x), \
          'orders_30d', (SELECT count(*) FROM customer_orders WHERE placed_at >= now() - interval '30 days'), \
          'products', (SELECT count(*) FROM products WHERE status = 'active'), \
          'low_stock', (SELECT count(*) FROM product_variants v JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE v.active AND p.inventory_method = 'merchant' AND variant_available(v.id) <= coalesce(v.low_stock_threshold, (SELECT low_stock_default FROM tenant_settings LIMIT 1))), \
          'customers', (SELECT count(*) FROM customers), \
          'payables_due', (SELECT coalesce(sum(amount - amount_paid),0) FROM payables WHERE status IN ('open','partial')), \
          'receivables_due', (SELECT coalesce(sum(amount - amount_paid),0) FROM receivables WHERE status IN ('open','partial')), \
          'open_support', (SELECT count(*) FROM support_threads WHERE status <> 'closed'), \
          'pending_refunds', (SELECT count(*) FROM refunds WHERE status = 'pending'), \
          'daily_sales', (SELECT coalesce(jsonb_agg(jsonb_build_object('day', d::date, 'total', coalesce((SELECT sum(grand_total) FROM customer_orders o WHERE o.placed_at::date = d::date AND o.status <> 'cancelled'),0) + coalesce((SELECT sum(grand_total) FROM pos_sales s WHERE s.created_at::date = d::date AND s.status = 'completed'),0)) ORDER BY d), '[]') FROM generate_series(current_date - 13, current_date, interval '1 day') d), \
          'top_products', (SELECT coalesce(jsonb_agg(x), '[]') FROM (SELECT i.product_name AS name, sum(i.qty)::int AS qty, sum(i.line_total) AS revenue FROM customer_order_items i JOIN customer_orders o ON o.id = i.order_id WHERE o.status <> 'cancelled' AND o.placed_at >= now() - interval '30 days' GROUP BY i.product_name ORDER BY sum(i.line_total) DESC LIMIT 5) x))").fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn customer_history(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    a.require("customers.view")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar(
        "SELECT to_jsonb(c) || jsonb_build_object( \
          'total_spent', (SELECT coalesce(sum(grand_total),0) FROM customer_orders o WHERE o.customer_id = c.id AND o.status NOT IN ('cancelled','returned')) + (SELECT coalesce(sum(grand_total),0) FROM pos_sales s WHERE s.customer_id = c.id AND s.status = 'completed'), \
          'orders', (SELECT coalesce(jsonb_agg(jsonb_build_object('id', o.id, 'order_no', o.order_no, 'status', o.status, 'payment_status', o.payment_status, 'grand_total', o.grand_total, 'placed_at', o.placed_at) ORDER BY o.placed_at DESC), '[]') FROM customer_orders o WHERE o.customer_id = c.id), \
          'pos_sales', (SELECT coalesce(jsonb_agg(jsonb_build_object('id', s.id, 'receipt_no', s.receipt_no, 'grand_total', s.grand_total, 'created_at', s.created_at) ORDER BY s.created_at DESC), '[]') FROM pos_sales s WHERE s.customer_id = c.id), \
          'loyalty', (SELECT coalesce(jsonb_agg(jsonb_build_object('points', l.points, 'reason', l.reason, 'at', l.created_at) ORDER BY l.created_at DESC), '[]') FROM loyalty_ledger l WHERE l.customer_id = c.id)) \
         FROM customers c WHERE c.id = $1").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    tx.commit().await?;
    Ok(Json(v))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/m/store", get(store_get).patch(store_update))
        .route("/m/settings", get(settings_get).patch(settings_update))
        .route("/m/permissions", get(permissions_catalog))
        .route("/m/roles", get(roles_list).post(role_create))
        .route("/m/roles/{id}", patch(role_update).delete(role_delete))
        .route("/m/staff", get(staff_list).post(staff_create))
        .route("/m/staff/{id}", patch(staff_update))
        .route("/m/staff/{id}/reset-password", post(staff_reset_password))
        .route("/m/suppliers", get(suppliers_list).post(supplier_create))
        .route("/m/suppliers/link", post(supplier_link))
        .route("/m/suppliers/{id}", patch(supplier_update))
        .route("/m/supplier-directory", get(supplier_directory))
        .route("/m/supplier-catalog/{id}", get(supplier_catalog))
        .route("/m/inventory", get(inventory_list))
        .route("/m/inventory/{variant}", get(inventory_detail))
        .route("/m/inventory/adjust", post(inventory_adjust))
        .route("/m/reprice", post(reprice))
        .route("/m/dashboard", get(dashboard))
        .route("/m/customers/{id}/history", get(customer_history))
}

