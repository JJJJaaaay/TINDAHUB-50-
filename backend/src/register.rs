use crate::{audit, db::{set_ctx, DbCtx}, error::*, security as sec, state::AppState};
use axum::{extract::State, http::StatusCode, routing::post, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;
use validator::Validate;

#[derive(Deserialize, Validate)]
struct MerchantReg {
    #[validate(email, length(max = 254))]
    email: String,
    password: String,
    #[validate(length(min = 2, max = 120))]
    full_name: String,
    #[validate(length(min = 2, max = 120))]
    business_name: String,
    #[validate(length(min = 3, max = 40))]
    slug: String,
    #[validate(length(max = 80))]
    business_type: Option<String>,
    #[validate(length(max = 40))]
    phone: Option<String>,
}

#[derive(Deserialize, Validate)]
struct SupplierReg {
    #[validate(email, length(max = 254))]
    email: String,
    password: String,
    #[validate(length(min = 2, max = 120))]
    full_name: String,
    #[validate(length(min = 2, max = 120))]
    business_name: String,
    kind: Option<String>,
    supplier_type: Option<String>,
    #[validate(length(max = 40))]
    phone: Option<String>,
    #[validate(length(max = 300))]
    address: Option<String>,
}

#[derive(Deserialize, Validate)]
struct CustomerReg {
    #[validate(email, length(max = 254))]
    email: String,
    password: String,
    #[validate(length(min = 2, max = 120))]
    full_name: String,
    #[validate(length(max = 40))]
    phone: Option<String>,
}

async fn insert_user(tx: &mut crate::db::Tx, email: &str, hash: &str, name: &str, phone: Option<&str>, role: &str) -> AppResult<Uuid> {
    sqlx::query_scalar("INSERT INTO users (email, password_hash, full_name, phone, role) VALUES ($1,$2,$3,$4,$5) RETURNING id")
        .bind(email).bind(hash).bind(name).bind(phone).bind(role)
        .fetch_one(&mut **tx).await
        .map_err(|e| match AppError::from(e) {
            AppError::Conflict(_) => conflict("That email address is already registered"),
            other => other,
        })
}

async fn notify_admins(st: &AppState, title: &str, body: &str, link: &str) -> AppResult<()> {
    sqlx::query("INSERT INTO notifications (user_id, kind, title, body, link) SELECT id, 'platform', $1, $2, $3 FROM users WHERE role = 'platform_admin' AND status = 'active'")
        .bind(title).bind(body).bind(link).execute(&st.pool).await?;
    Ok(())
}

async fn register_merchant(State(st): State<AppState>, Json(b): Json<MerchantReg>) -> AppResult<(StatusCode, Json<Value>)> {
    b.validate()?;
    let email = b.email.trim().to_lowercase();
    sec::validate_password(&b.password, &email)?;
    let slug = b.slug.trim().to_lowercase();
    if !slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') || slug.starts_with('-') || slug.ends_with('-') {
        return Err(invalid("Store link may only contain lowercase letters, numbers, and dashes"));
    }
    if ["admin", "api", "login", "register", "store", "s", "m", "files", "static", "assets"].contains(&slug.as_str()) {
        return Err(invalid("That store link is reserved"));
    }
    let hash = sec::hash_password(b.password.clone()).await?;
    let mut tx = st.pool.begin().await?;
    let user_id = insert_user(&mut tx, &email, &hash, b.full_name.trim(), b.phone.as_deref(), "merchant_owner").await?;
    set_ctx(&mut tx, &DbCtx { user_id: Some(user_id), role: "merchant_owner".into(), tenant_id: None, supplier_id: None }).await?;
    let tenant_id: Uuid = sqlx::query_scalar("INSERT INTO tenants (name, slug, owner_user_id, business_type, contact_email, phone) VALUES ($1,$2,$3,$4,$5,$6) RETURNING id")
        .bind(b.business_name.trim()).bind(&slug).bind(user_id).bind(&b.business_type).bind(&email).bind(&b.phone)
        .fetch_one(&mut *tx).await
        .map_err(|e| match AppError::from(e) {
            AppError::Conflict(_) => conflict("That store link is already taken"),
            other => other,
        })?;
    set_ctx(&mut tx, &DbCtx { user_id: Some(user_id), role: "merchant_owner".into(), tenant_id: Some(tenant_id), supplier_id: None }).await?;
    sqlx::query("INSERT INTO roles (name, description, permissions) SELECT name, description, permissions FROM roles WHERE tenant_id IS NULL").execute(&mut *tx).await?;
    sqlx::query("INSERT INTO tenant_memberships (user_id, kind) VALUES ($1, 'owner')").bind(user_id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO tenant_settings DEFAULT VALUES").execute(&mut *tx).await?;
    sqlx::query("INSERT INTO stores (name, contact_email, phone) VALUES ($1,$2,$3)").bind(b.business_name.trim()).bind(&email).bind(&b.phone).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO warehouse_locations (code, name, kind) VALUES ('MAIN','Main storage','storage'), ('RECEIVING','Receiving area','receiving')").execute(&mut *tx).await?;
    sqlx::query("INSERT INTO shipping_options (name, kind, fee, est_days) VALUES ('Standard delivery','standard',0,5), ('Customer pickup','pickup',0,0)").execute(&mut *tx).await?;
    audit::log_raw(&mut tx, Some(user_id), Some("merchant_owner"), Some(tenant_id), "merchant.registered", "tenant", Some(&tenant_id.to_string()), json!({ "name": b.business_name, "slug": slug }), None).await?;
    tx.commit().await?;
    notify_admins(&st, "New merchant registration", &format!("{} is waiting for approval", b.business_name.trim()), "/admin/tenants").await?;
    Ok((StatusCode::CREATED, Json(json!({ "message": "Registration received. A platform administrator must approve your business before you can start selling." }))))
}

async fn register_supplier(State(st): State<AppState>, Json(b): Json<SupplierReg>) -> AppResult<(StatusCode, Json<Value>)> {
    b.validate()?;
    let email = b.email.trim().to_lowercase();
    sec::validate_password(&b.password, &email)?;
    let hash = sec::hash_password(b.password.clone()).await?;
    let needs_approval: bool = sqlx::query_scalar("SELECT coalesce((SELECT value = 'true'::jsonb FROM platform_settings WHERE key = 'require_supplier_approval'), true)").fetch_one(&st.pool).await?;
    let status = if needs_approval { "pending" } else { "active" };
    let mut tx = st.pool.begin().await?;
    let user_id = insert_user(&mut tx, &email, &hash, b.full_name.trim(), b.phone.as_deref(), "supplier").await?;
    set_ctx(&mut tx, &DbCtx { user_id: Some(user_id), role: "supplier".into(), tenant_id: None, supplier_id: None }).await?;
    let kind = b.kind.clone().unwrap_or_else(|| "business".into());
    let stype = b.supplier_type.clone().unwrap_or_else(|| "other".into());
    let sid: Uuid = sqlx::query_scalar("INSERT INTO supplier_profiles (user_id, name, kind, supplier_type, contact_name, email, phone, address, status) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING id")
        .bind(user_id).bind(b.business_name.trim()).bind(kind).bind(stype).bind(b.full_name.trim()).bind(&email).bind(&b.phone).bind(&b.address).bind(status)
        .fetch_one(&mut *tx).await?;
    audit::log_raw(&mut tx, Some(user_id), Some("supplier"), None, "supplier.registered", "supplier", Some(&sid.to_string()), json!({ "name": b.business_name }), None).await?;
    tx.commit().await?;
    if needs_approval {
        notify_admins(&st, "New supplier registration", &format!("{} is waiting for approval", b.business_name.trim()), "/admin/suppliers").await?;
    }
    Ok((StatusCode::CREATED, Json(json!({ "message": if needs_approval { "Registration received. A platform administrator must approve your supplier account." } else { "Registration complete. You can log in now." } }))))
}

async fn register_customer(State(st): State<AppState>, Json(b): Json<CustomerReg>) -> AppResult<(StatusCode, Json<Value>)> {
    b.validate()?;
    let email = b.email.trim().to_lowercase();
    sec::validate_password(&b.password, &email)?;
    let hash = sec::hash_password(b.password.clone()).await?;
    let mut tx = st.pool.begin().await?;
    let user_id = insert_user(&mut tx, &email, &hash, b.full_name.trim(), b.phone.as_deref(), "customer").await?;
    set_ctx(&mut tx, &DbCtx { user_id: Some(user_id), role: "customer".into(), tenant_id: None, supplier_id: None }).await?;
    audit::log_raw(&mut tx, Some(user_id), Some("customer"), None, "customer.registered", "user", Some(&user_id.to_string()), json!({}), None).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "message": "Account created. You can log in now." }))))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/register-merchant", post(register_merchant))
        .route("/register-supplier", post(register_supplier))
        .route("/register-customer", post(register_customer))
}
