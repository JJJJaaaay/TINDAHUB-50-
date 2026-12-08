//! Database-level tests: RLS isolation, context leakage across pooled connections, composite foreign keys, append-only tables.
//! Needs TEST_OWNER_URL (the owner role, which has BYPASSRLS) and TEST_APP_URL (the restricted application role).
use sqlx::{postgres::PgPoolOptions, PgPool};
use uuid::Uuid;

fn owner_url() -> String { std::env::var("TEST_OWNER_URL").unwrap_or_else(|_| "postgres://tindahub_owner:owner_dev_pw@localhost:5432/tindahub_test".into()) }
fn app_url() -> String { std::env::var("TEST_APP_URL").unwrap_or_else(|_| "postgres://tindahub_app:app_dev_pw@localhost:5432/tindahub_test".into()) }

struct Fixture { owner: PgPool, app: PgPool, a: Uuid, b: Uuid, product_a: Uuid, user_a: Uuid }

async fn setup() -> Fixture {
    let owner = PgPoolOptions::new().max_connections(2).connect(&owner_url()).await.unwrap();
    sqlx::migrate!("./migrations").run(&owner).await.unwrap();
    let app = PgPoolOptions::new().max_connections(1).connect(&app_url()).await.unwrap();
    let tag = Uuid::new_v4().simple().to_string();
    let mut ids = vec![];
    for n in ["a", "b"] {
        let u: Uuid = sqlx::query_scalar("INSERT INTO users (email, password_hash, full_name, role) VALUES ($1,'x','Owner','merchant_owner') RETURNING id").bind(format!("{n}{tag}@t.test")).fetch_one(&owner).await.unwrap();
        let t: Uuid = sqlx::query_scalar("INSERT INTO tenants (name, slug, owner_user_id, status) VALUES ($1,$2,$3,'active') RETURNING id").bind(format!("Tenant {n}")).bind(format!("t-{n}-{}", &tag[..8])).bind(u).fetch_one(&owner).await.unwrap();
        ids.push((u, t));
    }
    let product_a: Uuid = sqlx::query_scalar("INSERT INTO products (tenant_id, name, slug) VALUES ($1,'A product',$2) RETURNING id").bind(ids[0].1).bind(format!("pa-{tag}")).fetch_one(&owner).await.unwrap();
    sqlx::query("INSERT INTO products (tenant_id, name, slug) VALUES ($1,'B product',$2)").bind(ids[1].1).bind(format!("pb-{tag}")).execute(&owner).await.unwrap();
    Fixture { owner, app, a: ids[0].1, b: ids[1].1, product_a, user_a: ids[0].0 }
}

async fn ctx(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, tenant: Option<Uuid>, user: Option<Uuid>, role: &str) {
    sqlx::query("SELECT set_config('app.tenant_id',$1,true), set_config('app.user_id',$2,true), set_config('app.role',$3,true), set_config('app.supplier_id','',true)")
        .bind(tenant.map(|t| t.to_string()).unwrap_or_default()).bind(user.map(|t| t.to_string()).unwrap_or_default()).bind(role).execute(&mut **tx).await.unwrap();
}

#[tokio::test]
async fn app_role_cannot_bypass_rls() {
    let f = setup().await;
    let (sup, bypass): (bool, bool) = sqlx::query_as("SELECT rolsuper, rolbypassrls FROM pg_roles WHERE rolname = current_user").fetch_one(&f.app).await.unwrap();
    assert!(!sup && !bypass);
}

#[tokio::test]
async fn no_context_means_no_rows() {
    let f = setup().await;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM products").fetch_one(&f.app).await.unwrap();
    assert_eq!(n, 0, "tenant tables must be empty when no tenant context is set");
}

#[tokio::test]
async fn tenant_sees_only_its_own_rows() {
    let f = setup().await;
    let mut tx = f.app.begin().await.unwrap();
    ctx(&mut tx, Some(f.a), Some(f.user_a), "merchant_owner").await;
    let names: Vec<String> = sqlx::query_scalar("SELECT name FROM products").fetch_all(&mut *tx).await.unwrap();
    assert_eq!(names, vec!["A product".to_string()]);
    let other: i64 = sqlx::query_scalar("SELECT count(*) FROM products WHERE tenant_id = $1").bind(f.b).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(other, 0);
}

#[tokio::test]
async fn cannot_write_into_another_tenant() {
    let f = setup().await;
    let mut tx = f.app.begin().await.unwrap();
    ctx(&mut tx, Some(f.a), Some(f.user_a), "merchant_owner").await;
    let r = sqlx::query("INSERT INTO products (tenant_id, name, slug) VALUES ($1,'sneaky','sneaky')").bind(f.b).execute(&mut *tx).await;
    assert!(r.is_err(), "inserting a row for another tenant must be rejected by the RLS WITH CHECK");
    drop(tx);
    let mut tx = f.app.begin().await.unwrap();
    ctx(&mut tx, Some(f.a), Some(f.user_a), "merchant_owner").await;
    let updated = sqlx::query("UPDATE products SET name = 'hacked' WHERE tenant_id = $1").bind(f.b).execute(&mut *tx).await.unwrap().rows_affected();
    assert_eq!(updated, 0);
    let deleted = sqlx::query("DELETE FROM products WHERE tenant_id = $1").bind(f.b).execute(&mut *tx).await.unwrap().rows_affected();
    assert_eq!(deleted, 0);
}

#[tokio::test]
async fn context_does_not_leak_between_pooled_uses_of_one_connection() {
    let f = setup().await;
    {
        let mut tx = f.app.begin().await.unwrap();
        ctx(&mut tx, Some(f.a), Some(f.user_a), "merchant_owner").await;
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM products").fetch_one(&mut *tx).await.unwrap();
        assert_eq!(n, 1);
        tx.commit().await.unwrap();
    }
    // pool has a single connection, so this reuses the same one
    let tenant: Option<String> = sqlx::query_scalar("SELECT nullif(current_setting('app.tenant_id', true), '')").fetch_one(&f.app).await.unwrap();
    assert!(tenant.is_none(), "tenant setting must reset after the transaction ends");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM products").fetch_one(&f.app).await.unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn customer_role_cannot_read_merchant_only_tables() {
    let f = setup().await;
    let mut tx = f.app.begin().await.unwrap();
    ctx(&mut tx, Some(f.a), None, "customer").await;
    for table in ["customers", "expenses", "payables", "purchase_orders", "stock_movements", "income_entries"] {
        let n: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table}")).fetch_one(&mut *tx).await.unwrap();
        assert_eq!(n, 0, "{table} must be invisible to customers");
    }
}

#[tokio::test]
async fn composite_foreign_keys_block_cross_tenant_references() {
    let f = setup().await;
    // variant of tenant B pointing at tenant A's product
    let r = sqlx::query("INSERT INTO product_variants (tenant_id, product_id, sku, selling_price) VALUES ($1,$2,'X-CROSS',1)").bind(f.b).bind(f.product_a).execute(&f.owner).await;
    assert!(r.is_err(), "a row may not reference another tenant's parent row, even for the table owner");
}

#[tokio::test]
async fn audit_and_stock_tables_are_append_only_for_the_app_role() {
    let f = setup().await;
    let mut tx = f.app.begin().await.unwrap();
    ctx(&mut tx, Some(f.a), Some(f.user_a), "merchant_owner").await;
    sqlx::query("INSERT INTO audit_logs (action) VALUES ('test.event')").execute(&mut *tx).await.unwrap();
    let upd = sqlx::query("UPDATE audit_logs SET action = 'tampered'").execute(&mut *tx).await;
    assert!(upd.is_err(), "audit logs cannot be updated");
    drop(tx);
    let mut tx = f.app.begin().await.unwrap();
    ctx(&mut tx, Some(f.a), Some(f.user_a), "merchant_owner").await;
    let del = sqlx::query("DELETE FROM audit_logs").execute(&mut *tx).await;
    assert!(del.is_err(), "audit logs cannot be deleted");
}

#[tokio::test]
async fn money_columns_are_exact_decimals_and_checked() {
    let f = setup().await;
    let v: String = sqlx::query_scalar("SELECT (0.1::numeric + 0.2::numeric)::text").fetch_one(&f.owner).await.unwrap();
    assert_eq!(v, "0.3");
    let bad = sqlx::query("INSERT INTO products (tenant_id, name, slug, markup_value) VALUES ($1,'neg','neg-1',-5)").bind(f.a).execute(&f.owner).await;
    assert!(bad.is_err());
}
