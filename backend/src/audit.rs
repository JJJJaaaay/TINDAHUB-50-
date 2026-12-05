use crate::{auth::Auth, db::Tx, error::AppResult};
use serde_json::Value;

const SENSITIVE: &[&str] = &["password", "password_hash", "secret", "token", "mfa_secret", "code", "payout_details"];

pub fn scrub(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, val)| {
                    let key = k.to_lowercase();
                    if SENSITIVE.iter().any(|s| key.contains(s)) { (k.clone(), Value::String("[redacted]".into())) } else { (k.clone(), scrub(val)) }
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(scrub).collect()),
        other => other.clone(),
    }
}

pub async fn log(tx: &mut Tx, auth: &Auth, action: &str, resource_type: &str, resource_id: Option<&str>, detail: Value) -> AppResult<()> {
    log_raw(tx, Some(auth.user.id), Some(&auth.user.role), auth.tenant_id_opt(), action, resource_type, resource_id, detail, auth.ip.as_deref()).await
}

#[allow(clippy::too_many_arguments)]
pub async fn log_raw(
    tx: &mut Tx,
    actor: Option<uuid::Uuid>,
    role: Option<&str>,
    tenant: Option<uuid::Uuid>,
    action: &str,
    resource_type: &str,
    resource_id: Option<&str>,
    detail: Value,
    ip: Option<&str>,
) -> AppResult<()> {
    sqlx::query("INSERT INTO audit_logs (actor_user_id, actor_role, tenant_id, action, resource_type, resource_id, detail, ip) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)")
        .bind(actor).bind(role).bind(tenant).bind(action).bind(resource_type).bind(resource_id).bind(scrub(&detail)).bind(ip)
        .execute(&mut **tx).await?;
    Ok(())
}
