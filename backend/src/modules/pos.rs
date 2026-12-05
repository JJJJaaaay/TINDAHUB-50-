use super::{common::*, fulfillment::deduct_stock, orders::load_settings};
use crate::{audit, auth::Auth, db, error::*, state::AppState, util::*};
use axum::{extract::{Path, Query as AxQuery, State}, http::StatusCode, routing::{get, post}, Json, Router};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

async fn products(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("pos.view")?;
    let term = q.get("q").filter(|s| !s.is_empty()).map(|s| format!("%{}%", esc_like(s)));
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('variant_id', v.id, 'sku', v.sku, 'name', p.name, 'variant', v.name, 'price', v.selling_price, 'available', variant_available(v.id), 'method', p.inventory_method) FROM product_variants v JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE v.active AND p.status <> 'archived' AND p.inventory_method <> 'supplier' AND ($1::text IS NULL OR v.sku ILIKE $1 OR p.name ILIKE $1 OR v.name ILIKE $1) ORDER BY p.name, v.name LIMIT 40").bind(&term).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows })))
}

#[derive(Deserialize)]
struct SaleItem { variant_id: Uuid, qty: i32 }
#[derive(Deserialize)]
struct SaleReq { items: Vec<SaleItem>, payment_method: String, amount_tendered: Decimal, customer_id: Option<Uuid>, discount_amount: Option<Decimal> }

async fn sale_create(State(st): State<AppState>, a: Auth, Json(b): Json<SaleReq>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("pos.process")?;
    if b.items.is_empty() || b.items.len() > 100 { return Err(invalid("Add between 1 and 100 items")); }
    if !matches!(b.payment_method.as_str(), "cash" | "gcash" | "maya" | "card" | "bank_transfer") { return Err(invalid("Unsupported payment method")); }
    let discount = b.discount_amount.unwrap_or(Decimal::ZERO);
    if discount < Decimal::ZERO { return Err(invalid("Discount cannot be negative")); }
    let tenant = a.tenant_id()?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (rate, inclusive, ..) = load_settings(&mut tx).await?;
    let mut lines = vec![];
    for it in &b.items {
        if it.qty <= 0 || it.qty > 9999 { return Err(invalid("Invalid quantity")); }
        let (sku, pname, vname, price, cost, method, active): (String, String, String, Decimal, Decimal, String, bool) = sqlx::query_as("SELECT v.sku, p.name, v.name, v.selling_price, v.cost_price, p.inventory_method, v.active FROM product_variants v JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE v.id = $1").bind(it.variant_id).fetch_optional(&mut *tx).await?.ok_or_else(|| invalid("Unknown product"))?;
        if !active { return Err(conflict(format!("{pname} is not active"))); }
        if method == "supplier" { return Err(conflict(format!("{pname} is supplier-fulfilled. Create an online order instead"))); }
        if let Some(av) = availability(&mut tx, it.variant_id).await? { if av < it.qty as i64 { return Err(conflict(format!("Only {av} left of {pname}"))); } }
        lines.push((it.variant_id, it.qty, sku, format!("{pname} / {vname}"), price, cost, method));
    }
    let subtotal: Decimal = lines.iter().map(|l| l.4 * Decimal::from(l.1)).sum();
    if discount > subtotal { return Err(invalid("Discount is more than the subtotal")); }
    let base = subtotal - discount;
    let (tax, total) = if inclusive { (round2(base * rate / (Decimal::from(100) + rate)), base) } else { let t = round2(base * rate / Decimal::from(100)); (t, base + t) };
    if b.payment_method == "cash" { if b.amount_tendered < total { return Err(invalid("Amount tendered is less than the total")); } } else if b.amount_tendered != total { return Err(invalid("Non-cash payments must equal the total")); }
    let change = b.amount_tendered - total;
    let receipt = next_no(&mut tx, "pos", "POS").await?;
    let sale: Uuid = sqlx::query_scalar("INSERT INTO pos_sales (receipt_no, cashier_user_id, customer_id, subtotal, discount_total, tax_total, grand_total, payment_method, amount_tendered, change_due) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) RETURNING id")
        .bind(&receipt).bind(a.user.id).bind(b.customer_id).bind(subtotal).bind(discount).bind(tax).bind(total).bind(&b.payment_method).bind(b.amount_tendered).bind(change).fetch_one(&mut *tx).await?;
    for (vid, qty, sku, name, price, cost, method) in &lines {
        sqlx::query("INSERT INTO pos_sale_items (sale_id, variant_id, product_name, sku, qty, unit_price, unit_cost, line_total) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)").bind(sale).bind(vid).bind(name).bind(sku).bind(qty).bind(price).bind(cost).bind(*price * Decimal::from(*qty)).execute(&mut *tx).await?;
        if method == "merchant" { deduct_stock(&mut tx, *vid, *qty, 0, sale, Some(a.user.id), "pos_sale", "pos_sale").await?; low_stock_check(&mut tx, tenant, *vid).await?; }
    }
    sqlx::query("INSERT INTO payments (pos_sale_id, method, status, amount, provider, paid_at, recorded_by) VALUES ($1,$2,'paid',$3,'manual',now(),$4)").bind(sale).bind(&b.payment_method).bind(total).bind(a.user.id).execute(&mut *tx).await?;
    add_income(&mut tx, "pos", sale, &format!("POS sale {receipt}"), total, tax, Some(a.user.id)).await?;
    if let Some(c) = b.customer_id {
        let rate_pts: Decimal = sqlx::query_scalar("SELECT loyalty_points_per_peso FROM tenant_settings").fetch_one(&mut *tx).await?;
        let pts = (total * rate_pts).floor().to_string().parse::<i32>().unwrap_or(0);
        if pts > 0 { award_points(&mut tx, c, pts, "POS purchase reward", Some("pos_sale"), Some(sale), Some(a.user.id)).await?; }
    }
    audit::log(&mut tx, &a, "pos.sale", "pos_sale", Some(&sale.to_string()), json!({ "receipt_no": receipt, "total": total, "method": b.payment_method })).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": sale, "receipt_no": receipt, "subtotal": subtotal, "discount": discount, "tax": tax, "total": total, "tendered": b.amount_tendered, "change": change }))))
}

async fn sales_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("pos.view")?;
    let (page, per) = page_params(&q);
    let from = parse_date(&q, "from")?;
    let to = parse_date(&q, "to")?;
    let filt = "($1::date IS NULL OR s.created_at::date >= $1) AND ($2::date IS NULL OR s.created_at::date <= $2)";
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM pos_sales s WHERE {filt}")).bind(from).bind(to).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(&format!("SELECT to_jsonb(s) || jsonb_build_object('cashier', u.full_name, 'customer', c.name) FROM pos_sales s LEFT JOIN users u ON u.id = s.cashier_user_id LEFT JOIN customers c ON c.id = s.customer_id WHERE {filt} ORDER BY s.created_at DESC LIMIT $3 OFFSET $4")).bind(from).bind(to).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

async fn sale_get(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    a.require("pos.view")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar("SELECT to_jsonb(s) || jsonb_build_object('items', (SELECT coalesce(jsonb_agg(to_jsonb(i) ORDER BY i.id), '[]') FROM pos_sale_items i WHERE i.sale_id = s.id), 'cashier', (SELECT full_name FROM users WHERE id = s.cashier_user_id)) FROM pos_sales s WHERE s.id = $1").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn sale_void(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    a.require("pos.approve")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (status, receipt, total, tax, customer): (String, String, Decimal, Decimal, Option<Uuid>) = sqlx::query_as("SELECT status, receipt_no, grand_total, tax_total, customer_id FROM pos_sales WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if status != "completed" { return Err(conflict("This sale is already voided")); }
    let items: Vec<(Uuid, i32)> = sqlx::query_as("SELECT variant_id, qty FROM pos_sale_items WHERE sale_id = $1").bind(id).fetch_all(&mut *tx).await?;
    let loc = default_location(&mut tx, "storage").await?;
    for (v, qty) in items { if inventory_method(&mut tx, v).await? == "merchant" { adjust_stock(&mut tx, v, loc, qty, "pos_void", Some("pos_sale"), Some(id), None, Some(a.user.id)).await?; } }
    sqlx::query("UPDATE pos_sales SET status = 'voided', voided_at = now() WHERE id = $1").bind(id).execute(&mut *tx).await?;
    sqlx::query("UPDATE payments SET status = 'refunded', refunded_amount = amount WHERE pos_sale_id = $1").bind(id).execute(&mut *tx).await?;
    add_income(&mut tx, "pos", id, &format!("Void of POS sale {receipt}"), -total, -tax, Some(a.user.id)).await?;
    if let Some(c) = customer {
        let pts: Option<i64> = sqlx::query_scalar("SELECT sum(points) FROM loyalty_ledger WHERE ref_type = 'pos_sale' AND ref_id = $1").bind(id).fetch_one(&mut *tx).await?;
        if let Some(p) = pts.filter(|p| *p > 0) { let have: i32 = sqlx::query_scalar("SELECT loyalty_points FROM customers WHERE id = $1").bind(c).fetch_one(&mut *tx).await?; award_points(&mut tx, c, -(p as i32).min(have), "POS sale voided", Some("pos_sale"), Some(id), Some(a.user.id)).await.ok(); }
    }
    audit::log(&mut tx, &a, "pos.void", "pos_sale", Some(&id.to_string()), json!({ "receipt_no": receipt, "total": total })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/m/pos/products", get(products))
        .route("/m/pos/sales", get(sales_list).post(sale_create))
        .route("/m/pos/sales/{id}", get(sale_get))
        .route("/m/pos/sales/{id}/void", post(sale_void))
}
