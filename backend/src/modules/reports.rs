use crate::{auth::Auth, db, error::*, state::AppState, util::*};
use axum::{extract::{Path, Query as AxQuery, State}, response::{IntoResponse, Response}, routing::get, Json, Router};
use serde_json::{json, Value};

async fn run(st: &AppState, a: &Auth, q: &Query, name: &str) -> AppResult<(Vec<Value>, Value, &'static [&'static str])> {
    a.require("reports.view")?;
    let from = parse_date(q, "from")?;
    let to = parse_date(q, "to")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let out = match name {
        "sales" => {
            let group = if q.get("group").map(|g| g == "month").unwrap_or(false) { "month" } else { "day" };
            let rows: Vec<Value> = sqlx::query_scalar(&format!("WITH s AS (SELECT date_trunc('{group}', placed_at)::date AS period, 'online'::text AS channel, grand_total AS total, discount_total AS discount, tax_total AS tax, shipping_fee AS shipping FROM customer_orders WHERE status NOT IN ('cancelled') AND ($1::date IS NULL OR placed_at::date >= $1) AND ($2::date IS NULL OR placed_at::date <= $2) \
                UNION ALL SELECT date_trunc('{group}', created_at)::date, 'pos', grand_total, discount_total, tax_total, 0 FROM pos_sales WHERE status = 'completed' AND ($1::date IS NULL OR created_at::date >= $1) AND ($2::date IS NULL OR created_at::date <= $2)) \
                SELECT jsonb_build_object('period', period, 'online_orders', count(*) FILTER (WHERE channel = 'online'), 'pos_sales', count(*) FILTER (WHERE channel = 'pos'), 'online_total', coalesce(sum(total) FILTER (WHERE channel = 'online'),0), 'pos_total', coalesce(sum(total) FILTER (WHERE channel = 'pos'),0), 'discounts', coalesce(sum(discount),0), 'shipping', coalesce(sum(shipping),0), 'tax', coalesce(sum(tax),0), 'total', coalesce(sum(total),0)) FROM s GROUP BY period ORDER BY period")).bind(from).bind(to).fetch_all(&mut *tx).await?;
            let summary: Value = sqlx::query_scalar("SELECT jsonb_build_object('by_method', (SELECT coalesce(jsonb_object_agg(m, t), '{}') FROM (SELECT payment_method m, sum(grand_total) t FROM (SELECT payment_method, grand_total FROM customer_orders WHERE status <> 'cancelled' AND ($1::date IS NULL OR placed_at::date >= $1) AND ($2::date IS NULL OR placed_at::date <= $2) UNION ALL SELECT payment_method, grand_total FROM pos_sales WHERE status = 'completed' AND ($1::date IS NULL OR created_at::date >= $1) AND ($2::date IS NULL OR created_at::date <= $2)) z GROUP BY payment_method) y), 'top_products', (SELECT coalesce(jsonb_agg(x), '[]') FROM (SELECT i.product_name || ' / ' || i.variant_name AS product, sum(i.qty)::int AS qty, sum(i.line_total) AS revenue FROM customer_order_items i JOIN customer_orders o ON o.id = i.order_id WHERE o.status <> 'cancelled' AND ($1::date IS NULL OR o.placed_at::date >= $1) AND ($2::date IS NULL OR o.placed_at::date <= $2) GROUP BY 1 ORDER BY 3 DESC LIMIT 10) x))").bind(from).bind(to).fetch_one(&mut *tx).await?;
            let total: rust_decimal::Decimal = rows.iter().map(|r| crate::util::dec(&r["total"])).sum();
            (rows, json!({ "total": total, "details": summary }), &["period", "online_orders", "pos_sales", "online_total", "pos_total", "discounts", "shipping", "tax", "total"][..])
        }
        "pnl" => {
            a.require("accounting.view")?;
            let v: Value = sqlx::query_scalar(
                "SELECT jsonb_build_object( \
                  'revenue_net', (SELECT coalesce(sum(amount - tax_amount),0) FROM income_entries WHERE ($1::date IS NULL OR entry_date >= $1) AND ($2::date IS NULL OR entry_date <= $2)), \
                  'refunds_net', (SELECT coalesce(-sum(amount - tax_amount),0) FROM income_entries WHERE amount < 0 AND ($1::date IS NULL OR entry_date >= $1) AND ($2::date IS NULL OR entry_date <= $2)), \
                  'cogs_online', (SELECT coalesce(sum(si.qty * i.unit_cost),0) FROM shipment_items si JOIN shipments s ON s.id = si.shipment_id JOIN customer_order_items i ON i.id = si.order_item_id WHERE s.shipped_at IS NOT NULL AND ($1::date IS NULL OR s.shipped_at::date >= $1) AND ($2::date IS NULL OR s.shipped_at::date <= $2)), \
                  'cogs_pos', (SELECT coalesce(sum(i.qty * i.unit_cost),0) FROM pos_sale_items i JOIN pos_sales s ON s.id = i.sale_id WHERE s.status = 'completed' AND ($1::date IS NULL OR s.created_at::date >= $1) AND ($2::date IS NULL OR s.created_at::date <= $2)), \
                  'expenses_net', (SELECT coalesce(sum(amount - tax_amount),0) FROM expenses WHERE ($1::date IS NULL OR expense_date >= $1) AND ($2::date IS NULL OR expense_date <= $2)), \
                  'expenses_by_category', (SELECT coalesce(jsonb_agg(jsonb_build_object('category', category, 'amount', t)), '[]') FROM (SELECT category, sum(amount - tax_amount) t FROM expenses WHERE ($1::date IS NULL OR expense_date >= $1) AND ($2::date IS NULL OR expense_date <= $2) GROUP BY category ORDER BY 2 DESC) x))").bind(from).bind(to).fetch_one(&mut *tx).await?;
            let d = |k: &str| crate::util::dec(&v[k]);
            let cogs = d("cogs_online") + d("cogs_pos");
            let gross = d("revenue_net") - cogs;
            let net = gross - d("expenses_net");
            let rows = vec![json!({ "line": "Net revenue (after tax and refunds)", "amount": d("revenue_net") }), json!({ "line": "Cost of goods shipped or sold", "amount": -cogs }), json!({ "line": "Gross profit", "amount": gross }), json!({ "line": "Operating expenses (excluding tax)", "amount": -d("expenses_net") }), json!({ "line": "Net profit (realized)", "amount": net })];
            (rows, json!({ "gross_profit": gross, "net_profit": net, "cogs": cogs, "detail": v, "note": "Realized profit counts revenue actually received and cost of items shipped. Estimated profit on open orders is not included." }), &["line", "amount"][..])
        }
        "payables" => {
            let rows: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('supplier', sp.name, 'po_no', po.po_no, 'description', p.description, 'amount', p.amount, 'paid', p.amount_paid, 'balance', p.amount - p.amount_paid, 'due_date', p.due_date, 'status', p.status, 'overdue', p.status IN ('open','partial') AND p.due_date < current_date) FROM payables p JOIN supplier_profiles sp ON sp.id = p.supplier_id LEFT JOIN purchase_orders po ON po.id = p.po_id WHERE p.status <> 'void' AND ($1::date IS NULL OR p.created_at::date >= $1) AND ($2::date IS NULL OR p.created_at::date <= $2) ORDER BY sp.name, p.due_date").bind(from).bind(to).fetch_all(&mut *tx).await?;
            let owed: rust_decimal::Decimal = rows.iter().map(|r| crate::util::dec(&r["balance"])).sum();
            (rows, json!({ "total_owed": owed }), &["supplier", "po_no", "description", "amount", "paid", "balance", "due_date", "status", "overdue"][..])
        }
        "inventory" => {
            let rows: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('sku', v.sku, 'product', p.name || ' / ' || v.name, 'method', p.inventory_method, 'on_hand', coalesce((SELECT sum(on_hand) FROM inventory i WHERE i.variant_id = v.id),0), 'reserved', coalesce((SELECT sum(reserved) FROM inventory i WHERE i.variant_id = v.id),0), 'unit_cost', v.cost_price, 'value', v.cost_price * coalesce((SELECT sum(on_hand) FROM inventory i WHERE i.variant_id = v.id),0), 'received', coalesce((SELECT sum(qty_delta) FROM stock_movements m WHERE m.variant_id = v.id AND m.qty_delta > 0 AND ($1::date IS NULL OR m.created_at::date >= $1) AND ($2::date IS NULL OR m.created_at::date <= $2)),0), 'issued', coalesce((SELECT -sum(qty_delta) FROM stock_movements m WHERE m.variant_id = v.id AND m.qty_delta < 0 AND ($1::date IS NULL OR m.created_at::date >= $1) AND ($2::date IS NULL OR m.created_at::date <= $2)),0)) FROM product_variants v JOIN products p ON p.id = v.product_id AND p.tenant_id = v.tenant_id WHERE p.inventory_method = 'merchant' ORDER BY p.name, v.name").bind(from).bind(to).fetch_all(&mut *tx).await?;
            let val: rust_decimal::Decimal = rows.iter().map(|r| crate::util::dec(&r["value"])).sum();
            (rows, json!({ "stock_value_at_cost": val }), &["sku", "product", "on_hand", "reserved", "unit_cost", "value", "received", "issued"][..])
        }
        "tax" => {
            a.require("accounting.view")?;
            let rows: Vec<Value> = sqlx::query_scalar("WITH o AS (SELECT date_trunc('month', entry_date)::date m, sum(amount - tax_amount) sales_net, sum(tax_amount) output_tax FROM income_entries WHERE ($1::date IS NULL OR entry_date >= $1) AND ($2::date IS NULL OR entry_date <= $2) GROUP BY 1), e AS (SELECT date_trunc('month', expense_date)::date m, sum(tax_amount) input_tax FROM expenses WHERE ($1::date IS NULL OR expense_date >= $1) AND ($2::date IS NULL OR expense_date <= $2) GROUP BY 1) SELECT jsonb_build_object('month', coalesce(o.m, e.m), 'sales_net', coalesce(o.sales_net,0), 'output_tax', coalesce(o.output_tax,0), 'input_tax', coalesce(e.input_tax,0), 'net_tax', coalesce(o.output_tax,0) - coalesce(e.input_tax,0)) FROM o FULL JOIN e ON o.m = e.m ORDER BY 1 DESC").bind(from).bind(to).fetch_all(&mut *tx).await?;
            let net: rust_decimal::Decimal = rows.iter().map(|r| crate::util::dec(&r["net_tax"])).sum();
            (rows, json!({ "net_tax": net, "note": "Summary of recorded transactions only. TindaHUB does not file or pay taxes with any government agency." }), &["month", "sales_net", "output_tax", "input_tax", "net_tax"][..])
        }
        "suppliers" => {
            let rows: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('supplier', sp.name, 'purchase_orders', count(po.id), 'total_cost', coalesce(sum(po.total_cost),0), 'accepted', count(po.id) FILTER (WHERE po.status IN ('accepted','shipped','received','closed')), 'rejected', count(po.id) FILTER (WHERE po.status = 'rejected'), 'cancelled', count(po.id) FILTER (WHERE po.status = 'cancelled'), 'avg_days_to_ship', round(avg(extract(epoch FROM (po.shipped_at - po.sent_at)) / 86400)::numeric, 1), 'delivered_shipments', (SELECT count(*) FROM shipments s WHERE s.supplier_id = sp.id AND s.status = 'delivered'), 'avg_delivery_days', (SELECT round(avg(extract(epoch FROM (s.delivered_at - s.shipped_at)) / 86400)::numeric, 1) FROM shipments s WHERE s.supplier_id = sp.id AND s.delivered_at IS NOT NULL), 'outstanding', (SELECT coalesce(sum(amount - amount_paid),0) FROM payables p WHERE p.supplier_id = sp.id AND p.status IN ('open','partial'))) FROM merchant_suppliers ms JOIN supplier_profiles sp ON sp.id = ms.supplier_id LEFT JOIN purchase_orders po ON po.supplier_id = sp.id AND po.status <> 'draft' AND ($1::date IS NULL OR po.created_at::date >= $1) AND ($2::date IS NULL OR po.created_at::date <= $2) GROUP BY sp.id, sp.name ORDER BY sp.name").bind(from).bind(to).fetch_all(&mut *tx).await?;
            (rows, json!({}), &["supplier", "purchase_orders", "total_cost", "accepted", "rejected", "cancelled", "avg_days_to_ship", "delivered_shipments", "avg_delivery_days", "outstanding"][..])
        }
        _ => return Err(AppError::NotFound),
    };
    tx.commit().await?;
    Ok(out)
}

async fn report(State(st): State<AppState>, a: Auth, Path(name): Path<String>, AxQuery(q): AxQuery<Query>) -> AppResult<Response> {
    a.require_merchant()?;
    let (rows, summary, cols) = run(&st, &a, &q, &name).await?;
    if q.get("format").map(|f| f == "csv").unwrap_or(false) {
        return Ok(csv_response(&format!("{name}-report.csv"), cols, &rows));
    }
    Ok(Json(json!({ "report": name, "rows": rows, "summary": summary, "columns": cols })).into_response())
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/m/reports/{name}", get(report))
}
