use std::{net::SocketAddr, sync::Arc};
use tindahub::{config::Config, ratelimit::RateLimiter, router, security, state::AppState};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt().with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,sqlx=warn".into())).init();
    let cfg = Config::from_env()?;

    if let Some(url) = &cfg.migrate_url {
        let migrate_pool = sqlx::postgres::PgPoolOptions::new().max_connections(1).connect(url).await?;
        sqlx::migrate!("./migrations").run(&migrate_pool).await?;
        tracing::info!("migrations applied");
    }

    let pool = sqlx::postgres::PgPoolOptions::new().max_connections(15).connect(&cfg.database_url).await?;
    let (is_super, bypass): (bool, bool) = sqlx::query_as("SELECT rolsuper, rolbypassrls FROM pg_roles WHERE rolname = current_user").fetch_one(&pool).await?;
    if is_super || bypass {
        anyhow::bail!("DATABASE_URL must use a role without SUPERUSER or BYPASSRLS, otherwise row-level security does not apply");
    }

    let dummy = security::hash_password("dummy-password-for-timing-1".into()).await.map_err(|_| anyhow::anyhow!("hash init"))?;
    let state = AppState { pool, cfg: Arc::new(cfg.clone()), limiter: Arc::new(RateLimiter::new()), dummy_hash: Arc::new(dummy) };
    let app = router::build(state);
    let listener = tokio::net::TcpListener::bind(&cfg.bind).await?;
    tracing::info!("listening on {}", cfg.bind);
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await?;
    Ok(())
}
