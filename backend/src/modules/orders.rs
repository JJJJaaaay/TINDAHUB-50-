use super::{common::*, fulfillment::*};
use crate::{audit, auth::Auth, db::{self, Tx}, error::*, state::AppState, util::*};
use axum::{extract::{Path, Query as AxQuery, State}, http::StatusCode, routing::{get, post}, Json, Router};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

pub struct Line { pub variant_id: Uuid, pub product_name: String, pub variant_name: String, pub sku: String, pub qty: i32, pub unit_price: Decimal, pub unit_cost: Decimal, pub category_id: Option<Uuid>, pub product_id: Uuid }

pub struct Priced {
    pub lines: Vec<Line>, pub subtotal: Decimal, pub discount: Decimal, pub shipping: Decimal, pub tax: Decimal, pub total: Decimal,
    pub discount_id: Option<Uuid>, pub discount_code: Option<String>, pub shipping_name: String, pub shipping_id: Uuid,
}

#[derive(sqlx::FromRow)]
struct Settings { tax_rate: Decimal, tax_inclusive: bool, out_of_stock_behavior: String, reservation_rule: String, auto_confirm_orders: bool, enabled_payment_methods: Vec<String> }

pub async fn load_settings(tx: &mut Tx) -> AppResult<(Decimal, bool, String, String, bool, Vec<String>)> {
    let s: Settings = sqlx::query_as("SELECT tax_rate, tax_inclusive, out_of_stock_behavior, reservation_rule, auto_confirm_orders, enabled_payment_methods FROM tenant_settings").fetch_one(&mut **tx).await?;
    Ok((s.tax_rate, s.tax_inclusive, s.out_of_stock_behavior, s.reservation_rule, s.auto_confirm_orders, s.enabled_payment_methods))
}

pub async fn price_cart(tx: &mut Tx, items: &[(Uuid, i32)], shipping_id: Uuid, code: Option<&str>, province: Option<&str>, storefront: bool) -> AppResult<Priced> {
    if items.is_empty() { return Err(invalid("Your cart is empty")); }
    if items.len() > 100 { return Err(invalid("Too many items")); }
    let (tax_rate, tax_inclusive, oos, _, _, _) = load_settings(tx).await?;
    let mut lines = vec![];
    for (vid, qty) in items {
        if *qty <= 0 || *qty > 999 { return Err(invalid("Invalid quantity")); }
        let r: Option<(String, String, Decimal, bool, String, String, Decimal, Option<Uuid>, Uuid)> = sqlx::query_as(
            "SELECT v.sku, v.name, v.selling_price, v.active, p.name, p.status, \
             coalesce((SELECT l.supplier_cost FROM product_supplier_links l WHERE l.variant_id = v.id AND l.active ORDER BY l.is_preferred DESC, l.supplier_cost LIMIT 1), v.cost_price), p.category_id, p.id \
             FROM product_variants v JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE v.id = $1").bind(vid).fetch_optional(&mut **tx).await?;
        let (sku, vname, price, active, pname, pstatus, cost, cat, pid) = r.ok_or_else(|| invalid("A product in your cart is no longer available"))?;
        if !active || (storefront && pstatus != "active") { return Err(conflict(format!("{pname} is not available for sale"))); }
        if let Some(avail) = availability(tx, *vid).await? {
            if avail < *qty as i64 && oos != "backorder" { return Err(conflict(format!("Only {avail} left of {pname} ({vname})"))); }
        }
        lines.push(Line { variant_id: *vid, product_name: pname, variant_name: vname, sku, qty: *qty, unit_price: price, unit_cost: cost, category_id: cat, product_id: pid });
    }
    let subtotal: Decimal = lines.iter().map(|l| l.unit_price * Decimal::from(l.qty)).sum();

    let mut discount = Decimal::ZERO;
    let mut free_ship = false;
    let mut discount_id = None;
    let mut discount_code = None;
    if let Some(code) = code.map(|c| c.trim()).filter(|c| !c.is_empty()) {
        let d: Option<(Uuid, String, String, Decimal, Decimal, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
            "SELECT id, code, kind, value, min_purchase, product_id, category_id FROM discounts WHERE upper(code) = upper($1) AND active AND (starts_at IS NULL OR starts_at <= now()) AND (ends_at IS NULL OR ends_at >= now()) AND (usage_limit IS NULL OR used_count < usage_limit)").bind(code).fetch_optional(&mut **tx).await?;
        let (id, c, kind, value, min, prod, cat) = d.ok_or_else(|| invalid("That coupon code is not valid"))?;
        let eligible: Decimal = lines.iter().filter(|l| prod.map(|p| p == l.product_id).unwrap_or(true) && cat.map(|c| Some(c) == l.category_id).unwrap_or(true)).map(|l| l.unit_price * Decimal::from(l.qty)).sum();
        if eligible.is_zero() && kind != "free_shipping" { return Err(invalid("That coupon does not apply to the items in your cart")); }
        if subtotal < min { return Err(invalid(format!("Spend at least {min} to use this coupon"))); }
        match kind.as_str() {
            "percent" => discount = round2(eligible * value / Decimal::from(100)),
            "fixed" => discount = value.min(eligible),
            _ => free_ship = true,
        }
        discount_id = Some(id);
        discount_code = Some(c);
    }
    let sh: Option<(String, Decimal, Option<Decimal>, Vec<String>, bool)> = sqlx::query_as("SELECT name, fee, free_over, provinces, active FROM shipping_options WHERE id = $1").bind(shipping_id).fetch_optional(&mut **tx).await?;
    let (shipping_name, fee, free_over, provinces, active) = sh.ok_or_else(|| invalid("Choose a shipping option"))?;
    if !active { return Err(conflict("That shipping option is not available")); }
    if !provinces.is_empty() {
        let ok = province.map(|p| provinces.iter().any(|x| x.eq_ignore_ascii_case(p.trim()))).unwrap_or(false);
        if !ok { return Err(conflict("That shipping option does not deliver to your province")); }
    }
    let base = subtotal - discount;
    let shipping = if free_ship || free_over.map(|f| base >= f).unwrap_or(false) { Decimal::ZERO } else { fee };
    let (tax, total) = if tax_inclusive {
        (round2(base * tax_rate / (Decimal::from(100) + tax_rate)), base + shipping)
    } else {
        let t = round2(base * tax_rate / Decimal::from(100));
        (t, base + shipping + t)
    };
    Ok(Priced { lines, subtotal, discount, shipping, tax, total, discount_id, discount_code, shipping_name, shipping_id })
}

pub struct NewOrder<'a> {
    pub customer_id: Uuid, pub user_id: Option<Uuid>, pub items: Vec<(Uuid, i32)>, pub shipping_id: Uuid, pub payment_method: &'a str,
    pub discount_code: Option<&'a str>, pub ship_name: &'a str, pub ship_phone: &'a str, pub ship_address: Value, pub notes: Option<&'a str>,
    pub storefront: bool, pub by: Option<Uuid>,
}

pub async fn create_order(tx: &mut Tx, tenant: Uuid, n: NewOrder<'_>) -> AppResult<(Uuid, String, Decimal)> {
    let (_, _, _, rule, auto_confirm, enabled) = load_settings(tx).await?;
    let platform: Value = sqlx::query_scalar("SELECT coalesce((SELECT value FROM platform_settings WHERE key = 'payment_methods'), '[]'::jsonb)").fetch_one(&mut **tx).await?;
    let allowed_platform = platform.as_array().map(|a| a.iter().any(|m| m.as_str() == Some(n.payment_method))).unwrap_or(false);
    let method_ok = (enabled.iter().any(|m| m == n.payment_method) && allowed_platform) || (!n.storefront && n.payment_method == "cash");
    if !method_ok { return Err(invalid("That payment method is not available")); }
    if n.ship_name.trim().is_empty() || n.ship_phone.trim().is_empty() { return Err(invalid("Delivery name and phone are required")); }
    let province = n.ship_address.get("province").and_then(|v| v.as_str());
    let p = price_cart(tx, &n.items, n.shipping_id, n.discount_code, province, n.storefront).await?;
    if let Some(did) = p.discount_id {
        let ok = sqlx::query("UPDATE discounts SET used_count = used_count + 1 WHERE id = $1 AND (usage_limit IS NULL OR used_count < usage_limit)").bind(did).execute(&mut **tx).await?.rows_affected();
        if ok == 0 { return Err(conflict("That coupon has reached its usage limit")); }
    }
    let order_no = next_no(tx, "order", "ORD").await?;
    let pay_status = if n.payment_method == "cod" { "cod_pending" } else { "pending" };
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO customer_orders (order_no, customer_id, user_id, payment_status, subtotal, discount_total, shipping_fee, tax_total, grand_total, discount_id, discount_code, shipping_option_id, shipping_option_name, payment_method, ship_name, ship_phone, ship_address, notes, source) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19) RETURNING id")
        .bind(&order_no).bind(n.customer_id).bind(n.user_id).bind(pay_status).bind(p.subtotal).bind(p.discount).bind(p.shipping).bind(p.tax).bind(p.total).bind(p.discount_id).bind(&p.discount_code)
        .bind(p.shipping_id).bind(&p.shipping_name).bind(n.payment_method).bind(n.ship_name.trim()).bind(n.ship_phone.trim()).bind(&n.ship_address).bind(n.notes).bind(if n.storefront { "storefront" } else { "manual" })
        .fetch_one(&mut **tx).await?;
    for l in &p.lines {
        sqlx::query("INSERT INTO customer_order_items (order_id, variant_id, product_name, variant_name, sku, qty, unit_price, unit_cost, line_total) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)")
            .bind(id).bind(l.variant_id).bind(&l.product_name).bind(&l.variant_name).bind(&l.sku).bind(l.qty).bind(l.unit_price).bind(l.unit_cost).bind(l.unit_price * Decimal::from(l.qty)).execute(&mut **tx).await?;
    }
    let provider = if matches!(n.payment_method, "gcash" | "maya" | "card") { "sandbox" } else { "manual" };
    sqlx::query("INSERT INTO payments (order_id, method, status, amount, provider, recorded_by) VALUES ($1,$2,'pending',$3,$4,$5)").bind(id).bind(n.payment_method).bind(p.total).bind(provider).bind(n.by).execute(&mut **tx).await?;
    if rule == "on_order" { reserve_order_items(tx, id).await?; }
    notify_owner(tx, tenant, "new_order", "New order", &format!("{order_no} for {}", p.total), "/app/orders").await?;
    if let Some(u) = n.user_id { notify_user(tx, u, Some(tenant), "order", "Order placed", &order_no, "/me/orders").await?; }
    if auto_confirm && n.payment_method == "cod" { apply_transition(tx, id, "confirmed", None, None, None, n.by).await?; }
    Ok((id, order_no, p.total))
}

const FLOW: &[(&str, &[&str])] = &[
    ("pending", &["confirmed", "cancelled"]),
    ("confirmed", &["processing", "cancelled"]),
    ("processing", &["shipped", "cancelled"]),
    ("partially_shipped", &["shipped"]),
    ("shipped", &["delivered"]),
    ("delivered", &["completed"]),
];

pub async fn apply_transition(tx: &mut Tx, order: Uuid, to: &str, note: Option<&str>, carrier: Option<&str>, tracking: Option<&str>, by: Option<Uuid>) -> AppResult<()> {
    let (status, pay_status, method, customer, total): (String, String, String, Uuid, Decimal) = sqlx::query_as("SELECT status, payment_status, payment_method, customer_id, grand_total FROM customer_orders WHERE id = $1 FOR UPDATE").bind(order).fetch_optional(&mut **tx).await?.ok_or(AppError::NotFound)?;
    let allowed = FLOW.iter().find(|(f, _)| *f == status).map(|(_, t)| t.contains(&to)).unwrap_or(false);
    if !allowed { return Err(conflict(format!("An order that is {status} cannot move to {to}"))); }
    match to {
        "confirmed" => {
            if !(pay_status == "paid" || pay_status == "cod_pending") { return Err(conflict("The order cannot be confirmed until payment is received or cash on delivery is chosen")); }
            let (_, _, oos, _, _, _) = load_settings(tx).await?;
            let items: Vec<(Uuid, String, i32, i32)> = sqlx::query_as("SELECT variant_id, product_name, qty, reserved_qty FROM customer_order_items WHERE order_id = $1").bind(order).fetch_all(&mut **tx).await?;
            for (v, name, qty, reserved) in items {
                if let Some(avail) = availability(tx, v).await? {
                    if avail < (qty - reserved) as i64 && oos != "backorder" { return Err(conflict(format!("Not enough stock for {name} (available {avail})"))); }
                }
            }
            reserve_order_items(tx, order).await?;
            sqlx::query("UPDATE customer_orders SET confirmed_at = now() WHERE id = $1").bind(order).execute(&mut **tx).await?;
        }
        "cancelled" => {
            let shipped: i64 = sqlx::query_scalar("SELECT coalesce(sum(shipped_qty),0)::bigint FROM customer_order_items WHERE order_id = $1").bind(order).fetch_one(&mut **tx).await?;
            if shipped > 0 { return Err(conflict("An order that has shipped items cannot be cancelled. Use returns and refunds instead")); }
            let open: i64 = sqlx::query_scalar("SELECT count(*) FROM purchase_orders WHERE order_id = $1 AND status IN ('sent','accepted','shipped','received')").bind(order).fetch_one(&mut **tx).await?;
            if open > 0 { return Err(conflict("Cancel the active supplier purchase orders first")); }
            sqlx::query("UPDATE purchase_orders SET status = 'cancelled' WHERE order_id = $1 AND status = 'draft'").bind(order).execute(&mut **tx).await?;
            release_order_items(tx, order).await?;
            sqlx::query("UPDATE payments SET status = 'cancelled' WHERE order_id = $1 AND status = 'pending'").bind(order).execute(&mut **tx).await?;
            if let Some((pid, amount)) = sqlx::query_as::<_, (Uuid, Decimal)>("SELECT id, amount - refunded_amount FROM payments WHERE order_id = $1 AND status IN ('paid','partially_refunded') LIMIT 1").bind(order).fetch_optional(&mut **tx).await? {
                if amount > Decimal::ZERO {
                    sqlx::query("INSERT INTO refunds (payment_id, order_id, amount, reason, created_by) VALUES ($1,$2,$3,'Order cancelled',$4)").bind(pid).bind(order).bind(amount).bind(by).execute(&mut **tx).await?;
                }
            }
            sqlx::query("UPDATE customer_orders SET cancelled_at = now() WHERE id = $1").bind(order).execute(&mut **tx).await?;
        }
        "shipped" => {
            let items: Vec<(Uuid, i32)> = sqlx::query_as("SELECT id, qty - shipped_qty FROM customer_order_items WHERE order_id = $1 AND qty > shipped_qty").bind(order).fetch_all(&mut **tx).await?;
            sqlx::query("UPDATE customer_orders SET status = 'processing' WHERE id = $1 AND status = 'partially_shipped'").bind(order).execute(&mut **tx).await?;
            fulfill_items(tx, order, &items, carrier, tracking, None, None, "shipped", by).await?;
            sqlx::query("UPDATE customer_orders SET status = 'shipped' WHERE id = $1 AND status IN ('processing','partially_shipped')").bind(order).execute(&mut **tx).await?;
        }
        "delivered" => {
            let pending: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM shipments WHERE order_id = $1 AND status IN ('shipped','in_transit')").bind(order).fetch_all(&mut **tx).await?;
            for s in pending { update_shipment(tx, s, Some("delivered"), None, None, note, by, false).await?; }
            let st: String = sqlx::query_scalar("SELECT status FROM customer_orders WHERE id = $1").bind(order).fetch_one(&mut **tx).await?;
            if st != "delivered" { sqlx::query("UPDATE customer_orders SET status = 'delivered' WHERE id = $1").bind(order).execute(&mut **tx).await?; delivered_effects(tx, order, by).await?; }
        }
        "completed" => {
            if pay_status != "paid" && pay_status != "partially_refunded" { return Err(conflict(if method == "cod" { "Collect the cash on delivery payment before completing the order" } else { "Payment must be received before completing the order" })); }
            sqlx::query("UPDATE customer_orders SET completed_at = now() WHERE id = $1").bind(order).execute(&mut **tx).await?;
            let rate: Decimal = sqlx::query_scalar("SELECT loyalty_points_per_peso FROM tenant_settings").fetch_one(&mut **tx).await?;
            let pts = (total * rate).floor().to_string().parse::<i32>().unwrap_or(0);
            if pts > 0 { award_points(tx, customer, pts, "Purchase reward", Some("order"), Some(order), by).await?; }
        }
        _ => {}
    }
    if to != "shipped" && to != "delivered" {
        sqlx::query("UPDATE customer_orders SET status = $2 WHERE id = $1").bind(order).bind(to).execute(&mut **tx).await?;
    }
    Ok(())
}

pub async fn mark_paid(tx: &mut Tx, payment: Uuid, reference: Option<&str>, by: Option<Uuid>, tenant: Uuid) -> AppResult<()> {
    let (order, status, amount, method): (Option<Uuid>, String, Decimal, String) = sqlx::query_as("SELECT order_id, status, amount, method FROM payments WHERE id = $1 FOR UPDATE").bind(payment).fetch_optional(&mut **tx).await?.ok_or(AppError::NotFound)?;
    if status == "paid" { return Err(conflict("This payment was already recorded as paid")); }
    if status != "pending" { return Err(conflict(format!("A {status} payment cannot be marked as paid"))); }
    let Some(order) = order else { return Err(conflict("Only order payments can be marked here")) };
    sqlx::query("UPDATE payments SET status = 'paid', paid_at = now(), provider_ref = coalesce($2, provider_ref), recorded_by = coalesce($3, recorded_by) WHERE id = $1").bind(payment).bind(reference).bind(by).execute(&mut **tx).await?;
    let (no, tax, ostatus, user): (String, Decimal, String, Option<Uuid>) = sqlx::query_as("UPDATE customer_orders SET payment_status = 'paid' WHERE id = $1 RETURNING order_no, tax_total, status, user_id").bind(order).fetch_one(&mut **tx).await?;
    add_income(tx, "order", order, &format!("Order {no} ({method})"), amount, tax, by).await?;
    sqlx::query("UPDATE receivables SET amount_paid = amount, status = 'paid' WHERE order_id = $1 AND status <> 'paid'").bind(order).execute(&mut **tx).await?;
    let (_, _, _, rule, auto_confirm, _) = load_settings(tx).await?;
    if rule == "on_payment" { reserve_order_items(tx, order).await?; }
    notify_owner(tx, tenant, "payment", "Payment received", &format!("{no}: {amount}"), "/app/payments").await?;
    if let Some(u) = user { notify_user(tx, u, Some(tenant), "payment", "Payment received", &no, "/me/orders").await?; }
    if auto_confirm && ostatus == "pending" { apply_transition(tx, order, "confirmed", None, None, None, by).await?; }
    Ok(())
}

async fn orders_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("orders.view")?;
    let (page, per) = page_params(&q);
    let from = parse_date(&q, "from")?;
    let to = parse_date(&q, "to")?;
    let status = q.get("status").cloned().filter(|s| !s.is_empty());
    let pay = q.get("payment_status").cloned().filter(|s| !s.is_empty());
    let method = q.get("payment_method").cloned().filter(|s| !s.is_empty());
    let customer: Option<Uuid> = q.get("customer_id").and_then(|v| v.parse().ok());
    let term = q.get("q").filter(|s| !s.is_empty()).map(|s| format!("%{}%", esc_like(s)));
    let filt = "($1::text IS NULL OR o.status = $1) AND ($2::text IS NULL OR o.payment_status = $2) AND ($3::text IS NULL OR o.payment_method = $3) AND ($4::uuid IS NULL OR o.customer_id = $4) AND ($5::date IS NULL OR o.placed_at::date >= $5) AND ($6::date IS NULL OR o.placed_at::date <= $6) AND ($7::text IS NULL OR o.order_no ILIKE $7 OR c.name ILIKE $7 OR c.email ILIKE $7)";
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM customer_orders o JOIN customers c ON c.id = o.customer_id WHERE {filt}")).bind(&status).bind(&pay).bind(&method).bind(customer).bind(from).bind(to).bind(&term).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(&format!("SELECT to_jsonb(o) || jsonb_build_object('customer_name', c.name, 'customer_email', c.email, 'item_count', (SELECT coalesce(sum(qty),0) FROM customer_order_items i WHERE i.order_id = o.id)) FROM customer_orders o JOIN customers c ON c.id = o.customer_id WHERE {filt} ORDER BY o.placed_at DESC LIMIT $8 OFFSET $9"))
        .bind(&status).bind(&pay).bind(&method).bind(customer).bind(from).bind(to).bind(&term).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

pub async fn order_detail_json(tx: &mut Tx, id: Uuid) -> AppResult<Value> {
    sqlx::query_scalar(
        "SELECT to_jsonb(o) || jsonb_build_object( \
          'customer', (SELECT jsonb_build_object('id', c.id, 'name', c.name, 'email', c.email, 'phone', c.phone) FROM customers c WHERE c.id = o.customer_id), \
          'items', (SELECT coalesce(jsonb_agg(to_jsonb(i) || jsonb_build_object('profit', (i.unit_price - i.unit_cost) * i.qty, 'linked_qty', (SELECT coalesce(sum(l.qty),0) FROM order_item_po_links l WHERE l.order_item_id = i.id)) ORDER BY i.id), '[]') FROM customer_order_items i WHERE i.order_id = o.id), \
          'payments', (SELECT coalesce(jsonb_agg(to_jsonb(p) ORDER BY p.created_at), '[]') FROM payments p WHERE p.order_id = o.id), \
          'purchase_orders', (SELECT coalesce(jsonb_agg(jsonb_build_object('id', po.id, 'po_no', po.po_no, 'status', po.status, 'supplier', sp.name, 'total_cost', po.total_cost)), '[]') FROM purchase_orders po JOIN supplier_profiles sp ON sp.id = po.supplier_id WHERE po.order_id = o.id), \
          'shipments', (SELECT coalesce(jsonb_agg(to_jsonb(s) || jsonb_build_object('events', (SELECT coalesce(jsonb_agg(to_jsonb(e) ORDER BY e.at), '[]') FROM shipment_events e WHERE e.shipment_id = s.id)) ORDER BY s.created_at), '[]') FROM shipments s WHERE s.order_id = o.id), \
          'refunds', (SELECT coalesce(jsonb_agg(to_jsonb(r) ORDER BY r.created_at), '[]') FROM refunds r WHERE r.order_id = o.id), \
          'returns', (SELECT coalesce(jsonb_agg(to_jsonb(r) ORDER BY r.created_at), '[]') FROM order_returns r WHERE r.order_id = o.id)) \
         FROM customer_orders o WHERE o.id = $1").bind(id).fetch_optional(&mut **tx).await?.ok_or(AppError::NotFound)
}

async fn order_get(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    a.require("orders.view")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v = order_detail_json(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct ManualItem { variant_id: Uuid, qty: i32 }
#[derive(Deserialize)]
struct ManualOrder {
    customer_id: Uuid, items: Vec<ManualItem>, shipping_option_id: Uuid, payment_method: String, discount_code: Option<String>,
    ship_name: String, ship_phone: String, ship_address: Option<Value>, notes: Option<String>,
}

async fn order_create(State(st): State<AppState>, a: Auth, Json(b): Json<ManualOrder>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("orders.create")?;
    let tenant = a.tenant_id()?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (id, no, total) = create_order(&mut tx, tenant, NewOrder { customer_id: b.customer_id, user_id: None, items: b.items.iter().map(|i| (i.variant_id, i.qty)).collect(), shipping_id: b.shipping_option_id, payment_method: &b.payment_method, discount_code: b.discount_code.as_deref(), ship_name: &b.ship_name, ship_phone: &b.ship_phone, ship_address: b.ship_address.unwrap_or(json!({})), notes: b.notes.as_deref(), storefront: false, by: Some(a.user.id) }).await?;
    audit::log(&mut tx, &a, "order.create", "order", Some(&id.to_string()), json!({ "order_no": no, "total": total, "source": "manual" })).await?;
    let v = order_detail_json(&mut tx, id).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(v)))
}

#[derive(Deserialize)]
struct TransitionReq { to: String, note: Option<String>, carrier: Option<String>, tracking_no: Option<String> }

async fn order_transition(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<TransitionReq>) -> AppResult<Json<Value>> {
    a.require("orders.process")?;
    if matches!(b.to.as_str(), "confirmed" | "cancelled") { a.require("orders.edit")?; }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let from: String = sqlx::query_scalar("SELECT status FROM customer_orders WHERE id = $1").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    apply_transition(&mut tx, id, &b.to, b.note.as_deref(), b.carrier.as_deref(), b.tracking_no.as_deref(), Some(a.user.id)).await?;
    audit::log(&mut tx, &a, "order.status_changed", "order", Some(&id.to_string()), json!({ "from": from, "to": b.to, "note": b.note })).await?;
    let v = order_detail_json(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn payments_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("payments.view")?;
    let (page, per) = page_params(&q);
    let status = q.get("status").cloned().filter(|s| !s.is_empty());
    let method = q.get("method").cloned().filter(|s| !s.is_empty());
    let from = parse_date(&q, "from")?;
    let to = parse_date(&q, "to")?;
    let filt = "($1::text IS NULL OR p.status = $1) AND ($2::text IS NULL OR p.method = $2) AND ($3::date IS NULL OR p.created_at::date >= $3) AND ($4::date IS NULL OR p.created_at::date <= $4)";
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM payments p WHERE {filt}")).bind(&status).bind(&method).bind(from).bind(to).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(&format!("SELECT to_jsonb(p) || jsonb_build_object('order_no', o.order_no, 'receipt_no', s.receipt_no, 'customer', c.name) FROM payments p LEFT JOIN customer_orders o ON o.id = p.order_id LEFT JOIN customers c ON c.id = o.customer_id LEFT JOIN pos_sales s ON s.id = p.pos_sale_id WHERE {filt} ORDER BY p.created_at DESC LIMIT $5 OFFSET $6"))
        .bind(&status).bind(&method).bind(from).bind(to).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

#[derive(Deserialize)]
struct PaidReq { reference: Option<String> }

async fn payment_mark_paid(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, body: Option<Json<PaidReq>>) -> AppResult<Json<Value>> {
    a.require("payments.process")?;
    let tenant = a.tenant_id()?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (provider, method): (String, String) = sqlx::query_as("SELECT provider, method FROM payments WHERE id = $1").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if provider == "sandbox" { return Err(conflict(format!("{method} payments are confirmed by the payment gateway, not manually"))); }
    mark_paid(&mut tx, id, body.and_then(|b| b.0.reference).as_deref(), Some(a.user.id), tenant).await?;
    audit::log(&mut tx, &a, "payment.marked_paid", "payment", Some(&id.to_string()), json!({ "method": method })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/m/orders", get(orders_list).post(order_create))
        .route("/m/orders/{id}", get(order_get))
        .route("/m/orders/{id}/transition", post(order_transition))
        .route("/m/payments", get(payments_list))
        .route("/m/payments/{id}/mark-paid", post(payment_mark_paid))
}
