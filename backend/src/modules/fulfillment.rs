use super::common::*;
use crate::{db::Tx, error::*};
use rust_decimal::Decimal;
use serde_json::json;
use uuid::Uuid;

/// Creates an outbound shipment for the given order items and updates shipped quantities, stock and order status.
#[allow(clippy::too_many_arguments)]
pub async fn fulfill_items(tx: &mut Tx, order: Uuid, items: &[(Uuid, i32)], carrier: Option<&str>, tracking: Option<&str>, supplier: Option<Uuid>, po: Option<Uuid>, status: &str, by: Option<Uuid>) -> AppResult<Uuid> {
    if items.is_empty() { return Err(invalid("Nothing to ship")); }
    let ship_to: serde_json::Value = sqlx::query_scalar("SELECT jsonb_build_object('name', ship_name, 'phone', ship_phone, 'address', ship_address) FROM customer_orders WHERE id = $1").bind(order).fetch_one(&mut **tx).await?;
    let no = next_no(tx, "shipment", "SHP").await?;
    let sid: Uuid = sqlx::query_scalar("INSERT INTO shipments (shipment_no, direction, order_id, po_id, supplier_id, carrier, tracking_no, status, ship_to, shipped_at) VALUES ($1,'outbound',$2,$3,$4,$5,$6,$7,$8, CASE WHEN $7 IN ('shipped','in_transit','delivered') THEN now() END) RETURNING id")
        .bind(&no).bind(order).bind(po).bind(supplier).bind(carrier).bind(tracking).bind(status).bind(ship_to).fetch_one(&mut **tx).await?;
    for (item_id, qty) in items {
        let (variant, ordered, shipped, reserved): (Uuid, i32, i32, i32) = sqlx::query_as("SELECT variant_id, qty, shipped_qty, reserved_qty FROM customer_order_items WHERE id = $1 AND order_id = $2 FOR UPDATE").bind(item_id).bind(order).fetch_optional(&mut **tx).await?.ok_or_else(|| invalid("Item does not belong to this order"))?;
        if *qty <= 0 || shipped + qty > ordered { return Err(conflict("Shipment quantity exceeds the ordered quantity")); }
        if status != "pending" && status != "packed" {
            sqlx::query("UPDATE customer_order_items SET shipped_qty = shipped_qty + $2 WHERE id = $1").bind(item_id).bind(qty).execute(&mut **tx).await?;
            if inventory_method(tx, variant).await? == "merchant" { deduct_stock(tx, variant, *qty, reserved.min(*qty), order, by, "shipment", "order").await?; sqlx::query("UPDATE customer_order_items SET reserved_qty = reserved_qty - $2 WHERE id = $1").bind(item_id).bind(reserved.min(*qty)).execute(&mut **tx).await?; }
        }
        sqlx::query("INSERT INTO shipment_items (shipment_id, order_item_id, qty) VALUES ($1,$2,$3)").bind(sid).bind(item_id).bind(qty).execute(&mut **tx).await?;
    }
    sqlx::query("INSERT INTO shipment_events (shipment_id, status, note, created_by) VALUES ($1,$2,'Shipment created',$3)").bind(sid).bind(status).bind(by).execute(&mut **tx).await?;
    recompute_order(tx, order, by).await?;
    Ok(sid)
}

pub async fn deduct_stock(tx: &mut Tx, variant: Uuid, qty: i32, release_reserved: i32, order: Uuid, by: Option<Uuid>, reason: &str, ref_type: &str) -> AppResult<()> {
    if release_reserved > 0 { release_stock(tx, variant, release_reserved).await?; }
    let rows: Vec<(Uuid, i32)> = sqlx::query_as("SELECT i.location_id, i.on_hand FROM inventory i JOIN warehouse_locations l ON l.id = i.location_id AND l.tenant_id = i.tenant_id WHERE i.variant_id = $1 AND l.kind = 'storage' AND i.on_hand > 0 ORDER BY i.on_hand DESC FOR UPDATE OF i").bind(variant).fetch_all(&mut **tx).await?;
    let mut left = qty;
    for (loc, on_hand) in rows {
        if left == 0 { break; }
        let take = on_hand.min(left);
        adjust_stock(tx, variant, loc, -take, reason, Some(ref_type), Some(order), None, by).await?;
        left -= take;
    }
    if left > 0 { return Err(conflict("Not enough stock on hand to ship this item")); }
    let tenant: Uuid = sqlx::query_scalar("SELECT app_tenant()").fetch_one(&mut **tx).await?;
    low_stock_check(tx, tenant, variant).await?;
    Ok(())
}

/// Sets the order status from shipment progress. Only moves forward through processing -> shipped -> delivered.
pub async fn recompute_order(tx: &mut Tx, order: Uuid, by: Option<Uuid>) -> AppResult<()> {
    let (status,): (String,) = sqlx::query_as("SELECT status FROM customer_orders WHERE id = $1 FOR UPDATE").bind(order).fetch_one(&mut **tx).await?;
    if !matches!(status.as_str(), "confirmed" | "processing" | "partially_shipped" | "shipped") { return Ok(()); }
    let (total, shipped): (i64, i64) = sqlx::query_as("SELECT coalesce(sum(qty),0)::bigint, coalesce(sum(shipped_qty),0)::bigint FROM customer_order_items WHERE order_id = $1").bind(order).fetch_one(&mut **tx).await?;
    let undelivered: i64 = sqlx::query_scalar("SELECT count(*) FROM shipments WHERE order_id = $1 AND status NOT IN ('delivered','returned','failed')").bind(order).fetch_one(&mut **tx).await?;
    let delivered: i64 = sqlx::query_scalar("SELECT count(*) FROM shipments WHERE order_id = $1 AND status = 'delivered'").bind(order).fetch_one(&mut **tx).await?;
    let new = if shipped == 0 { return Ok(()) } else if shipped < total { "partially_shipped" } else if undelivered == 0 && delivered > 0 { "delivered" } else { "shipped" };
    if new == status { return Ok(()); }
    sqlx::query("UPDATE customer_orders SET status = $2 WHERE id = $1").bind(order).bind(new).execute(&mut **tx).await?;
    if new == "delivered" { delivered_effects(tx, order, by).await?; }
    Ok(())
}

pub async fn delivered_effects(tx: &mut Tx, order: Uuid, _by: Option<Uuid>) -> AppResult<()> {
    let (customer, method, pay_status, total, user): (Uuid, String, String, Decimal, Option<Uuid>) = sqlx::query_as("SELECT customer_id, payment_method, payment_status, grand_total, user_id FROM customer_orders WHERE id = $1").bind(order).fetch_one(&mut **tx).await?;
    if method == "cod" && pay_status != "paid" {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM receivables WHERE order_id = $1)").bind(order).fetch_one(&mut **tx).await?;
        if !exists {
            sqlx::query("INSERT INTO receivables (customer_id, order_id, description, amount, due_date) VALUES ($1,$2,'Cash on delivery to collect',$3, current_date + 7)").bind(customer).bind(order).bind(total).execute(&mut **tx).await?;
        }
    }
    run_automations(tx, "order_delivered", Some(customer), &json!({ "order": order })).await?;
    if let Some(u) = user {
        let tenant: Uuid = sqlx::query_scalar("SELECT app_tenant()").fetch_one(&mut **tx).await?;
        notify_user(tx, u, Some(tenant), "order", "Your order was delivered", "", "/me/orders").await?;
    }
    Ok(())
}

pub async fn ensure_payable(tx: &mut Tx, po: Uuid) -> AppResult<()> {
    sqlx::query("INSERT INTO payables (supplier_id, po_id, description, amount, due_date) SELECT supplier_id, id, 'Purchase order ' || po_no, total_cost, current_date + payment_terms_days FROM purchase_orders WHERE id = $1 ON CONFLICT (tenant_id, po_id) WHERE po_id IS NOT NULL DO NOTHING")
        .bind(po).execute(&mut **tx).await?;
    Ok(())
}

const SHIP_FLOW: &[(&str, &[&str])] = &[
    ("pending", &["packed", "shipped", "failed"]),
    ("packed", &["shipped", "failed"]),
    ("shipped", &["in_transit", "delivered", "failed"]),
    ("in_transit", &["delivered", "failed"]),
    ("failed", &["shipped"]),
    ("delivered", &["returned"]),
];

#[allow(clippy::too_many_arguments)]
pub async fn update_shipment(tx: &mut Tx, id: Uuid, status: Option<&str>, carrier: Option<&str>, tracking: Option<&str>, note: Option<&str>, by: Option<Uuid>, allow_returned: bool) -> AppResult<()> {
    let (cur, order, po): (String, Option<Uuid>, Option<Uuid>) = sqlx::query_as("SELECT status, order_id, po_id FROM shipments WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut **tx).await?.ok_or(AppError::NotFound)?;
    if let Some(to) = status {
        if to != cur {
            let ok = SHIP_FLOW.iter().find(|(f, _)| *f == cur).map(|(_, t)| t.contains(&to)).unwrap_or(false);
            if !ok || (to == "returned" && !allow_returned) { return Err(conflict(format!("A {cur} shipment cannot move to {to}"))); }
            if cur == "pending" || cur == "packed" {
                if matches!(to, "shipped") {
                    if let Some(o) = order {
                        let lines: Vec<(Uuid, i32)> = sqlx::query_as("SELECT order_item_id, qty FROM shipment_items WHERE shipment_id = $1").bind(id).fetch_all(&mut **tx).await?;
                        for (item, qty) in lines {
                            let (variant, reserved): (Uuid, i32) = sqlx::query_as("SELECT variant_id, reserved_qty FROM customer_order_items WHERE id = $1").bind(item).fetch_one(&mut **tx).await?;
                            sqlx::query("UPDATE customer_order_items SET shipped_qty = shipped_qty + $2 WHERE id = $1").bind(item).bind(qty).execute(&mut **tx).await?;
                            if inventory_method(tx, variant).await? == "merchant" { deduct_stock(tx, variant, qty, reserved.min(qty), o, by, "shipment", "order").await?; sqlx::query("UPDATE customer_order_items SET reserved_qty = reserved_qty - $2 WHERE id = $1").bind(item).bind(reserved.min(qty)).execute(&mut **tx).await?; }
                        }
                    }
                }
            }
            sqlx::query("UPDATE shipments SET status = $2, shipped_at = CASE WHEN $2 = 'shipped' AND shipped_at IS NULL THEN now() ELSE shipped_at END, delivered_at = CASE WHEN $2 = 'delivered' THEN now() ELSE delivered_at END WHERE id = $1").bind(id).bind(to).execute(&mut **tx).await?;
            sqlx::query("INSERT INTO shipment_events (shipment_id, status, note, created_by) VALUES ($1,$2,$3,$4)").bind(id).bind(to).bind(note).bind(by).execute(&mut **tx).await?;
        }
    }
    if carrier.is_some() || tracking.is_some() {
        sqlx::query("UPDATE shipments SET carrier = coalesce($2, carrier), tracking_no = coalesce($3, tracking_no) WHERE id = $1").bind(id).bind(carrier).bind(tracking).execute(&mut **tx).await?;
        if status.is_none() || status == Some(cur.as_str()) {
            sqlx::query("INSERT INTO shipment_events (shipment_id, status, note, created_by) VALUES ($1,$2,'Tracking information updated',$3)").bind(id).bind(&cur).bind(by).execute(&mut **tx).await?;
        }
    }
    if let Some(o) = order { recompute_order(tx, o, by).await?; }
    if status == Some("delivered") {
        if let Some(p) = po { sqlx::query("UPDATE purchase_orders SET status = 'closed' WHERE id = $1 AND status = 'shipped' AND fulfillment_type = 'dropship'").bind(p).execute(&mut **tx).await?; }
    }
    Ok(())
}
