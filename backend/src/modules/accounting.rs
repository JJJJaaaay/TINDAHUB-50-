use super::{common::*, orders::mark_paid};
use crate::{audit, auth::Auth, db, error::*, state::AppState, util::*};
use axum::{extract::{Path, Query as AxQuery, State}, http::StatusCode, routing::{get, post}, Json, Router};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

async fn payables_list(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("accounting.view")?;
    let (page, per) = page_params(&q);
    let status = q.get("status").cloned().filter(|s| !s.is_empty());
    let supplier: Option<Uuid> = q.get("supplier_id").and_then(|v| v.parse().ok());
    let filt = "($1::text IS NULL OR p.status = $1) AND ($2::uuid IS NULL OR p.supplier_id = $2)";
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM payables p WHERE {filt}")).bind(&status).bind(supplier).fetch_one(&mut *tx).await?;
    let rows: Vec<Value> = sqlx::query_scalar(&format!("SELECT to_jsonb(p) || jsonb_build_object('supplier', sp.name, 'po_no', po.po_no, 'balance', p.amount - p.amount_paid, 'overdue', p.status IN ('open','partial') AND p.due_date < current_date) FROM payables p JOIN supplier_profiles sp ON sp.id = p.supplier_id LEFT JOIN purchase_orders po ON po.id = p.po_id WHERE {filt} ORDER BY p.due_date NULLS LAST, p.created_at DESC LIMIT $3 OFFSET $4")).bind(&status).bind(supplier).bind(per).bind((page - 1) * per).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows, "page": page, "per_page": per, "total": total })))
}

async fn supplier_payables(State(st): State<AppState>, a: Auth) -> AppResult<Json<Value>> {
    a.require("accounting.view")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('supplier_id', sp.id, 'supplier', sp.name, 'billed', coalesce(sum(p.amount) FILTER (WHERE p.status <> 'void'),0), 'paid', coalesce(sum(p.amount_paid) FILTER (WHERE p.status <> 'void'),0), 'owed', coalesce(sum(p.amount - p.amount_paid) FILTER (WHERE p.status IN ('open','partial')),0), 'overdue', coalesce(sum(p.amount - p.amount_paid) FILTER (WHERE p.status IN ('open','partial') AND p.due_date < current_date),0)) FROM merchant_suppliers ms JOIN supplier_profiles sp ON sp.id = ms.supplier_id LEFT JOIN payables p ON p.supplier_id = sp.id GROUP BY sp.id, sp.name ORDER BY sp.name").fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "data": rows })))
}

#[derive(Deserialize)]
struct NewPayable { supplier_id: Uuid, amount: Decimal, description: Option<String>, due_date: Option<chrono::NaiveDate> }

async fn payable_create(State(st): State<AppState>, a: Auth, Json(b): Json<NewPayable>) -> AppResult<(StatusCode, Json<Value>)> {
    a.require("accounting.create")?;
    if b.amount <= Decimal::ZERO { return Err(invalid("Amount must be greater than zero")); }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar("INSERT INTO payables (supplier_id, description, amount, due_date) VALUES ($1,$2,$3,$4) RETURNING to_jsonb(payables)").bind(b.supplier_id).bind(&b.description).bind(b.amount).bind(b.due_date).fetch_one(&mut *tx).await?;
    audit::log(&mut tx, &a, "payable.create", "payable", v["id"].as_str(), json!({ "amount": b.amount })).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(v)))
}

#[derive(Deserialize)]
struct PayReq { amount: Decimal, method: Option<String>, reference: Option<String>, paid_at: Option<chrono::NaiveDate> }

async fn payable_pay(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<PayReq>) -> AppResult<Json<Value>> {
    a.require("accounting.process")?;
    let tenant = a.tenant_id()?;
    if b.amount <= Decimal::ZERO { return Err(invalid("Amount must be greater than zero")); }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (supplier, amount, paid, status): (Uuid, Decimal, Decimal, String) = sqlx::query_as("SELECT supplier_id, amount, amount_paid, status FROM payables WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if matches!(status.as_str(), "paid" | "void") { return Err(conflict("This payable is already settled")); }
    if paid + b.amount > amount { return Err(conflict("Payment is more than the balance owed")); }
    let new_paid = paid + b.amount;
    sqlx::query("INSERT INTO payable_payments (payable_id, supplier_id, amount, method, reference, paid_at, recorded_by) VALUES ($1,$2,$3,coalesce($4,'bank_transfer'),$5,coalesce($6,current_date),$7)").bind(id).bind(supplier).bind(b.amount).bind(&b.method).bind(&b.reference).bind(b.paid_at).bind(a.user.id).execute(&mut *tx).await?;
    sqlx::query("UPDATE payables SET amount_paid = $2, status = CASE WHEN $2 = amount THEN 'paid' ELSE 'partial' END WHERE id = $1").bind(id).bind(new_paid).execute(&mut *tx).await?;
    let supplier_user: Option<Uuid> = sqlx::query_scalar("SELECT user_id FROM supplier_profiles WHERE id = $1").bind(supplier).fetch_one(&mut *tx).await?;
    if let Some(u) = supplier_user { notify_user(&mut tx, u, Some(tenant), "payout", "Payment sent to you", &b.amount.to_string(), "/supplier/payouts").await?; }
    audit::log(&mut tx, &a, "payable.paid", "payable", Some(&id.to_string()), json!({ "amount": b.amount, "reference": b.reference })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "amount_paid": new_paid, "status": if new_paid == amount { "paid" } else { "partial" } })))
}

async fn receivable_pay(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>, Json(b): Json<PayReq>) -> AppResult<Json<Value>> {
    a.require("accounting.process")?;
    let tenant = a.tenant_id()?;
    if b.amount <= Decimal::ZERO { return Err(invalid("Amount must be greater than zero")); }
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (order, amount, paid, status, desc): (Option<Uuid>, Decimal, Decimal, String, Option<String>) = sqlx::query_as("SELECT order_id, amount, amount_paid, status, description FROM receivables WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if matches!(status.as_str(), "paid" | "void") { return Err(conflict("This receivable is already settled")); }
    if paid + b.amount > amount { return Err(conflict("Payment is more than the balance due")); }
    let new_paid = paid + b.amount;
    if let (Some(o), true) = (order, new_paid == amount) {
        let pay: Option<Uuid> = sqlx::query_scalar("SELECT id FROM payments WHERE order_id = $1 AND status = 'pending' AND provider = 'manual' LIMIT 1").bind(o).fetch_optional(&mut *tx).await?;
        if let Some(p) = pay { mark_paid(&mut tx, p, b.reference.as_deref(), Some(a.user.id), tenant).await?; }
    } else if order.is_none() {
        add_income(&mut tx, "manual", id, &desc.unwrap_or_else(|| "Receivable collected".into()), b.amount, Decimal::ZERO, Some(a.user.id)).await?;
    }
    sqlx::query("UPDATE receivables SET amount_paid = $2, status = CASE WHEN $2 = amount THEN 'paid' ELSE 'partial' END WHERE id = $1").bind(id).bind(new_paid).execute(&mut *tx).await?;
    audit::log(&mut tx, &a, "receivable.paid", "receivable", Some(&id.to_string()), json!({ "amount": b.amount })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "amount_paid": new_paid })))
}

async fn income_summary(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("accounting.view")?;
    let from = parse_date(&q, "from")?;
    let to = parse_date(&q, "to")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar("SELECT jsonb_build_object('by_source', (SELECT coalesce(jsonb_agg(jsonb_build_object('source', source, 'gross', g, 'tax', t, 'net', g - t)), '[]') FROM (SELECT source, sum(amount) g, sum(tax_amount) t FROM income_entries WHERE ($1::date IS NULL OR entry_date >= $1) AND ($2::date IS NULL OR entry_date <= $2) GROUP BY source) x), 'total_gross', (SELECT coalesce(sum(amount),0) FROM income_entries WHERE ($1::date IS NULL OR entry_date >= $1) AND ($2::date IS NULL OR entry_date <= $2)), 'total_tax', (SELECT coalesce(sum(tax_amount),0) FROM income_entries WHERE ($1::date IS NULL OR entry_date >= $1) AND ($2::date IS NULL OR entry_date <= $2)))").bind(from).bind(to).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct BankLine { txn_date: chrono::NaiveDate, description: String, amount: Decimal, reference: Option<String> }
#[derive(Deserialize)]
struct BankImport { bank_account: Option<String>, lines: Vec<BankLine> }

async fn bank_import(State(st): State<AppState>, a: Auth, Json(b): Json<BankImport>) -> AppResult<Json<Value>> {
    a.require("accounting.create")?;
    if b.lines.is_empty() || b.lines.len() > 500 { return Err(invalid("Import between 1 and 500 lines")); }
    let account = b.bank_account.unwrap_or_else(|| "Main".into());
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    for l in &b.lines {
        if l.amount.is_zero() || l.description.trim().is_empty() { return Err(invalid("Each line needs a description and a non-zero amount")); }
        sqlx::query("INSERT INTO bank_statement_lines (bank_account, txn_date, description, amount, reference) VALUES ($1,$2,$3,$4,$5)").bind(&account).bind(l.txn_date).bind(l.description.trim()).bind(l.amount).bind(&l.reference).execute(&mut *tx).await?;
    }
    audit::log(&mut tx, &a, "bank.import", "bank_statement", None, json!({ "lines": b.lines.len(), "account": account })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "imported": b.lines.len() })))
}

async fn bank_suggestions(State(st): State<AppState>, a: Auth, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    a.require("accounting.view")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (date, amount): (chrono::NaiveDate, Decimal) = sqlx::query_as("SELECT txn_date, amount FROM bank_statement_lines WHERE id = $1").bind(id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    let rows: Vec<Value> = if amount > Decimal::ZERO {
        sqlx::query_scalar("SELECT jsonb_build_object('type', 'income', 'id', i.id, 'description', i.description, 'amount', i.amount, 'date', i.entry_date) FROM income_entries i WHERE i.amount = $1 AND abs(i.entry_date - $2::date) <= 10 AND NOT EXISTS (SELECT 1 FROM bank_statement_lines b WHERE b.matched_type = 'income' AND b.matched_id = i.id) ORDER BY abs(i.entry_date - $2::date) LIMIT 10").bind(amount).bind(date).fetch_all(&mut *tx).await?
    } else {
        sqlx::query_scalar("SELECT x FROM (SELECT jsonb_build_object('type', 'expense', 'id', e.id, 'description', e.description, 'amount', e.amount, 'date', e.expense_date) x, abs(e.expense_date - $2::date) d FROM expenses e WHERE e.amount = -$1 AND abs(e.expense_date - $2::date) <= 10 AND NOT EXISTS (SELECT 1 FROM bank_statement_lines b WHERE b.matched_type = 'expense' AND b.matched_id = e.id) UNION ALL SELECT jsonb_build_object('type', 'payable_payment', 'id', p.id, 'description', 'Supplier payment ' || coalesce(p.reference, ''), 'amount', p.amount, 'date', p.paid_at), abs(p.paid_at - $2::date) FROM payable_payments p WHERE p.amount = -$1 AND abs(p.paid_at - $2::date) <= 10 AND NOT EXISTS (SELECT 1 FROM bank_statement_lines b WHERE b.matched_type = 'payable_payment' AND b.matched_id = p.id)) s ORDER BY d LIMIT 10").bind(amount).bind(date).fetch_all(&mut *tx).await?
    };
    tx.commit().await?;
    Ok(Json(json!({ "data": rows })))
}

#[derive(Deserialize)]
struct MatchReq { r#type: String, id: Uuid }

async fn bank_match(State(st): State<AppState>, a: Auth, Path(line): Path<Uuid>, Json(b): Json<MatchReq>) -> AppResult<Json<Value>> {
    a.require("accounting.process")?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let (status, amount): (String, Decimal) = sqlx::query_as("SELECT status, amount FROM bank_statement_lines WHERE id = $1 FOR UPDATE").bind(line).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;
    if status != "unmatched" { return Err(conflict("This line is already handled")); }
    let book: Option<Decimal> = match b.r#type.as_str() {
        "income" => sqlx::query_scalar("SELECT amount FROM income_entries WHERE id = $1").bind(b.id).fetch_optional(&mut *tx).await?,
        "expense" => sqlx::query_scalar("SELECT -amount FROM expenses WHERE id = $1").bind(b.id).fetch_optional(&mut *tx).await?,
        "payable_payment" => sqlx::query_scalar("SELECT -amount FROM payable_payments WHERE id = $1").bind(b.id).fetch_optional(&mut *tx).await?,
        _ => return Err(invalid("type must be income, expense, or payable_payment")),
    };
    let book = book.ok_or_else(|| invalid("Unknown record"))?;
    if book != amount { return Err(conflict(format!("Amounts differ: bank {amount}, books {book}"))); }
    if sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM bank_statement_lines WHERE matched_type = $1 AND matched_id = $2)").bind(&b.r#type).bind(b.id).fetch_one(&mut *tx).await? { return Err(conflict("That record is already matched to another bank line")); }
    sqlx::query("UPDATE bank_statement_lines SET status = 'matched', matched_type = $2, matched_id = $3 WHERE id = $1").bind(line).bind(&b.r#type).bind(b.id).execute(&mut *tx).await?;
    audit::log(&mut tx, &a, "bank.matched", "bank_statement_line", Some(&line.to_string()), json!({ "type": b.r#type, "record": b.id })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

async fn bank_set(State(st): State<AppState>, a: Auth, Path((line, action)): Path<(Uuid, String)>) -> AppResult<Json<Value>> {
    a.require("accounting.process")?;
    let (from, to) = match action.as_str() { "ignore" => ("unmatched", "ignored"), "unmatch" => ("matched", "unmatched"), "restore" => ("ignored", "unmatched"), _ => return Err(AppError::NotFound) };
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let n = sqlx::query("UPDATE bank_statement_lines SET status = $3, matched_type = NULL, matched_id = NULL WHERE id = $1 AND status = $2").bind(line).bind(from).bind(to).execute(&mut *tx).await?.rows_affected();
    if n == 0 { return Err(conflict("The line is not in the right state for that action")); }
    audit::log(&mut tx, &a, &format!("bank.{action}"), "bank_statement_line", Some(&line.to_string()), json!({})).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

async fn bank_summary(State(st): State<AppState>, a: Auth, AxQuery(q): AxQuery<Query>) -> AppResult<Json<Value>> {
    a.require("accounting.view")?;
    let account = q.get("bank_account").cloned().filter(|s| !s.is_empty());
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    let v: Value = sqlx::query_scalar("SELECT jsonb_build_object('lines', count(*), 'matched', count(*) FILTER (WHERE status = 'matched'), 'unmatched', count(*) FILTER (WHERE status = 'unmatched'), 'ignored', count(*) FILTER (WHERE status = 'ignored'), 'bank_total', coalesce(sum(amount),0), 'matched_total', coalesce(sum(amount) FILTER (WHERE status = 'matched'),0), 'unmatched_total', coalesce(sum(amount) FILTER (WHERE status = 'unmatched'),0)) FROM bank_statement_lines WHERE $1::text IS NULL OR bank_account = $1").bind(&account).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(v))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/m/accounting/payables", get(payables_list).post(payable_create))
        .route("/m/accounting/payables/{id}/pay", post(payable_pay))
        .route("/m/accounting/supplier-payables", get(supplier_payables))
        .route("/m/accounting/receivables/{id}/pay", post(receivable_pay))
        .route("/m/accounting/income-summary", get(income_summary))
        .route("/m/bank/import", post(bank_import))
        .route("/m/bank/summary", get(bank_summary))
        .route("/m/bank/lines/{id}/suggestions", get(bank_suggestions))
        .route("/m/bank/lines/{id}/match", post(bank_match))
        .route("/m/bank/lines/{id}/{action}", post(bank_set))
}
