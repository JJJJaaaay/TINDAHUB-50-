use super::{common::*, orders::*};
use crate::{audit, auth::Auth, db::{self, DbCtx, Tx}, error::*, state::AppState, util::*};
use axum::{extract::{Path, Query as AxQuery, State}, http::StatusCode, routing::{delete, get, post}, Json, Router};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

async fn resolve(st: &AppState, slug: &str) -> AppResult<Uuid> {
    sqlx::query_scalar::<_, Option<Uuid>>("SELECT resolve_store($1)").bind(slug).fetch_one(&st.pool).await?.ok_or(AppError::NotFound)
}

fn svc(tenant: Uuid, user: Option<Uuid>) -> DbCtx {
    DbCtx { user_id: user, role: "service".into(), tenant_id: Some(tenant), supplier_id: None }
}

fn customer(a: &Auth) -> AppResult<Uuid> {
    a.require_role(&["customer"])?;
    Ok(a.user.id)
}

async fn store_info(State(st): State<AppState>, Path(slug): Path<String>) -> AppResult<Json<Value>> {
    let tenant = resolve(&st, &slug).await?;
    let mut tx = db::begin(&st.pool, &svc(tenant, None)).await?;
    let v: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object('name', s.name, 'tagline', s.tagline, 'logo_url', s.logo_url, 'banner_url', s.banner_url, 'description', s.description, 'contact_email', s.contact_email, 'phone', s.phone, 'address', s.address, 'policies', s.policies, 'theme_color', s.theme_color, \
          'currency', ts.currency, 'tax_name', ts.tax_name, 'tax_rate', ts.tax_rate, 'tax_inclusive', ts.tax_inclusive, 'bank_transfer_instructions', ts.bank_transfer_instructions, \
          'payment_methods', (SELECT coalesce(jsonb_agg(m), '[]') FROM unnest(ts.enabled_payment_methods) m WHERE m IN (SELECT jsonb_array_elements_text(value) FROM platform_settings WHERE key = 'payment_methods')), \
          'shipping_options', (SELECT coalesce(jsonb_agg(jsonb_build_object('id', o.id, 'name', o.name, 'kind', o.kind, 'fee', o.fee, 'free_over', o.free_over, 'est_days', o.est_days, 'provinces', o.provinces) ORDER BY o.name), '[]') FROM shipping_options o WHERE o.active), \
          'categories', (SELECT coalesce(jsonb_agg(jsonb_build_object('id', c.id, 'name', c.name, 'slug', c.slug, 'parent_id', c.parent_id) ORDER BY c.sort_order, c.name), '[]') FROM categories c WHERE c.active)) \
         FROM stores s JOIN tenant_settings ts ON ts.tenant_id = s.tenant_id").fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn products(State(st): State<AppState>, Path(slug): Path<String>, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    let tenant = resolve(&st, &slug).await?;
    let page = q.get("page").and_then(|v| v.parse::<i64>().ok()).unwrap_or(1).clamp(1, 10_000);
    let per = q.get("per_page").and_then(|v| v.parse::<i64>().ok()).unwrap_or(12).clamp(1, 48);
    let term = q.get("q").filter(|s| !s.is_empty()).map(|s| format!("%{}%", esc_like(s)));
    let featured = q.get("featured").map(|v| v == "true");
    let min: Option<Decimal> = q.get("min_price").and_then(|v| v.parse().ok());
    let max: Option<Decimal> = q.get("max_price").and_then(|v| v.parse().ok());
    let order = match q.get("sort").map(|s| s.as_str()) { Some("price_asc") => "b.min_price ASC", Some("price_desc") => "b.min_price DESC", Some("name") => "b.name ASC", _ => "b.created_at DESC" };
    let mut tx = db::begin(&st.pool, &svc(tenant, None)).await?;
    let category: Option<Uuid> = match q.get("category").filter(|c| !c.is_empty()) {
        Some(c) => Some(sqlx::query_scalar::<_, Uuid>("SELECT id FROM categories WHERE slug = $1 AND active").bind(c).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?),
        None => None,
    };
    let oos: String = sqlx::query_scalar("SELECT out_of_stock_behavior FROM tenant_settings").fetch_one(&mut *tx).await?;
    let base = "WITH base AS (SELECT p.id, p.name, p.slug, p.image_urls[1] AS image, p.category_id, p.is_featured, p.created_at, min(v.selling_price) AS min_price, max(v.selling_price) AS max_price, bool_or(coalesce(variant_available(v.id) > 0, true)) AS in_stock \
        FROM products p JOIN product_variants v ON v.product_id = p.id AND v.tenant_id = p.tenant_id AND v.active \
        WHERE p.status = 'active' AND ($1::text IS NULL OR p.name ILIKE $1 OR p.description ILIKE $1) AND ($2::uuid IS NULL OR p.category_id = $2) AND ($3::boolean IS NOT TRUE OR p.is_featured) GROUP BY p.id)";
    let filt = "($4::numeric IS NULL OR b.max_price >= $4) AND ($5::numeric IS NULL OR b.min_price <= $5) AND (b.in_stock OR $6 <> 'hide')";
    let total: i64 = sqlx::query_scalar(&format!("{base} SELECT count(*) FROM base b WHERE {filt}")).bind(&term).bind(category).bind(featured).bind(min).bind(max).bind(&oos).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(&format!("{base} SELECT to_jsonb(b) - 'created_at' || jsonb_build_object('in_stock', b.in_stock OR $6 = 'backorder') FROM base b WHERE {filt} ORDER BY {order}, b.id LIMIT $7 OFFSET $8"))
        .bind(&term).bind(category).bind(featured).bind(min).bind(max).bind(&oos).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

async fn product_detail(State(st): State<AppState>, Path((slug, pslug)): Path<(String, String)>) -> AppResult<Json<Value>> {
    let tenant = resolve(&st, &slug).await?;
    let mut tx = db::begin(&st.pool, &svc(tenant, None)).await?;
    let oos: String = sqlx::query_scalar("SELECT out_of_stock_behavior FROM tenant_settings").fetch_one(&mut *tx).await?;
    let v: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', p.id, 'name', p.name, 'slug', p.slug, 'description', p.description, 'images', p.image_urls, 'attributes', p.attributes, 'category', (SELECT jsonb_build_object('name', c.name, 'slug', c.slug) FROM categories c WHERE c.id = p.category_id), \
          'variants', (SELECT coalesce(jsonb_agg(jsonb_build_object('id', v.id, 'sku', v.sku, 'name', v.name, 'options', v.options, 'price', v.selling_price, 'image_url', v.image_url, 'in_stock', coalesce(variant_available(v.id) > 0, true) OR $2 = 'backorder', 'low_stock', coalesce(variant_available(v.id) BETWEEN 1 AND 5, false)) ORDER BY v.selling_price, v.name), '[]') FROM product_variants v WHERE v.product_id = p.id AND v.active)) \
         FROM products p WHERE p.slug = $1 AND p.status = 'active'").bind(&pslug).bind(&oos).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn cart_get(State(st): State<AppState>, a: Auth, Path(slug): Path<String>) -> AppResult<Json<Value>> {
    let uid = customer(&a)?;
    let tenant = resolve(&st, &slug).await?;
    let mut tx = db::begin(&st.pool, &svc(tenant, Some(uid))).await?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('variant_id', v.id, 'qty', ci.qty, 'sku', v.sku, 'name', p.name, 'variant', v.name, 'price', v.selling_price, 'image', coalesce(v.image_url, p.image_urls[1]), 'product_slug', p.slug, 'available', variant_available(v.id), 'sellable', v.active AND p.status = 'active') \
         FROM carts c JOIN cart_items ci ON ci.cart_id = c.id JOIN product_variants v ON v.id = ci.variant_id JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE c.user_id = $1 ORDER BY p.name").bind(uid).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let subtotal: Decimal = rows.iter().map(|r| crate::util::dec(&r["price"]) * Decimal::from(r["qty"].as_i64().unwrap_or(0))).sum();
    Ok(Json(json!({ "items": rows, "subtotal": subtotal })))
}

#[derive(Deserialize)]
struct CartItemReq { variant_id: Uuid, qty: i32 }

async fn cart_set(State(st): State<AppState>, a: Auth, Path(slug): Path<String>, Json(b): Json<CartItemReq>) -> AppResult<Json<Value>> {
    let uid = customer(&a)?;
    let tenant = resolve(&st, &slug).await?;
    if b.qty < 0 || b.qty > 999 { return Err(invalid("Quantity must be between 0 and 999")); }
    let mut tx = db::begin(&st.pool, &svc(tenant, Some(uid))).await?;
    if b.qty == 0 {
        sqlx::query("DELETE FROM cart_items WHERE variant_id = $1 AND cart_id IN (SELECT id FROM carts WHERE user_id = $2)").bind(b.variant_id).bind(uid).execute(&mut *tx).await?;
    } else {
        let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM product_variants v JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE v.id = $1 AND v.active AND p.status = 'active')").bind(b.variant_id).fetch_one(&mut *tx).await?;
        if !ok { return Err(conflict("That product is not available")); }
        let cart: Uuid = sqlx::query_scalar("INSERT INTO carts (user_id) VALUES ($1) ON CONFLICT (tenant_id, user_id) DO UPDATE SET updated_at = now() RETURNING id").bind(uid).fetch_one(&mut *tx).await?;
        sqlx::query("INSERT INTO cart_items (cart_id, variant_id, qty) VALUES ($1,$2,$3) ON CONFLICT (cart_id, variant_id) DO UPDATE SET qty = EXCLUDED.qty").bind(cart).bind(b.variant_id).bind(b.qty).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

async fn cart_remove(State(st): State<AppState>, a: Auth, Path((slug, variant)): Path<(String, Uuid)>) -> AppResult<StatusCode> {
    let uid = customer(&a)?;
    let tenant = resolve(&st, &slug).await?;
    let mut tx = db::begin(&st.pool, &svc(tenant, Some(uid))).await?;
    sqlx::query("DELETE FROM cart_items WHERE variant_id = $1 AND cart_id IN (SELECT id FROM carts WHERE user_id = $2)").bind(variant).bind(uid).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct QuoteReq { shipping_option_id: Uuid, coupon_code: Option<String>, province: Option<String> }

async fn cart_items(tx: &mut Tx, uid: Uuid) -> AppResult<Vec<(Uuid, i32)>> {
    Ok(sqlx::query_as("SELECT ci.variant_id, ci.qty FROM cart_items ci JOIN carts c ON c.id = ci.cart_id WHERE c.user_id = $1 ORDER BY ci.id").bind(uid).fetch_all(&mut **tx).await?)
}

async fn quote(State(st): State<AppState>, a: Auth, Path(slug): Path<String>, Json(b): Json<QuoteReq>) -> AppResult<Json<Value>> {
    let uid = customer(&a)?;
    let tenant = resolve(&st, &slug).await?;
    let mut tx = db::begin(&st.pool, &svc(tenant, Some(uid))).await?;
    let items = cart_items(&mut tx, uid).await?;
    let p = price_cart(&mut tx, &items, b.shipping_option_id, b.coupon_code.as_deref(), b.province.as_deref(), true).await?;
    tx.commit().await?;
    Ok(Json(json!({ "subtotal": p.subtotal, "discount": p.discount, "shipping": p.shipping, "tax": p.tax, "total": p.total, "coupon": p.discount_code, "shipping_name": p.shipping_name })))
}

#[derive(Deserialize)]
struct Addr { recipient: String, phone: String, line1: String, line2: Option<String>, city: String, province: String, postal_code: Option<String> }
#[derive(Deserialize)]
struct CheckoutReq { shipping_option_id: Uuid, payment_method: String, coupon_code: Option<String>, address_id: Option<Uuid>, address: Option<Addr>, notes: Option<String> }

async fn checkout(State(st): State<AppState>, a: Auth, Path(slug): Path<String>, Json(b): Json<CheckoutReq>) -> AppResult<(StatusCode, Json<Value>)> {
    let uid = customer(&a)?;
    let tenant = resolve(&st, &slug).await?;
    let (name, email, phone): (String, String, Option<String>) = sqlx::query_as("SELECT full_name, email, phone FROM users WHERE id = $1").bind(uid).fetch_one(&st.pool).await?;
    let mut tx = db::begin(&st.pool, &svc(tenant, Some(uid))).await?;
    let addr: Addr = match (b.address_id, b.address) {
        (Some(id), _) => {
            let r: Option<(String, String, String, Option<String>, String, String, Option<String>)> = sqlx::query_as("SELECT recipient, phone, line1, line2, city, province, postal_code FROM user_addresses WHERE id = $1 AND user_id = $2").bind(id).bind(uid).fetch_optional(&mut *tx).await?;
            let r = r.ok_or_else(|| invalid("Choose a valid delivery address"))?;
            Addr { recipient: r.0, phone: r.1, line1: r.2, line2: r.3, city: r.4, province: r.5, postal_code: r.6 }
        }
        (None, Some(x)) => x,
        _ => return Err(invalid("A delivery address is required")),
    };
    sqlx::query("SELECT id FROM carts WHERE user_id = $1 FOR UPDATE").bind(uid).fetch_optional(&mut *tx).await?;
    let items = cart_items(&mut tx, uid).await?;
    let cust = ensure_customer(&mut tx, uid, &name, &email, phone.as_deref()).await?;
    let address = json!({ "line1": addr.line1, "line2": addr.line2, "city": addr.city, "province": addr.province, "postal_code": addr.postal_code });
    let (id, no, total) = create_order(&mut tx, tenant, NewOrder { customer_id: cust, user_id: Some(uid), items, shipping_id: b.shipping_option_id, payment_method: &b.payment_method, discount_code: b.coupon_code.as_deref(), ship_name: &addr.recipient, ship_phone: &addr.phone, ship_address: address, notes: b.notes.as_deref(), storefront: true, by: Some(uid) }).await?;
    sqlx::query("DELETE FROM cart_items WHERE cart_id IN (SELECT id FROM carts WHERE user_id = $1)").bind(uid).execute(&mut *tx).await?;
    audit::log_raw(&mut tx, Some(uid), Some("customer"), Some(tenant), "order.placed", "order", Some(&id.to_string()), json!({ "order_no": no, "total": total, "method": b.payment_method }), a.ip.as_deref()).await?;
    tx.commit().await?;
    let sandbox = matches!(b.payment_method.as_str(), "gcash" | "maya" | "card");
    Ok((StatusCode::CREATED, Json(json!({ "order_id": id, "order_no": no, "total": total, "payment_method": b.payment_method, "requires_payment": sandbox, "test_mode": sandbox }))))
}

async fn my_orders(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    let uid = customer(&a)?;
    let (page, per) = page_params(&q);
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM customer_orders").fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('id', o.id, 'order_no', o.order_no, 'status', o.status, 'payment_status', o.payment_status, 'grand_total', o.grand_total, 'payment_method', o.payment_method, 'placed_at', o.placed_at, 'store', (SELECT name FROM store_public_info(o.tenant_id)), 'store_slug', (SELECT slug FROM store_public_info(o.tenant_id)), 'items', (SELECT coalesce(sum(qty),0) FROM customer_order_items i WHERE i.order_id = o.id)) FROM customer_orders o WHERE o.user_id = $1 ORDER BY o.placed_at DESC LIMIT $2 OFFSET $3")
        .bind(uid).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

async fn my_order(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    let uid = customer(&a)?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', o.id, 'order_no', o.order_no, 'status', o.status, 'payment_status', o.payment_status, 'payment_method', o.payment_method, 'subtotal', o.subtotal, 'discount_total', o.discount_total, 'shipping_fee', o.shipping_fee, 'tax_total', o.tax_total, 'grand_total', o.grand_total, 'shipping_option', o.shipping_option_name, 'ship_name', o.ship_name, 'ship_phone', o.ship_phone, 'ship_address', o.ship_address, 'placed_at', o.placed_at, 'store', (SELECT name FROM store_public_info(o.tenant_id)), 'store_slug', (SELECT slug FROM store_public_info(o.tenant_id)), \
          'items', (SELECT coalesce(jsonb_agg(jsonb_build_object('id', i.id, 'name', i.product_name, 'variant', i.variant_name, 'sku', i.sku, 'qty', i.qty, 'unit_price', i.unit_price, 'line_total', i.line_total, 'shipped_qty', i.shipped_qty) ORDER BY i.id), '[]') FROM customer_order_items i WHERE i.order_id = o.id), \
          'payments', (SELECT coalesce(jsonb_agg(jsonb_build_object('id', p.id, 'method', p.method, 'status', p.status, 'amount', p.amount, 'test_mode', p.test_mode, 'paid_at', p.paid_at, 'reference', p.provider_ref) ORDER BY p.created_at), '[]') FROM payments p WHERE p.order_id = o.id), \
          'shipments', (SELECT coalesce(jsonb_agg(jsonb_build_object('shipment_no', s.shipment_no, 'carrier', s.carrier, 'tracking_no', s.tracking_no, 'status', s.status, 'shipped_at', s.shipped_at, 'delivered_at', s.delivered_at, 'events', (SELECT coalesce(jsonb_agg(jsonb_build_object('status', e.status, 'note', e.note, 'at', e.at) ORDER BY e.at), '[]') FROM shipment_events e WHERE e.shipment_id = s.id)) ORDER BY s.created_at), '[]') FROM shipments s WHERE s.order_id = o.id)) \
         FROM customer_orders o WHERE o.id = $1 AND o.user_id = $2").bind(id).bind(uid).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn owned_order(st: &AppState, a: &Auth, id: Uuid) -> AppResult<(Uuid, String, String, String, String)> {
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let r = sqlx::query_as("SELECT tenant_id, status, payment_status, payment_method, order_no FROM customer_orders WHERE id = $1 AND user_id = $2").bind(id).bind(a.user.id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    tx.commit().await?;
    Ok(r)
}

async fn my_cancel(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    let uid = customer(&a)?;
    let (tenant, status, _, _, no) = owned_order(&st, &a, id).await?;
    if status != "pending" { return Err(conflict("This order can no longer be cancelled by you. Please contact the store")); }
    let mut tx = db::begin(&st.pool, &svc(tenant, Some(uid))).await?;
    apply_transition(&mut tx, id, "cancelled", Some("Cancelled by customer"), None, None, Some(uid)).await?;
    notify_owner(&mut tx, tenant, "new_order", "Order cancelled by customer", &no, "/app/orders").await?;
    audit::log_raw(&mut tx, Some(uid), Some("customer"), Some(tenant), "order.cancelled_by_customer", "order", Some(&id.to_string()), json!({ "order_no": no }), a.ip.as_deref()).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct PayReq { outcome: String }

async fn my_pay(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<PayReq>) -> AppResult<Json<Value>> {
    let uid = customer(&a)?;
    let (tenant, status, pay_status, method, no) = owned_order(&st, &a, id).await?;
    if !matches!(method.as_str(), "gcash" | "maya" | "card") { return Err(conflict("This order is not paid through the test payment gateway")); }
    if status != "pending" || !matches!(pay_status.as_str(), "pending" | "failed") { return Err(conflict("This order is not waiting for payment")); }
    let mut tx = db::begin(&st.pool, &svc(tenant, Some(uid))).await?;
    let existing: Option<Uuid> = sqlx::query_scalar("SELECT id FROM payments WHERE order_id = $1 AND status = 'pending' ORDER BY created_at DESC LIMIT 1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?;
    let pid = match existing {
        Some(p) => p,
        None => sqlx::query_scalar("INSERT INTO payments (order_id, method, status, amount, provider, recorded_by) SELECT id, payment_method, 'pending', grand_total, 'sandbox', $2 FROM customer_orders WHERE id = $1 RETURNING id").bind(id).bind(uid).fetch_one(&mut *tx).await?,
    };
    let reference = format!("SBX-{}", &crate::security::random_token()[..10].to_uppercase());
    match b.outcome.as_str() {
        "success" => mark_paid(&mut tx, pid, Some(&reference), Some(uid), tenant).await?,
        "fail" => {
            sqlx::query("UPDATE payments SET status = 'failed', provider_ref = $2 WHERE id = $1").bind(pid).bind(&reference).execute(&mut *tx).await?;
            sqlx::query("UPDATE customer_orders SET payment_status = 'failed' WHERE id = $1").bind(id).execute(&mut *tx).await?;
            notify_owner(&mut tx, tenant, "payment", "Payment failed", &no, "/app/payments").await?;
        }
        _ => return Err(invalid("outcome must be success or fail")),
    }
    audit::log_raw(&mut tx, Some(uid), Some("customer"), Some(tenant), &format!("payment.sandbox_{}", b.outcome), "payment", Some(&pid.to_string()), json!({ "order_no": no, "method": method, "test_mode": true }), a.ip.as_deref()).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true, "outcome": b.outcome, "reference": reference, "test_mode": true })))
}

#[derive(Deserialize)]
struct RefReq { reference: String }

async fn my_transfer_ref(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<RefReq>) -> AppResult<Json<Value>> {
    let uid = customer(&a)?;
    let (tenant, status, pay_status, method, no) = owned_order(&st, &a, id).await?;
    if method != "bank_transfer" || status != "pending" || pay_status != "pending" { return Err(conflict("This order is not waiting for a bank transfer")); }
    if b.reference.trim().is_empty() || b.reference.len() > 100 { return Err(invalid("Enter your transfer reference")); }
    let mut tx = db::begin(&st.pool, &svc(tenant, Some(uid))).await?;
    sqlx::query("UPDATE payments SET provider_ref = $2 WHERE order_id = $1 AND status = 'pending'").bind(id).bind(b.reference.trim()).execute(&mut *tx).await?;
    notify_owner(&mut tx, tenant, "payment", "Bank transfer reference submitted", &no, "/app/payments").await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct RetReq { reason: String, items: Vec<super::returns::ReturnItem> }

async fn my_return(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<RetReq>) -> AppResult<(StatusCode, Json<Value>)> {
    let uid = customer(&a)?;
    let (tenant, _, _, _, no) = owned_order(&st, &a, id).await?;
    let mut tx = db::begin(&st.pool, &svc(tenant, Some(uid))).await?;
    let (rid, rno) = super::returns::create_return(&mut tx, id, &b.reason, &b.items, false, None, Some(uid)).await?;
    notify_owner(&mut tx, tenant, "refund", "Return requested", &format!("{rno} for {no}"), "/app/returns").await?;
    audit::log_raw(&mut tx, Some(uid), Some("customer"), Some(tenant), "return.requested", "return", Some(&rid.to_string()), json!({ "order_no": no }), a.ip.as_deref()).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": rid, "return_no": rno }))))
}

#[derive(Deserialize)]
struct SupportReq { subject: String, body: String, order_id: Option<Uuid> }

async fn support_create(State(st): State<AppState>, a: Auth, Path(slug): Path<String>, Json(b): Json<SupportReq>) -> AppResult<(StatusCode, Json<Value>)> {
    let uid = customer(&a)?;
    let tenant = resolve(&st, &slug).await?;
    if b.subject.trim().is_empty() || b.body.trim().is_empty() || b.subject.len() > 200 || b.body.len() > 4000 { return Err(invalid("Subject and message are required")); }
    let (name, email, phone): (String, String, Option<String>) = sqlx::query_as("SELECT full_name, email, phone FROM users WHERE id = $1").bind(uid).fetch_one(&st.pool).await?;
    let mut tx = db::begin(&st.pool, &svc(tenant, Some(uid))).await?;
    let cust = ensure_customer(&mut tx, uid, &name, &email, phone.as_deref()).await?;
    if let Some(o) = b.order_id {
        let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM customer_orders WHERE id = $1 AND user_id = $2)").bind(o).bind(uid).fetch_one(&mut *tx).await?;
        if !ok { return Err(invalid("Unknown order")); }
    }
    let thread: Uuid = sqlx::query_scalar("INSERT INTO support_threads (customer_id, user_id, order_id, subject) VALUES ($1,$2,$3,$4) RETURNING id").bind(cust).bind(uid).bind(b.order_id).bind(b.subject.trim()).fetch_one(&mut *tx).await?;
    sqlx::query("INSERT INTO support_messages (thread_id, sender_kind, sender_user_id, body) VALUES ($1,'customer',$2,$3)").bind(thread).bind(uid).bind(b.body.trim()).execute(&mut *tx).await?;
    notify_owner(&mut tx, tenant, "support", "New support message", b.subject.trim(), "/app/crm/inbox").await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": thread }))))
}

async fn my_threads(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    let uid = customer(&a)?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('id', t.id, 'subject', t.subject, 'status', t.status, 'store', (SELECT name FROM store_public_info(t.tenant_id)), 'updated_at', t.updated_at) FROM support_threads t WHERE t.user_id = $1 ORDER BY t.updated_at DESC").bind(uid).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows })))
}

async fn my_thread(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    let uid = customer(&a)?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar("SELECT jsonb_build_object('id', t.id, 'subject', t.subject, 'status', t.status, 'messages', (SELECT coalesce(jsonb_agg(jsonb_build_object('from', m.sender_kind, 'body', m.body, 'at', m.at) ORDER BY m.at), '[]') FROM support_messages m WHERE m.thread_id = t.id)) FROM support_threads t WHERE t.id = $1 AND t.user_id = $2").bind(id).bind(uid).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    tx.commit().await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct MsgReq { body: String }

async fn my_thread_reply(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<MsgReq>) -> AppResult<Json<Value>> {
    let uid = customer(&a)?;
    if b.body.trim().is_empty() || b.body.len() > 4000 { return Err(invalid("Message is required")); }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (tenant, subject): (Uuid, String) = sqlx::query_as("SELECT tenant_id, subject FROM support_threads WHERE id = $1 AND user_id = $2").bind(id).bind(uid).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    db::set_ctx(&mut tx, &svc(tenant, Some(uid))).await?;
    sqlx::query("INSERT INTO support_messages (thread_id, sender_kind, sender_user_id, body) VALUES ($1,'customer',$2,$3)").bind(id).bind(uid).bind(b.body.trim()).execute(&mut *tx).await?;
    sqlx::query("UPDATE support_threads SET status = 'open', updated_at = now() WHERE id = $1").bind(id).execute(&mut *tx).await?;
    notify_owner(&mut tx, tenant, "support", "Customer replied", &subject, "/app/crm/inbox").await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ProfileReq { full_name: Option<String>, phone: Option<String> }

async fn profile_get(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    let v: Value = sqlx::query_scalar("SELECT jsonb_build_object('id', id, 'email', email, 'full_name', full_name, 'phone', phone, 'role', role, 'mfa_enabled', mfa_enabled) FROM users WHERE id = $1").bind(a.user.id).fetch_one(&st.pool).await?;
    Ok(Json(v))
}

async fn profile_update(State(st): State<AppState>, a: Auth, Json(b): Json<ProfileReq>) -> AppResult<Json<Value>> {
    if b.full_name.as_deref().map(|n| n.trim().len() < 2 || n.len() > 120).unwrap_or(false) || b.phone.as_deref().map(|p| p.len() > 40).unwrap_or(false) { return Err(invalid("Invalid name or phone")); }
    sqlx::query("UPDATE users SET full_name = coalesce($2, full_name), phone = coalesce($3, phone) WHERE id = $1").bind(a.user.id).bind(b.full_name.map(|n| n.trim().to_string())).bind(b.phone).execute(&st.pool).await?;
    profile_get(State(st), a).await
}

async fn notifications(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(n) - 'user_id' FROM notifications n ORDER BY created_at DESC LIMIT 50").fetch_all(&mut *tx).await?;
    let unread: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications WHERE read_at IS NULL").fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "unread": unread })))
}

async fn notifications_read(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    sqlx::query("UPDATE notifications SET read_at = now() WHERE read_at IS NULL").execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/store/{slug}", get(store_info))
        .route("/store/{slug}/products", get(products))
        .route("/store/{slug}/products/{pslug}", get(product_detail))
        .route("/store/{slug}/cart", get(cart_get).put(cart_set))
        .route("/store/{slug}/cart/{variant}", delete(cart_remove))
        .route("/store/{slug}/quote", post(quote))
        .route("/store/{slug}/checkout", post(checkout))
        .route("/store/{slug}/support", post(support_create))
        .route("/me/orders", get(my_orders))
        .route("/me/orders/{id}", get(my_order))
        .route("/me/orders/{id}/cancel", post(my_cancel))
        .route("/me/orders/{id}/pay", post(my_pay))
        .route("/me/orders/{id}/transfer-reference", post(my_transfer_ref))
        .route("/me/orders/{id}/return-request", post(my_return))
        .route("/me/support", get(my_threads))
        .route("/me/support/{id}", get(my_thread))
        .route("/me/support/{id}/messages", post(my_thread_reply))
        .route("/me/profile", get(profile_get).put(profile_update))
        .route("/me/notifications", get(notifications))
        .route("/me/notifications/read", post(notifications_read))
}

