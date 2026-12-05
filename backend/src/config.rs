use std::env;

#[derive(Clone, Debug)]
pub struct Config {
    pub database_url: String,
    pub migrate_url: Option<String>,
    pub bind: String,
    pub prod: bool,
    pub cookie_secure: bool,
    pub allowed_origins: Vec<String>,
    pub trust_proxy: bool,
    pub upload_dir: String,
    pub frontend_dist: Option<String>,
    pub session_ttl_hours: i64,
    pub session_idle_minutes: i64,
    pub mfa_key: [u8; 32],
    pub require_admin_mfa: bool,
    pub pg_dump: String,
    pub backup_dir: String,
    pub backup_url: Option<String>,
    pub login_rate_per_min: u32,
    pub api_rate_per_min: u32,
}

fn get(name: &str) -> Option<String> {
    env::var(name).ok().filter(|v| !v.trim().is_empty())
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let prod = get("APP_ENV").map(|v| v == "production").unwrap_or(false);
        let key_hex = get("MFA_ENC_KEY");
        if prod && key_hex.is_none() {
            anyhow::bail!("MFA_ENC_KEY is required in production");
        }
        let key_hex = key_hex.unwrap_or_else(|| "00".repeat(32));
        let key_bytes = hex::decode(&key_hex).map_err(|_| anyhow::anyhow!("MFA_ENC_KEY must be 64 hex characters"))?;
        let mfa_key: [u8; 32] = key_bytes.try_into().map_err(|_| anyhow::anyhow!("MFA_ENC_KEY must be 32 bytes"))?;
        Ok(Config {
            database_url: get("DATABASE_URL").ok_or_else(|| anyhow::anyhow!("DATABASE_URL is required"))?,
            migrate_url: get("MIGRATION_DATABASE_URL"),
            bind: get("BIND_ADDR").unwrap_or_else(|| "127.0.0.1:8080".into()),
            prod,
            cookie_secure: get("COOKIE_SECURE").map(|v| v == "true").unwrap_or(prod),
            allowed_origins: get("ALLOWED_ORIGINS")
                .unwrap_or_else(|| "http://localhost:5173".into())
                .split(',')
                .map(|s| s.trim().trim_end_matches('/').to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            trust_proxy: get("TRUST_PROXY").map(|v| v == "true").unwrap_or(false),
            upload_dir: get("UPLOAD_DIR").unwrap_or_else(|| "./uploads".into()),
            frontend_dist: get("FRONTEND_DIST"),
            session_ttl_hours: get("SESSION_TTL_HOURS").and_then(|v| v.parse().ok()).unwrap_or(8),
            session_idle_minutes: get("SESSION_IDLE_MINUTES").and_then(|v| v.parse().ok()).unwrap_or(120),
            mfa_key,
            require_admin_mfa: get("REQUIRE_ADMIN_MFA").map(|v| v == "true").unwrap_or(true),
            pg_dump: get("PG_DUMP_PATH").unwrap_or_else(|| "pg_dump".into()),
            backup_dir: get("BACKUP_DIR").unwrap_or_else(|| "./backups".into()),
            backup_url: get("BACKUP_DATABASE_URL"),
            login_rate_per_min: get("LOGIN_RATE_PER_MIN").and_then(|v| v.parse().ok()).unwrap_or(20),
            api_rate_per_min: get("API_RATE_PER_MIN").and_then(|v| v.parse().ok()).unwrap_or(900),
        })
    }
}
