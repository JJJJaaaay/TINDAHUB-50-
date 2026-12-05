use tindahub::{config::Config, security};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    let cfg = Config::from_env()?;
    let email = std::env::var("SEED_ADMIN_EMAIL").unwrap_or_else(|_| "admin@tindahub.test".into()).to_lowercase();
    let password = std::env::var("SEED_ADMIN_PASSWORD").map_err(|_| anyhow::anyhow!("SEED_ADMIN_PASSWORD is required"))?;
    security::validate_password(&password, &email).map_err(|_| anyhow::anyhow!("Password must be 10+ characters with a letter and a number"))?;
    let pool = sqlx::postgres::PgPoolOptions::new().max_connections(2).connect(&cfg.database_url).await?;
    let hash = security::hash_password(password).await.map_err(|_| anyhow::anyhow!("hash failed"))?;
    let n = sqlx::query("INSERT INTO users (email, password_hash, full_name, role) VALUES ($1, $2, 'Platform Administrator', 'platform_admin') ON CONFLICT DO NOTHING")
        .bind(&email).bind(hash).execute(&pool).await?.rows_affected();
    println!("{}", if n == 1 { format!("Created platform administrator {email}") } else { format!("Platform administrator {email} already exists") });
    Ok(())
}
