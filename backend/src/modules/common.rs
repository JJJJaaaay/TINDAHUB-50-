use crate::{db::Tx, error::*};
use rust_decimal::Decimal;
use serde_json::{json, Value};
use uuid::Uuid;

pub async fn next_no(tx: &mut Tx, kind: &str, prefix: &str) -> AppResult<String> {
    Ok(sqlx::query_scalar("SELECT next_doc_no($1, $2)").bind(kind).bind(prefix).fetch_one(&mut **tx).await?)
}

pub async fn notify_user(tx: &mut Tx, user_id: Uuid, tenant: Option<Uuid>, kind: &str, title: &str, body: &str, link: &str) -> AppResult<()> {
    sqlx::query("INSERT INTO notifications (user_id, tenant_id, kind, title, body, link) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(user_id).bind(tenant).bind(kind).bind(title).bind(body).bind(link).execute(&mut **tx).await?;
    Ok(())
}

pub async fn notify_owner(tx: &mut Tx, tenant: Uuid, kind: &str, title: &str, body: &str, link: &str) -> AppResult<()> {
    let row: Option<(Uuid, bool)> = sqlx::query_as(
        "SELECT t.owner_user_id, coalesce((s.notify_prefs ->> $2)::boolean, true) FROM tenants t LEFT JOIN tenant_settings s ON s.tenant_id = t.id WHERE t.id = $1",
    )
    .bind(tenant).bind(kind).fetch_optional(&mut **tx).await?;
    if let Some((owner, enabled)) = row {
        if enabled { notify_user(tx, owner, Some(tenant), kind, title, body, link).await?; }
    }
    Ok(())
}

pub async fn adjust_stock(tx: &mut Tx, variant: Uuid, location: Uuid, delta: i32, reason: &str, ref_type: Option<&str>, ref_id: Option<Uuid>, note: Option<&str>, by: Option<Uuid>) -> AppResult<()> {
    if delta == 0 { return Ok(()); }
    let cur: Option<i32> = sqlx::query_scalar("SELECT on_hand FROM inventory WHERE variant_id = $1 AND location_id = $2 FOR UPDATE").bind(variant).bind(location).fetch_optional(&mut **tx).await?;
    let new = cur.unwrap_or(0) + delta;
    if new < 0 { return Err(conflict("Not enough stock at that location")); }
    sqlx::query("INSERT INTO inventory (variant_id, location_id, on_hand) VALUES ($1,$2,$3) ON CONFLICT (tenant_id, variant_id, location_id) DO UPDATE SET on_hand = EXCLUDED.on_hand, updated_at = now()")
        .bind(variant).bind(location).bind(new).execute(&mut **tx).await?;
    if delta < 0 {
        let (on_hand, reserved): (i64, i64) = sqlx::query_as(
            "SELECT coalesce(sum(i.on_hand),0)::bigint, coalesce(sum(i.reserved),0)::bigint FROM inventory i JOIN warehouse_locations l ON l.id = i.location_id AND l.tenant_id = i.tenant_id WHERE i.variant_id = $1 AND l.kind = 'storage'")
            .bind(variant).fetch_one(&mut **tx).await?;
        if on_hand < reserved { return Err(conflict("That stock is reserved for open customer orders")); }
    }
    sqlx::query("INSERT INTO stock_movements (variant_id, location_id, qty_delta, reason, ref_type, ref_id, note, created_by) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)")
        .bind(variant).bind(location).bind(delta).bind(reason).bind(ref_type).bind(ref_id).bind(note).bind(by).execute(&mut **tx).await?;
    Ok(())
}

pub async fn default_location(tx: &mut Tx, kind: &str) -> AppResult<Uuid> {
    sqlx::query_scalar("SELECT id FROM warehouse_locations WHERE kind = $1 AND active ORDER BY created_at LIMIT 1").bind(kind).fetch_optional(&mut **tx).await?
        .ok_or_else(|| conflict(format!("Create an active {kind} location first (WMS Settings)")))
}

/// None means stock is not tracked or unknown, so the item is treated as sellable.
pub async fn availability(tx: &mut Tx, variant: Uuid) -> AppResult<Option<i64>> {
    let method: String = sqlx::query_scalar("SELECT p.inventory_method FROM product_variants v JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE v.id = $1").bind(variant).fetch_one(&mut **tx).await?;
    match method.as_str() {
        "merchant" => Ok(Some(sqlx::query_scalar::<_, i64>(
            "SELECT coalesce(sum(i.on_hand - i.reserved),0)::bigint FROM inventory i JOIN warehouse_locations l ON l.id = i.location_id AND l.tenant_id = i.tenant_id WHERE i.variant_id = $1 AND l.kind = 'storage'")
            .bind(variant).fetch_one(&mut **tx).await?)),
        "supplier" => {
            let row: Option<Option<i32>> = sqlx::query_scalar(
                "SELECT coalesce(l.supplier_stock, sp.stock_qty) FROM product_supplier_links l LEFT JOIN supplier_products sp ON sp.id = l.supplier_product_id WHERE l.variant_id = $1 AND l.active ORDER BY l.is_preferred DESC, l.supplier_cost LIMIT 1")
                .bind(variant).fetch_optional(&mut **tx).await?;
            Ok(match row { None => Some(0), Some(None) => None, Some(Some(n)) => Some(n as i64) })
        }
        _ => Ok(None),
    }
}

pub async fn reserve_stock(tx: &mut Tx, variant: Uuid, qty: i32) -> AppResult<i32> {
    let rows: Vec<(Uuid, i32)> = sqlx::query_as(
        "SELECT i.id, (i.on_hand - i.reserved) FROM inventory i JOIN warehouse_locations l ON l.id = i.location_id AND l.tenant_id = i.tenant_id WHERE i.variant_id = $1 AND l.kind = 'storage' AND i.on_hand > i.reserved ORDER BY (i.on_hand - i.reserved) DESC FOR UPDATE OF i")
        .bind(variant).fetch_all(&mut **tx).await?;
    let mut left = qty;
    for (id, avail) in rows {
        if left == 0 { break; }
        let take = avail.min(left);
        sqlx::query("UPDATE inventory SET reserved = reserved + $2, updated_at = now() WHERE id = $1").bind(id).bind(take).execute(&mut **tx).await?;
        left -= take;
    }
    Ok(qty - left)
}

pub async fn release_stock(tx: &mut Tx, variant: Uuid, qty: i32) -> AppResult<()> {
    let rows: Vec<(Uuid, i32)> = sqlx::query_as("SELECT id, reserved FROM inventory WHERE variant_id = $1 AND reserved > 0 ORDER BY reserved DESC FOR UPDATE").bind(variant).fetch_all(&mut **tx).await?;
    let mut left = qty;
    for (id, res) in rows {
        if left == 0 { break; }
        let take = res.min(left);
        sqlx::query("UPDATE inventory SET reserved = reserved - $2, updated_at = now() WHERE id = $1").bind(id).bind(take).execute(&mut **tx).await?;
        left -= take;
    }
    Ok(())
}

pub async fn inventory_method(tx: &mut Tx, variant: Uuid) -> AppResult<String> {
    Ok(sqlx::query_scalar("SELECT p.inventory_method FROM product_variants v JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE v.id = $1").bind(variant).fetch_one(&mut **tx).await?)
}

pub async fn reserve_order_items(tx: &mut Tx, order: Uuid) -> AppResult<()> {
    let items: Vec<(Uuid, Uuid, i32, i32)> = sqlx::query_as("SELECT id, variant_id, qty, reserved_qty FROM customer_order_items WHERE order_id = $1").bind(order).fetch_all(&mut **tx).await?;
    for (id, variant, qty, reserved) in items {
        if reserved >= qty || inventory_method(tx, variant).await? != "merchant" { continue; }
        let got = reserve_stock(tx, variant, qty - reserved).await?;
        if got > 0 {
            sqlx::query("UPDATE customer_order_items SET reserved_qty = reserved_qty + $2 WHERE id = $1").bind(id).bind(got).execute(&mut **tx).await?;
        }
    }
    Ok(())
}

pub async fn release_order_items(tx: &mut Tx, order: Uuid) -> AppResult<()> {
    let items: Vec<(Uuid, Uuid, i32)> = sqlx::query_as("SELECT id, variant_id, reserved_qty FROM customer_order_items WHERE order_id = $1 AND reserved_qty > 0").bind(order).fetch_all(&mut **tx).await?;
    for (id, variant, reserved) in items {
        release_stock(tx, variant, reserved).await?;
        sqlx::query("UPDATE customer_order_items SET reserved_qty = 0 WHERE id = $1").bind(id).execute(&mut **tx).await?;
    }
    Ok(())
}

pub async fn low_stock_check(tx: &mut Tx, tenant: Uuid, variant: Uuid) -> AppResult<()> {
    let row: Option<(String, String, i64, i32)> = sqlx::query_as(
        "SELECT p.name || ' / ' || v.name, v.sku, \
         (SELECT coalesce(sum(i.on_hand - i.reserved),0)::bigint FROM inventory i JOIN warehouse_locations l ON l.id = i.location_id AND l.tenant_id = i.tenant_id WHERE i.variant_id = v.id AND l.kind = 'storage'), \
         coalesce(v.low_stock_threshold, (SELECT low_stock_default FROM tenant_settings LIMIT 1), 5) \
         FROM product_variants v JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE v.id = $1 AND p.inventory_method = 'merchant'")
        .bind(variant).fetch_optional(&mut **tx).await?;
    if let Some((name, sku, avail, threshold)) = row {
        if avail <= threshold as i64 {
            notify_owner(tx, tenant, "low_stock", "Low stock", &format!("{name} ({sku}) has {avail} left"), "/app/inventory").await?;
            run_automations(tx, "low_stock", None, &json!({ "variant": variant, "sku": sku, "available": avail })).await?;
        }
    }
    Ok(())
}

pub async fn add_income(tx: &mut Tx, source: &str, ref_id: Uuid, description: &str, amount: Decimal, tax: Decimal, by: Option<Uuid>) -> AppResult<()> {
    sqlx::query("INSERT INTO income_entries (source, ref_id, description, amount, tax_amount, recorded_by) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(source).bind(ref_id).bind(description).bind(amount).bind(tax).bind(by).execute(&mut **tx).await?;
    Ok(())
}

pub async fn ensure_customer(tx: &mut Tx, user_id: Uuid, name: &str, email: &str, phone: Option<&str>) -> AppResult<Uuid> {
    if let Some(id) = sqlx::query_scalar::<_, Uuid>("SELECT id FROM customers WHERE user_id = $1").bind(user_id).fetch_optional(&mut **tx).await? {
        return Ok(id);
    }
    if let Some(id) = sqlx::query_scalar::<_, Uuid>("SELECT id FROM customers WHERE lower(email) = lower($1) AND user_id IS NULL").bind(email).fetch_optional(&mut **tx).await? {
        sqlx::query("UPDATE customers SET user_id = $2 WHERE id = $1").bind(id).bind(user_id).execute(&mut **tx).await?;
        return Ok(id);
    }
    let id: Uuid = sqlx::query_scalar("INSERT INTO customers (user_id, name, email, phone, source) VALUES ($1,$2,$3,$4,'storefront') RETURNING id").bind(user_id).bind(name).bind(email).bind(phone).fetch_one(&mut **tx).await?;
    run_automations(tx, "new_customer", Some(id), &json!({})).await?;
    Ok(id)
}

pub async fn run_automations(tx: &mut Tx, trigger: &str, customer: Option<Uuid>, _ctx: &Value) -> AppResult<i32> {
    let rules: Vec<(Uuid, String, Value)> = sqlx::query_as("SELECT id, action, config FROM automation_rules WHERE active AND trigger_event = $1").bind(trigger).fetch_all(&mut **tx).await?;
    let mut ran = 0;
    for (id, action, config) in rules {
        match (action.as_str(), customer) {
            ("award_points", Some(c)) => {
                let pts = config.get("points").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                if pts > 0 { award_points(tx, c, pts, "Automation reward", Some("automation"), Some(id), None).await?; }
            }
            ("add_tag", Some(c)) => {
                if let Some(tag) = config.get("tag").and_then(|v| v.as_str()) {
                    sqlx::query("UPDATE customers SET tags = array_append(tags, $2) WHERE id = $1 AND NOT ($2 = ANY(tags))").bind(c).bind(tag).execute(&mut **tx).await?;
                }
            }
            ("notify_owner", _) => {
                let tenant: Option<Uuid> = sqlx::query_scalar("SELECT app_tenant()").fetch_one(&mut **tx).await?;
                if let Some(t) = tenant {
                    let msg = config.get("message").and_then(|v| v.as_str()).unwrap_or("Automation triggered");
                    notify_owner(tx, t, "automation", "Automation", msg, "/app/crm/automations").await?;
                }
            }
            _ => continue,
        }
        sqlx::query("UPDATE automation_rules SET run_count = run_count + 1, last_run_at = now() WHERE id = $1").bind(id).execute(&mut **tx).await?;
        ran += 1;
    }
    Ok(ran)
}

pub async fn award_points(tx: &mut Tx, customer: Uuid, points: i32, reason: &str, ref_type: Option<&str>, ref_id: Option<Uuid>, by: Option<Uuid>) -> AppResult<()> {
    if points == 0 { return Ok(()); }
    let balance: i32 = sqlx::query_scalar("SELECT loyalty_points FROM customers WHERE id = $1 FOR UPDATE").bind(customer).fetch_one(&mut **tx).await?;
    if balance + points < 0 { return Err(conflict("Not enough loyalty points")); }
    sqlx::query("UPDATE customers SET loyalty_points = loyalty_points + $2 WHERE id = $1").bind(customer).bind(points).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO loyalty_ledger (customer_id, points, reason, ref_type, ref_id, created_by) VALUES ($1,$2,$3,$4,$5,$6)").bind(customer).bind(points).bind(reason).bind(ref_type).bind(ref_id).bind(by).execute(&mut **tx).await?;
    Ok(())
}

pub fn round2(d: Decimal) -> Decimal { d.round_dp(2) }
