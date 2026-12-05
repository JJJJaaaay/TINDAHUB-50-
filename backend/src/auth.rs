use crate::{
    audit, db::DbCtx, error::*, rbac, security as sec, state::AppState,
};
use axum::{
    extract::{ConnectInfo, FromRequestParts, Path, Request, State},
    http::{header, request::Parts, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Extension, Json, Router,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;
use std::net::SocketAddr;
use uuid::Uuid;
use validator::Validate;

#[derive(Clone, Debug)]
pub struct ClientIp(pub Option<String>);

#[derive(Clone, Debug)]
pub struct UserInfo {
    pub id: Uuid,
    pub email: String,
    pub full_name: String,
    pub role: String,
}

#[derive(Clone, Debug)]
pub struct TenantCtx {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub status: String,
    pub kind: String,
    pub permissions: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Auth {
    pub user: UserInfo,
    pub session_id: Uuid,
    pub csrf: String,
    pub tenant: Option<TenantCtx>,
    pub memberships: Vec<TenantCtx>,
    pub supplier: Option<(Uuid, String)>,
    pub mfa_enabled: bool,
    pub mfa_pending: bool,
    pub enroll_required: bool,
    pub ip: Option<String>,
}

impl Auth {
    pub fn tenant_id_opt(&self) -> Option<Uuid> { self.tenant.as_ref().map(|t| t.id) }

    pub fn tenant_id(&self) -> AppResult<Uuid> {
        let t = self.tenant.as_ref().ok_or_else(|| forbidden("No business account is linked to this user"))?;
        if t.status != "active" {
            return Err(forbidden(format!("Your business account is {}", t.status)));
        }
        Ok(t.id)
    }

    pub fn can(&self, perm: &str) -> bool {
        match &self.tenant {
            Some(t) if t.status == "active" => t.kind == "owner" || t.permissions.iter().any(|p| p == perm),
            _ => false,
        }
    }

    pub fn require(&self, perm: &str) -> AppResult<()> {
        self.tenant_id()?;
        if self.can(perm) { Ok(()) } else { Err(forbidden(format!("Missing permission: {perm}"))) }
    }

    pub fn require_role(&self, roles: &[&str]) -> AppResult<()> {
        if roles.contains(&self.user.role.as_str()) { Ok(()) } else { Err(forbidden("Your role cannot access this resource")) }
    }

    pub fn require_merchant(&self) -> AppResult<Uuid> {
        self.require_role(&["merchant_owner", "staff"])?;
        self.tenant_id()
    }

    pub fn supplier_id(&self) -> AppResult<Uuid> {
        self.require_role(&["supplier"])?;
        match &self.supplier {
            Some((id, status)) if status == "active" => Ok(*id),
            Some((_, status)) => Err(forbidden(format!("Your supplier account is {status}"))),
            None => Err(forbidden("No supplier profile is linked to this user")),
        }
    }

    pub fn db_ctx(&self) -> DbCtx {
        DbCtx {
            user_id: Some(self.user.id),
            role: self.user.role.clone(),
            tenant_id: if matches!(self.user.role.as_str(), "merchant_owner" | "staff") { self.tenant_id_opt() } else { None },
            supplier_id: self.supplier.as_ref().map(|s| s.0),
        }
    }

    pub fn permissions_list(&self) -> Vec<String> {
        match &self.tenant {
            Some(t) if t.kind == "owner" => rbac::catalog(),
            Some(t) => t.permissions.clone(),
            None => vec![],
        }
    }
}

pub struct AuthAny(pub Auth);
pub struct MaybeAuth(pub Option<Auth>);

impl<S: Send + Sync> FromRequestParts<S> for MaybeAuth {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(MaybeAuth(parts.extensions.get::<Auth>().cloned().filter(|a| !a.mfa_pending)))
    }
}

fn from_ext(parts: &Parts) -> Result<Auth, AppError> {
    parts.extensions.get::<Auth>().cloned().ok_or(AppError::Unauthorized)
}

impl<S: Send + Sync> FromRequestParts<S> for Auth {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let a = from_ext(parts)?;
        if a.mfa_pending {
            return Err(forbidden("mfa_required: complete two-factor verification first"));
        }
        if a.enroll_required {
            return Err(forbidden("mfa_enrollment_required: this account must enable two-factor authentication"));
        }
        Ok(a)
    }
}

impl<S: Send + Sync> FromRequestParts<S> for AuthAny {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(AuthAny(from_ext(parts)?))
    }
}

pub fn cookie_name(secure: bool) -> &'static str {
    if secure { "__Host-tinda_sid" } else { "tinda_sid" }
}

fn session_cookie(secure: bool, value: &str, max_age: i64) -> String {
    format!("{}={}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{}", cookie_name(secure), value, max_age, if secure { "; Secure" } else { "" })
}

fn read_cookie(parts_headers: &axum::http::HeaderMap, name: &str) -> Option<String> {
    parts_headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|s| s.split(';')).find_map(|kv| {
        let (k, v) = kv.trim().split_once('=')?;
        if k == name { Some(v.to_string()) } else { None }
    })
}

#[derive(sqlx::FromRow)]
struct SessRow {
    id: Uuid,
    user_id: Uuid,
    csrf_token: String,
    active_tenant_id: Option<Uuid>,
    mfa_verified: bool,
    rotated_at: DateTime<Utc>,
    email: String,
    full_name: String,
    role: String,
    mfa_enabled: bool,
    token_current: bool,
}

#[derive(sqlx::FromRow)]
struct MemRow {
    tenant_id: Uuid,
    tenant_name: String,
    slug: String,
    tenant_status: String,
    kind: String,
    permissions: Vec<String>,
}

fn client_ip(req: &Request, trust_proxy: bool) -> Option<String> {
    if trust_proxy {
        if let Some(v) = req.headers().get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            if let Some(first) = v.split(',').next() {
                return Some(first.trim().to_string());
            }
        }
    }
    req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip().to_string())
}

fn is_unsafe(m: &Method) -> bool {
    !matches!(*m, Method::GET | Method::HEAD | Method::OPTIONS)
}

const PUBLIC_UNSAFE: &[&str] = &["/api/v1/auth/login", "/api/v1/auth/register-merchant", "/api/v1/auth/register-supplier", "/api/v1/auth/register-customer"];

pub async fn guard(State(st): State<AppState>, mut req: Request, next: Next) -> Response {
    let ip = client_ip(&req, st.cfg.trust_proxy);
    let ip_key = ip.clone().unwrap_or_else(|| "local".into());
    let path = req.uri().path().to_string();
    let method = req.method().clone();

    let auth_path = matches!(path.as_str(), "/api/v1/auth/login" | "/api/v1/auth/register-merchant" | "/api/v1/auth/register-supplier" | "/api/v1/auth/register-customer" | "/api/v1/auth/mfa/verify" | "/api/v1/auth/change-password");
    let (bucket, limit) = if auth_path { (format!("auth:{ip_key}"), st.cfg.login_rate_per_min) } else { (format!("api:{ip_key}"), st.cfg.api_rate_per_min) };
    if !st.limiter.allow(&bucket, limit) {
        return AppError::TooMany.into_response();
    }

    if is_unsafe(&method) {
        if let Some(origin) = req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
            let origin = origin.trim_end_matches('/');
            let host = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
            let same = origin == format!("http://{host}") || origin == format!("https://{host}");
            if !same && !st.cfg.allowed_origins.iter().any(|o| o == origin) {
                return forbidden("Request origin is not allowed").into_response();
            }
        }
    }

    req.extensions_mut().insert(ClientIp(ip.clone()));
    let mut rotate_to: Option<String> = None;

    if let Some(token) = read_cookie(req.headers(), cookie_name(st.cfg.cookie_secure)) {
        match load_session(&st, &token, ip.clone()).await {
            Ok(Some(mut auth)) => {
                if is_unsafe(&method) && !PUBLIC_UNSAFE.contains(&path.as_str()) {
                    let sent = req.headers().get("x-csrf-token").and_then(|v| v.to_str().ok()).unwrap_or("");
                    if !sec::ct_eq(sent, &auth.csrf) {
                        return forbidden("csrf: missing or invalid CSRF token").into_response();
                    }
                }
                auth.ip = ip.clone();
                if let Some(age_rot) = session_needs_rotation(&st.pool, auth.session_id, &token).await {
                    if age_rot {
                        if let Ok(new_token) = rotate_session(&st.pool, auth.session_id).await {
                            rotate_to = Some(new_token);
                        }
                    }
                }
                req.extensions_mut().insert(auth);
            }
            Ok(None) => {}
            Err(e) => return e.into_response(),
        }
    }

    let mut resp = next.run(req).await;
    if let Some(t) = rotate_to {
        let max = st.cfg.session_ttl_hours * 3600;
        if let Ok(v) = HeaderValue::from_str(&session_cookie(st.cfg.cookie_secure, &t, max)) {
            resp.headers_mut().append(header::SET_COOKIE, v);
        }
    }
    resp
}

async fn session_needs_rotation(pool: &PgPool, id: Uuid, token: &str) -> Option<bool> {
    sqlx::query_scalar::<_, bool>("SELECT token_hash = $2 AND rotated_at < now() - interval '15 minutes' FROM sessions WHERE id = $1")
        .bind(id)
        .bind(sec::sha256(token))
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
}

pub async fn rotate_session(pool: &PgPool, id: Uuid) -> AppResult<String> {
    let token = sec::random_token();
    sqlx::query("UPDATE sessions SET prev_token_hash = token_hash, token_hash = $2, rotated_at = now() WHERE id = $1")
        .bind(id)
        .bind(sec::sha256(&token))
        .execute(pool)
        .await?;
    Ok(token)
}

async fn load_session(st: &AppState, token: &str, ip: Option<String>) -> AppResult<Option<Auth>> {
    let hash = sec::sha256(token);
    let row: Option<SessRow> = sqlx::query_as(
        "SELECT s.id, s.user_id, s.csrf_token, s.active_tenant_id, s.mfa_verified, s.rotated_at, u.email, u.full_name, u.role, u.mfa_enabled, \
         (s.token_hash = $1) AS token_current \
         FROM sessions s JOIN users u ON u.id = s.user_id \
         WHERE (s.token_hash = $1 OR (s.prev_token_hash = $1 AND s.rotated_at > now() - interval '60 seconds')) \
         AND s.revoked_at IS NULL AND s.expires_at > now() AND u.status = 'active' \
         AND s.last_seen_at > now() - make_interval(mins => $2::int)",
    )
    .bind(&hash)
    .bind(st.cfg.session_idle_minutes as i32)
    .fetch_optional(&st.pool)
    .await?;
    let Some(r) = row else { return Ok(None) };
    let _ = r.token_current;
    let _ = r.rotated_at;
    sqlx::query("UPDATE sessions SET last_seen_at = now() WHERE id = $1 AND last_seen_at < now() - interval '1 minute'").bind(r.id).execute(&st.pool).await?;

    let mut memberships = vec![];
    let mut supplier = None;
    if matches!(r.role.as_str(), "merchant_owner" | "staff") {
        let rows: Vec<MemRow> = sqlx::query_as("SELECT * FROM auth_memberships($1)").bind(r.user_id).fetch_all(&st.pool).await?;
        memberships = rows
            .into_iter()
            .map(|m| TenantCtx { id: m.tenant_id, name: m.tenant_name, slug: m.slug, status: m.tenant_status, kind: m.kind, permissions: m.permissions })
            .collect();
    } else if r.role == "supplier" {
        supplier = sqlx::query_as::<_, (Uuid, String)>("SELECT id, status FROM auth_supplier($1)").bind(r.user_id).fetch_optional(&st.pool).await?;
    }
    let tenant = memberships
        .iter()
        .find(|m| Some(m.id) == r.active_tenant_id)
        .or_else(|| memberships.iter().find(|m| m.status == "active"))
        .or_else(|| memberships.first())
        .cloned();
    let mfa_pending = r.mfa_enabled && !r.mfa_verified;
    let enroll_required = r.role == "platform_admin" && st.cfg.require_admin_mfa && !r.mfa_enabled;
    Ok(Some(Auth {
        user: UserInfo { id: r.user_id, email: r.email, full_name: r.full_name, role: r.role },
        session_id: r.id,
        csrf: r.csrf_token,
        tenant,
        memberships,
        supplier,
        mfa_enabled: r.mfa_enabled,
        mfa_pending,
        enroll_required,
        ip,
    }))
}

pub fn me_json(a: &Auth) -> Value {
    json!({
        "user": { "id": a.user.id, "email": a.user.email, "full_name": a.user.full_name, "role": a.user.role, "mfa_enabled": a.mfa_enabled },
        "tenant": a.tenant.as_ref().map(|t| json!({ "id": t.id, "name": t.name, "slug": t.slug, "status": t.status, "kind": t.kind })),
        "memberships": a.memberships.iter().map(|t| json!({ "id": t.id, "name": t.name, "slug": t.slug, "status": t.status, "kind": t.kind })).collect::<Vec<_>>(),
        "permissions": a.permissions_list(),
        "supplier": a.supplier.as_ref().map(|(id, s)| json!({ "id": id, "status": s })),
        "csrf_token": a.csrf,
        "mfa_required": a.mfa_pending,
        "mfa_enrollment_required": a.enroll_required,
    })
}

pub async fn create_session(st: &AppState, user_id: Uuid, mfa_verified: bool, ip: Option<&str>, ua: Option<&str>) -> AppResult<(String, Uuid)> {
    let token = sec::random_token();
    let csrf = sec::random_token();
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO sessions (user_id, token_hash, csrf_token, mfa_verified, expires_at, ip, user_agent) \
         VALUES ($1, $2, $3, $4, now() + make_interval(hours => $5::int), $6, $7) RETURNING id",
    )
    .bind(user_id)
    .bind(sec::sha256(&token))
    .bind(csrf)
    .bind(mfa_verified)
    .bind(st.cfg.session_ttl_hours as i32)
    .bind(ip)
    .bind(ua.map(|u| u.chars().take(200).collect::<String>()))
    .fetch_one(&st.pool)
    .await?;
    Ok((token, id))
}

fn with_cookie(st: &AppState, token: &str, body: Value) -> Response {
    let mut resp = Json(body).into_response();
    if let Ok(v) = HeaderValue::from_str(&session_cookie(st.cfg.cookie_secure, token, st.cfg.session_ttl_hours * 3600)) {
        resp.headers_mut().append(header::SET_COOKIE, v);
    }
    resp
}

#[derive(Deserialize, Validate)]
struct LoginReq {
    #[validate(email, length(max = 254))]
    email: String,
    #[validate(length(min = 1, max = 256))]
    password: String,
}

#[derive(sqlx::FromRow)]
struct UserRow {
    id: Uuid,
    password_hash: String,
    status: String,
    mfa_enabled: bool,
    locked_until: Option<DateTime<Utc>>,
}

async fn login(State(st): State<AppState>, Extension(ClientIp(ip)): Extension<ClientIp>, headers: axum::http::HeaderMap, Json(body): Json<LoginReq>) -> AppResult<Response> {
    body.validate()?;
    let email = body.email.trim().to_lowercase();
    let user: Option<UserRow> = sqlx::query_as("SELECT id, password_hash, status, mfa_enabled, locked_until FROM users WHERE lower(email) = $1").bind(&email).fetch_optional(&st.pool).await?;
    let generic = || AppError::Forbidden("Invalid email or password".into());
    let Some(user) = user else {
        let _ = sec::verify_password(body.password, st.dummy_hash.to_string()).await;
        record_attempt(&st, &email, ip.as_deref(), false, None).await?;
        return Err(generic());
    };
    if user.locked_until.map(|l| l > Utc::now()).unwrap_or(false) {
        record_attempt(&st, &email, ip.as_deref(), false, Some(user.id)).await?;
        return Err(AppError::TooMany);
    }
    let ok = sec::verify_password(body.password, user.password_hash.clone()).await;
    if !ok || user.status != "active" {
        sqlx::query("UPDATE users SET failed_logins = failed_logins + 1, locked_until = CASE WHEN failed_logins + 1 >= 5 THEN now() + interval '15 minutes' ELSE locked_until END WHERE id = $1").bind(user.id).execute(&st.pool).await?;
        record_attempt(&st, &email, ip.as_deref(), false, Some(user.id)).await?;
        return Err(generic());
    }
    sqlx::query("UPDATE users SET failed_logins = 0, locked_until = NULL, last_login_at = now() WHERE id = $1").bind(user.id).execute(&st.pool).await?;
    let ua = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok());
    let (token, session_id) = create_session(&st, user.id, !user.mfa_enabled, ip.as_deref(), ua).await?;
    record_attempt(&st, &email, ip.as_deref(), true, Some(user.id)).await?;
    let a = load_session(&st, &token, ip).await?.ok_or(AppError::Unauthorized)?;
    let _ = session_id;
    Ok(with_cookie(&st, &token, me_json(&a)))
}

async fn record_attempt(st: &AppState, email: &str, ip: Option<&str>, success: bool, user: Option<Uuid>) -> AppResult<()> {
    sqlx::query("INSERT INTO login_attempts (email, ip, success) VALUES ($1, $2, $3)").bind(email).bind(ip).bind(success).execute(&st.pool).await?;
    let ctx = DbCtx { user_id: user, role: "anonymous".into(), tenant_id: None, supplier_id: None };
    let mut tx = crate::db::begin(&st.pool, &ctx).await?;
    audit::log_raw(&mut tx, user, None, None, if success { "auth.login" } else { "auth.login_failed" }, "user", user.map(|u| u.to_string()).as_deref(), json!({ "email": email }), ip).await?;
    tx.commit().await?;
    Ok(())
}

async fn logout(State(st): State<AppState>, AuthAny(a): AuthAny) -> AppResult<Response> {
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE id = $1").bind(a.session_id).execute(&st.pool).await?;
    let mut tx = crate::db::begin(&st.pool, &a.db_ctx()).await?;
    audit::log(&mut tx, &a, "auth.logout", "session", Some(&a.session_id.to_string()), json!({})).await?;
    tx.commit().await?;
    let mut resp = Json(json!({ "ok": true })).into_response();
    if let Ok(v) = HeaderValue::from_str(&session_cookie(st.cfg.cookie_secure, "", 0)) {
        resp.headers_mut().append(header::SET_COOKIE, v);
    }
    Ok(resp)
}

async fn me(AuthAny(a): AuthAny) -> Json<Value> {
    Json(me_json(&a))
}

#[derive(Deserialize)]
struct SwitchReq { tenant_id: Uuid }

async fn switch_tenant(State(st): State<AppState>, a: Auth, Json(b): Json<SwitchReq>) -> AppResult<Json<Value>> {
    if !a.memberships.iter().any(|m| m.id == b.tenant_id) {
        return Err(forbidden("You are not a member of that business"));
    }
    sqlx::query("UPDATE sessions SET active_tenant_id = $2 WHERE id = $1").bind(a.session_id).bind(b.tenant_id).execute(&st.pool).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn list_sessions(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', id, 'created_at', created_at, 'last_seen_at', last_seen_at, 'ip', ip, 'user_agent', user_agent, 'current', id = $2) \
         FROM sessions WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > now() ORDER BY created_at DESC",
    )
    .bind(a.user.id)
    .bind(a.session_id)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(json!({ "data": rows })))
}

async fn revoke_session(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    let n = sqlx::query("UPDATE sessions SET revoked_at = now() WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL").bind(id).bind(a.user.id).execute(&st.pool).await?.rows_affected();
    if n == 0 { return Err(AppError::NotFound); }
    let mut tx = crate::db::begin(&st.pool, &a.db_ctx()).await?;
    audit::log(&mut tx, &a, "auth.session_revoked", "session", Some(&id.to_string()), json!({})).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ChangePw { current_password: String, new_password: String }

async fn change_password(State(st): State<AppState>, a: Auth, Json(b): Json<ChangePw>) -> AppResult<Response> {
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1").bind(a.user.id).fetch_one(&st.pool).await?;
    if !sec::verify_password(b.current_password, hash).await {
        return Err(forbidden("Current password is incorrect"));
    }
    sec::validate_password(&b.new_password, &a.user.email)?;
    let new_hash = sec::hash_password(b.new_password).await?;
    sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1").bind(a.user.id).bind(new_hash).execute(&st.pool).await?;
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND id <> $2 AND revoked_at IS NULL").bind(a.user.id).bind(a.session_id).execute(&st.pool).await?;
    let token = rotate_session(&st.pool, a.session_id).await?;
    let mut tx = crate::db::begin(&st.pool, &a.db_ctx()).await?;
    audit::log(&mut tx, &a, "auth.password_changed", "user", Some(&a.user.id.to_string()), json!({})).await?;
    tx.commit().await?;
    Ok(with_cookie(&st, &token, json!({ "ok": true })))
}

#[derive(Deserialize)]
struct CodeReq { code: String }

async fn mfa_setup(State(st): State<AppState>, AuthAny(a): AuthAny) -> AppResult<Json<Value>> {
    if a.mfa_pending { return Err(forbidden("mfa_required")); }
    if a.mfa_enabled { return Err(conflict("Two-factor authentication is already enabled")); }
    let secret = sec::new_totp_secret();
    let enc = sec::encrypt_secret(&st.cfg.mfa_key, &secret)?;
    sqlx::query("UPDATE users SET mfa_pending_secret = $2 WHERE id = $1").bind(a.user.id).bind(enc).execute(&st.pool).await?;
    let uri = format!("otpauth://totp/TindaHUB:{}?secret={}&issuer=TindaHUB&digits=6&period=30", a.user.email, secret);
    Ok(Json(json!({ "secret": secret, "otpauth_uri": uri })))
}

async fn mfa_enable(State(st): State<AppState>, AuthAny(a): AuthAny, Json(b): Json<CodeReq>) -> AppResult<Response> {
    if a.mfa_pending { return Err(forbidden("mfa_required")); }
    let pending: Option<String> = sqlx::query_scalar("SELECT mfa_pending_secret FROM users WHERE id = $1").bind(a.user.id).fetch_one(&st.pool).await?;
    let secret = sec::decrypt_secret(&st.cfg.mfa_key, &pending.ok_or_else(|| bad("Start setup first"))?)?;
    let step = sec::verify_totp(&secret, &b.code).ok_or_else(|| invalid("That code is not valid"))?;
    let enc = sec::encrypt_secret(&st.cfg.mfa_key, &secret)?;
    let mut codes = vec![];
    let mut tx = st.pool.begin().await?;
    sqlx::query("UPDATE users SET mfa_secret = $2, mfa_pending_secret = NULL, mfa_enabled = true, mfa_last_step = $3 WHERE id = $1").bind(a.user.id).bind(enc).bind(step).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM mfa_recovery_codes WHERE user_id = $1").bind(a.user.id).execute(&mut *tx).await?;
    for _ in 0..8 {
        let c = sec::recovery_code();
        sqlx::query("INSERT INTO mfa_recovery_codes (user_id, code_hash) VALUES ($1, $2)").bind(a.user.id).bind(hex::encode(sec::sha256(&c))).execute(&mut *tx).await?;
        codes.push(c);
    }
    sqlx::query("UPDATE sessions SET mfa_verified = true WHERE id = $1").bind(a.session_id).execute(&mut *tx).await?;
    tx.commit().await?;
    let token = rotate_session(&st.pool, a.session_id).await?;
    let mut atx = crate::db::begin(&st.pool, &a.db_ctx()).await?;
    audit::log(&mut atx, &a, "auth.mfa_enabled", "user", Some(&a.user.id.to_string()), json!({})).await?;
    atx.commit().await?;
    Ok(with_cookie(&st, &token, json!({ "ok": true, "recovery_codes": codes })))
}

async fn mfa_verify(State(st): State<AppState>, AuthAny(a): AuthAny, Json(b): Json<CodeReq>) -> AppResult<Response> {
    if !a.mfa_pending { return Err(bad("No two-factor verification is pending")); }
    let (enc, last): (Option<String>, Option<i64>) = sqlx::query_as("SELECT mfa_secret, mfa_last_step FROM users WHERE id = $1").bind(a.user.id).fetch_one(&st.pool).await?;
    let secret = sec::decrypt_secret(&st.cfg.mfa_key, &enc.ok_or(AppError::Unauthorized)?)?;
    let code = b.code.trim().to_lowercase();
    let mut ok = false;
    if code.len() == 6 {
        if let Some(step) = sec::verify_totp(&secret, &code) {
            if last.map(|l| step > l).unwrap_or(true) {
                sqlx::query("UPDATE users SET mfa_last_step = $2 WHERE id = $1").bind(a.user.id).bind(step).execute(&st.pool).await?;
                ok = true;
            }
        }
    } else {
        let n = sqlx::query("UPDATE mfa_recovery_codes SET used_at = now() WHERE user_id = $1 AND code_hash = $2 AND used_at IS NULL").bind(a.user.id).bind(hex::encode(sec::sha256(&code))).execute(&st.pool).await?.rows_affected();
        ok = n == 1;
    }
    let mut tx = crate::db::begin(&st.pool, &a.db_ctx()).await?;
    audit::log(&mut tx, &a, if ok { "auth.mfa_verified" } else { "auth.mfa_failed" }, "user", Some(&a.user.id.to_string()), json!({})).await?;
    tx.commit().await?;
    if !ok { return Err(forbidden("That code is not valid")); }
    sqlx::query("UPDATE sessions SET mfa_verified = true WHERE id = $1").bind(a.session_id).execute(&st.pool).await?;
    let token = rotate_session(&st.pool, a.session_id).await?;
    let mut a2 = a.clone();
    a2.mfa_pending = false;
    Ok(with_cookie(&st, &token, me_json(&a2)))
}

#[derive(Deserialize)]
struct MfaDisable { password: String, code: String }

async fn mfa_disable(State(st): State<AppState>, a: Auth, Json(b): Json<MfaDisable>) -> AppResult<Json<Value>> {
    if a.user.role == "platform_admin" && st.cfg.require_admin_mfa {
        return Err(forbidden("Platform administrators must keep two-factor authentication enabled"));
    }
    let (hash, enc): (String, Option<String>) = sqlx::query_as("SELECT password_hash, mfa_secret FROM users WHERE id = $1").bind(a.user.id).fetch_one(&st.pool).await?;
    if !sec::verify_password(b.password, hash).await { return Err(forbidden("Password is incorrect")); }
    let secret = sec::decrypt_secret(&st.cfg.mfa_key, &enc.ok_or_else(|| bad("Two-factor authentication is not enabled"))?)?;
    if sec::verify_totp(&secret, &b.code).is_none() { return Err(forbidden("That code is not valid")); }
    sqlx::query("UPDATE users SET mfa_enabled = false, mfa_secret = NULL, mfa_last_step = NULL WHERE id = $1").bind(a.user.id).execute(&st.pool).await?;
    sqlx::query("DELETE FROM mfa_recovery_codes WHERE user_id = $1").bind(a.user.id).execute(&st.pool).await?;
    let mut tx = crate::db::begin(&st.pool, &a.db_ctx()).await?;
    audit::log(&mut tx, &a, "auth.mfa_disabled", "user", Some(&a.user.id.to_string()), json!({})).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route("/me", get(me))
        .route("/switch-tenant", post(switch_tenant))
        .route("/sessions", get(list_sessions))
        .route("/sessions/{id}", delete(revoke_session))
        .route("/change-password", post(change_password))
        .route("/mfa/setup", post(mfa_setup))
        .route("/mfa/enable", post(mfa_enable))
        .route("/mfa/verify", post(mfa_verify))
        .route("/mfa/disable", post(mfa_disable))
        .merge(crate::register::routes())
}

pub fn status_ok() -> StatusCode { StatusCode::OK }
