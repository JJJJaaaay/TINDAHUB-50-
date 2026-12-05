use crate::error::AppResult;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

pub type Tx = Transaction<'static, Postgres>;

#[derive(Clone, Debug, Default)]
pub struct DbCtx {
    pub user_id: Option<Uuid>,
    pub role: String,
    pub tenant_id: Option<Uuid>,
    pub supplier_id: Option<Uuid>,
}

impl DbCtx {
    pub fn anonymous(tenant_id: Option<Uuid>) -> Self {
        DbCtx { user_id: None, role: "anonymous".into(), tenant_id, supplier_id: None }
    }
    pub fn service(&self, tenant_id: Uuid) -> Self {
        DbCtx { user_id: self.user_id, role: "service".into(), tenant_id: Some(tenant_id), supplier_id: self.supplier_id }
    }
}

pub async fn set_ctx(tx: &mut Tx, ctx: &DbCtx) -> AppResult<()> {
    sqlx::query(
        "SELECT set_config('app.tenant_id', $1, true), set_config('app.user_id', $2, true), \
         set_config('app.role', $3, true), set_config('app.supplier_id', $4, true)",
    )
    .bind(ctx.tenant_id.map(|v| v.to_string()).unwrap_or_default())
    .bind(ctx.user_id.map(|v| v.to_string()).unwrap_or_default())
    .bind(&ctx.role)
    .bind(ctx.supplier_id.map(|v| v.to_string()).unwrap_or_default())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub async fn begin(pool: &PgPool, ctx: &DbCtx) -> AppResult<Tx> {
    let mut tx = pool.begin().await?;
    set_ctx(&mut tx, ctx).await?;
    Ok(tx)
}
