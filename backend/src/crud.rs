use crate::{audit, auth::Auth, db, error::*, state::AppState, util::*};
use axum::{
    extract::{Path, Query as AxQuery, State},
    http::StatusCode,
    routing::get,
    Json, Router,
};
use serde_json::{json, Map, Value};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq)]
pub enum Scope { Merchant, Supplier, Admin, Customer }

pub struct Res {
    pub name: &'static str,
    pub table: &'static str,
    pub perm: &'static str,
    pub scope: Scope,
    pub cols: &'static [&'static str],
    pub required: &'static [&'static str],
    pub search: &'static [&'static str],
    pub filters: &'static [&'static str],
    pub sorts: &'static [&'static str],
    pub fixed: &'static [(&'static str, &'static str)],
    pub mutable_where: Option<&'static str>,
    pub no_delete: bool,
    pub inject_supplier: bool,
    pub inject_user: bool,
}

const BASE: Res = Res {
    name: "", table: "", perm: "", scope: Scope::Merchant, cols: &[], required: &[], search: &[], filters: &[], sorts: &["created_at"],
    fixed: &[], mutable_where: None, no_delete: false, inject_supplier: false, inject_user: false,
};

pub static RESOURCES: &[Res] = &[
    Res { name: "categories", table: "categories", perm: "products", cols: &["name", "slug", "parent_id", "sort_order", "active"], required: &["name", "slug"], search: &["name"], filters: &["parent_id", "active"], sorts: &["name", "sort_order", "created_at"], ..BASE },
    Res { name: "products", table: "products", perm: "products", cols: &["category_id", "name", "slug", "description", "image_urls", "attributes", "status", "is_featured", "inventory_method", "pricing_method", "markup_value"], required: &["name", "slug"], search: &["name", "description", "slug"], filters: &["status", "category_id", "is_featured", "inventory_method"], sorts: &["name", "created_at", "status"], ..BASE },
    Res { name: "variants", table: "product_variants", perm: "products", cols: &["product_id", "sku", "name", "options", "selling_price", "cost_price", "low_stock_threshold", "image_url", "active"], required: &["product_id", "sku", "selling_price"], search: &["sku", "name"], filters: &["product_id", "active"], sorts: &["sku", "selling_price", "created_at"], ..BASE },
    Res { name: "supplier-links", table: "product_supplier_links", perm: "suppliers", cols: &["variant_id", "supplier_id", "supplier_product_id", "supplier_sku", "supplier_cost", "supplier_stock", "is_preferred", "lead_days", "active"], required: &["variant_id", "supplier_id", "supplier_cost"], search: &["supplier_sku"], filters: &["variant_id", "supplier_id", "is_preferred"], sorts: &["created_at", "supplier_cost"], ..BASE },
    Res { name: "locations", table: "warehouse_locations", perm: "warehouse", cols: &["code", "name", "kind", "active"], required: &["code", "name"], search: &["code", "name"], filters: &["kind", "active"], sorts: &["code", "created_at"], ..BASE },
    Res { name: "customers", table: "customers", perm: "customers", cols: &["name", "email", "phone", "address", "notes", "tags", "is_active"], required: &["name"], search: &["name", "email", "phone"], filters: &["is_active", "source"], sorts: &["name", "created_at"], ..BASE },
    Res { name: "segments", table: "segments", perm: "crm", cols: &["name", "description", "criteria"], required: &["name"], search: &["name"], filters: &[], sorts: &["name", "created_at"], ..BASE },
    Res { name: "shipping-options", table: "shipping_options", perm: "settings", cols: &["name", "kind", "fee", "free_over", "provinces", "provider", "est_days", "active"], required: &["name"], search: &["name"], filters: &["kind", "active"], sorts: &["name", "created_at"], ..BASE },
    Res { name: "discounts", table: "discounts", perm: "promotions", cols: &["code", "name", "kind", "value", "min_purchase", "starts_at", "ends_at", "usage_limit", "product_id", "category_id", "active"], required: &["code", "name", "kind"], search: &["code", "name"], filters: &["kind", "active"], sorts: &["created_at", "code"], ..BASE },
    Res { name: "campaigns", table: "campaigns", perm: "crm", cols: &["name", "segment_id", "channel", "subject", "body"], required: &["name", "subject", "body"], search: &["name", "subject"], filters: &["status", "channel"], sorts: &["created_at", "name"], mutable_where: Some("status = 'draft'"), ..BASE },
    Res { name: "automations", table: "automation_rules", perm: "crm", cols: &["name", "trigger_event", "action", "config", "active"], required: &["name", "trigger_event", "action"], search: &["name"], filters: &["trigger_event", "active"], sorts: &["created_at", "name"], ..BASE },
    Res { name: "expenses", table: "expenses", perm: "accounting", cols: &["category", "description", "payee", "amount", "tax_amount", "expense_date"], required: &["category", "description", "amount"], search: &["description", "payee", "category"], filters: &["category"], sorts: &["expense_date", "amount", "created_at"], no_delete: true, ..BASE },
    Res { name: "receivables", table: "receivables", perm: "accounting", cols: &["customer_id", "order_id", "description", "amount", "due_date"], required: &["customer_id", "amount"], search: &["description"], filters: &["status", "customer_id"], sorts: &["due_date", "amount", "created_at"], mutable_where: Some("amount_paid = 0"), no_delete: true, ..BASE },
    Res { name: "income", table: "income_entries", perm: "accounting", cols: &["description", "amount", "tax_amount", "entry_date"], required: &["description", "amount"], search: &["description"], filters: &["source"], sorts: &["entry_date", "amount", "created_at"], fixed: &[("source", "manual")], mutable_where: Some("source = 'manual'"), no_delete: true, ..BASE },
    Res { name: "bank-lines", table: "bank_statement_lines", perm: "accounting", cols: &["bank_account", "txn_date", "description", "amount", "reference"], required: &["txn_date", "description", "amount"], search: &["description", "reference"], filters: &["status", "bank_account"], sorts: &["txn_date", "amount", "created_at"], mutable_where: Some("status = 'unmatched'"), ..BASE },
    Res { name: "products", table: "supplier_products", perm: "", scope: Scope::Supplier, cols: &["sku", "name", "description", "unit_cost", "stock_qty", "min_order_qty", "image_url", "attributes", "active"], required: &["sku", "name", "unit_cost"], search: &["sku", "name"], filters: &["active"], sorts: &["name", "sku", "created_at"], inject_supplier: true, ..BASE },
    Res { name: "addresses", table: "user_addresses", perm: "", scope: Scope::Customer, cols: &["label", "recipient", "phone", "line1", "line2", "city", "province", "postal_code", "is_default"], required: &["recipient", "phone", "line1", "city", "province"], search: &["label", "line1"], filters: &[], sorts: &["created_at"], inject_user: true, ..BASE },
    Res { name: "plans", table: "subscription_plans", perm: "", scope: Scope::Admin, cols: &["name", "description", "price", "billing_interval", "max_products", "max_staff", "active"], required: &["name", "price"], search: &["name"], filters: &["active", "billing_interval"], sorts: &["price", "name", "created_at"], no_delete: true, ..BASE },
];

fn find(scope: Scope, name: &str) -> AppResult<&'static Res> {
    RESOURCES.iter().find(|r| r.scope == scope && r.name == name).ok_or(AppError::NotFound)
}

fn ctx_for(a: &Auth, res: &Res, action: &str) -> AppResult<db::DbCtx> {
    match res.scope {
        Scope::Merchant => {
            a.require_role(&["merchant_owner", "staff"])?;
            a.require(&format!("{}.{}", res.perm, action))?;
        }
        Scope::Supplier => {
            a.supplier_id()?;
        }
        Scope::Admin => a.require_role(&["platform_admin"])?,
        Scope::Customer => a.require_role(&["customer"])?,
    }
    Ok(a.db_ctx())
}

pub async fn list_rows(st: &AppState, ctx: &db::DbCtx, res: &Res, q: &Query) -> AppResult<Value> {
    let (page, per) = page_params(q);
    let mut conds: Vec<String> = vec![];
    let mut binds: Vec<String> = vec![];
    if let Some(term) = q.get("q").filter(|v| !v.is_empty() && !res.search.is_empty()) {
        binds.push(format!("%{}%", esc_like(term)));
        let n = binds.len();
        conds.push(format!("({})", res.search.iter().map(|c| format!("t.{c}::text ILIKE ${n}")).collect::<Vec<_>>().join(" OR ")));
    }
    for f in res.filters {
        if let Some(v) = q.get(*f).filter(|v| !v.is_empty()) {
            binds.push(v.clone());
            conds.push(format!("t.{f}::text = ${}", binds.len()));
        }
    }
    let where_sql = if conds.is_empty() { String::new() } else { format!("WHERE {}", conds.join(" AND ")) };
    let sort = q.get("sort").map(|s| s.as_str()).filter(|s| res.sorts.contains(s)).unwrap_or(res.sorts[0]);
    let dir = if q.get("dir").map(|d| d == "asc").unwrap_or(false) { "ASC" } else if q.get("dir").is_some() { "DESC" } else if sort == "created_at" || sort.ends_with("_date") { "DESC" } else { "ASC" };
    let mut tx = db::begin(&st.pool, ctx).await?;
    let count_sql = format!("SELECT count(*) FROM {} t {}", res.table, where_sql);
    let mut cq = sqlx::query_scalar::<_, i64>(&count_sql);
    for b in &binds { cq = cq.bind(b); }
    let total = cq.fetch_one(&mut *tx).await?;
    let sql = format!("SELECT to_jsonb(t) FROM {} t {} ORDER BY t.{} {}, t.id LIMIT {} OFFSET {}", res.table, where_sql, sort, dir, per, (page - 1) * per);
    let mut rq = sqlx::query_scalar::<_, Value>(&sql);
    for b in &binds { rq = rq.bind(b); }
    let rows = rq.fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(json!({ "data": rows, "page": page, "per_page": per, "total": total }))
}

fn clean_body(res: &Res, body: Value, creating: bool) -> AppResult<Map<String, Value>> {
    let Value::Object(obj) = body else { return Err(bad("Request body must be a JSON object")) };
    let unknown: Vec<&String> = obj.keys().filter(|k| !res.cols.contains(&k.as_str())).collect();
    if !unknown.is_empty() {
        return Err(invalid(format!("Unknown or read-only fields: {}", unknown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))));
    }
    for (k, v) in &obj {
        if let Value::String(s) = v {
            if s.len() > 10_000 { return Err(invalid(format!("{k} is too long"))); }
        }
    }
    if creating {
        for r in res.required {
            match obj.get(*r) {
                None | Some(Value::Null) => return Err(invalid(format!("{r} is required"))),
                Some(Value::String(s)) if s.trim().is_empty() => return Err(invalid(format!("{r} is required"))),
                _ => {}
            }
        }
    } else if obj.is_empty() {
        return Err(invalid("Nothing to update"));
    }
    let mut out = Map::new();
    for (k, v) in obj {
        let v = match v { Value::String(s) => { let t = s.trim().to_string(); if t.is_empty() && !res.required.contains(&k.as_str()) { Value::Null } else { Value::String(t) } } other => other };
        out.insert(k, v);
    }
    Ok(out)
}

pub async fn create_row(st: &AppState, a: &Auth, res: &Res, body: Value) -> AppResult<Value> {
    let ctx = ctx_for(a, res, "create")?;
    let mut obj = clean_body(res, body, true)?;
    let mut cols: Vec<String> = obj.keys().cloned().collect();
    for (k, v) in res.fixed {
        obj.insert(k.to_string(), Value::String(v.to_string()));
        cols.push(k.to_string());
    }
    if res.inject_user {
        obj.insert("user_id".into(), json!(a.user.id));
        cols.push("user_id".into());
    }
    if res.inject_supplier {
        obj.insert("supplier_id".into(), json!(a.supplier_id()?));
        cols.push("supplier_id".into());
    }
    let sql = format!("INSERT INTO {t} AS x ({c}) SELECT {c} FROM jsonb_populate_record(NULL::{t}, $1::jsonb) RETURNING to_jsonb(x)", t = res.table, c = cols.join(", "));
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let row: Value = sqlx::query_scalar(&sql).bind(Value::Object(obj.clone())).fetch_one(&mut *tx).await?;
    let id = row.get("id").and_then(|v| v.as_str()).map(|s| s.to_string());
    audit::log(&mut tx, a, &format!("{}.create", res.name), res.table, id.as_deref(), Value::Object(obj)).await?;
    tx.commit().await?;
    Ok(row)
}

pub async fn update_row(st: &AppState, a: &Auth, res: &Res, id: Uuid, body: Value) -> AppResult<Value> {
    let ctx = ctx_for(a, res, "edit")?;
    let obj = clean_body(res, body, false)?;
    let sets: Vec<String> = obj.keys().map(|c| format!("{c} = r.{c}")).collect();
    let extra = res.mutable_where.map(|w| format!(" AND x.{w}")).unwrap_or_default();
    let sql = format!("UPDATE {t} AS x SET {s} FROM jsonb_populate_record(NULL::{t}, $1::jsonb) AS r WHERE x.id = $2{extra} RETURNING to_jsonb(x)", t = res.table, s = sets.join(", "));
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let row: Value = sqlx::query_scalar(&sql).bind(Value::Object(obj.clone())).bind(id).fetch_optional(&mut *tx).await?.ok_or_else(|| if res.mutable_where.is_some() { conflict("This record can no longer be edited") } else { AppError::NotFound })?;
    audit::log(&mut tx, a, &format!("{}.update", res.name), res.table, Some(&id.to_string()), Value::Object(obj)).await?;
    tx.commit().await?;
    Ok(row)
}

pub async fn delete_row(st: &AppState, a: &Auth, res: &Res, id: Uuid) -> AppResult<()> {
    if res.no_delete { return Err(conflict("This record type cannot be deleted")); }
    let ctx = ctx_for(a, res, "delete")?;
    let extra = res.mutable_where.map(|w| format!(" AND {w}")).unwrap_or_default();
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let n = sqlx::query(&format!("DELETE FROM {} WHERE id = $1{extra}", res.table)).bind(id).execute(&mut *tx).await?.rows_affected();
    if n == 0 { return Err(AppError::NotFound); }
    audit::log(&mut tx, a, &format!("{}.delete", res.name), res.table, Some(&id.to_string()), json!({})).await?;
    tx.commit().await?;
    Ok(())
}

fn sc<const M: u8>() -> Scope { match M { 0 => Scope::Merchant, 1 => Scope::Supplier, 2 => Scope::Admin, _ => Scope::Customer } }

async fn h_list<const M: u8>(State(st): State<AppState>, a: Auth, Path(name): Path<String>, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    let res = find(sc::<M>(), &name)?;
    let ctx = ctx_for(&a, res, "view")?;
    Ok(Json(list_rows(&st, &ctx, res, &q).await?))
}

async fn h_get<const M: u8>(State(st): State<AppState>, a: Auth, Path((name, id)): Path<(String, Uuid)>) -> AppResult<Json<Value>> {
    let res = find(sc::<M>(), &name)?;
    let ctx = ctx_for(&a, res, "view")?;
    let mut tx = db::begin(&st.pool, &ctx).await?;
    let row: Value = sqlx::query_scalar(&format!("SELECT to_jsonb(t) FROM {} t WHERE t.id = $1", res.table)).bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    tx.commit().await?;
    Ok(Json(row))
}

async fn h_create<const M: u8>(State(st): State<AppState>, a: Auth, Path(name): Path<String>, Json(body): Json<Value>) -> AppResult<(StatusCode, Json<Value>)> {
    let res = find(sc::<M>(), &name)?;
    Ok((StatusCode::CREATED, Json(create_row(&st, &a, res, body).await?)))
}

async fn h_update<const M: u8>(State(st): State<AppState>, a: Auth, Path((name, id)): Path<(String, Uuid)>, Json(body): Json<Value>) -> AppResult<Json<Value>> {
    let res = find(sc::<M>(), &name)?;
    Ok(Json(update_row(&st, &a, res, id, body).await?))
}

async fn h_delete<const M: u8>(State(st): State<AppState>, a: Auth, Path((name, id)): Path<(String, Uuid)>) -> AppResult<StatusCode> {
    let res = find(sc::<M>(), &name)?;
    delete_row(&st, &a, res, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/m/r/{name}", get(h_list::<0>).post(h_create::<0>))
        .route("/m/r/{name}/{id}", get(h_get::<0>).patch(h_update::<0>).delete(h_delete::<0>))
        .route("/s/r/{name}", get(h_list::<1>).post(h_create::<1>))
        .route("/s/r/{name}/{id}", get(h_get::<1>).patch(h_update::<1>).delete(h_delete::<1>))
        .route("/c/r/{name}", get(h_list::<3>).post(h_create::<3>))
        .route("/c/r/{name}/{id}", get(h_get::<3>).patch(h_update::<3>).delete(h_delete::<3>))
        .route("/a/r/{name}", get(h_list::<2>).post(h_create::<2>))
        .route("/a/r/{name}/{id}", get(h_get::<2>).patch(h_update::<2>).delete(h_delete::<2>))
}
