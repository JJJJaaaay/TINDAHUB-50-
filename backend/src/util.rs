use crate::error::{invalid, AppResult};
use axum::{http::header, response::{IntoResponse, Response}};
use serde_json::Value;
use std::collections::HashMap;

pub type Query = HashMap<String, String>;

pub fn page_params(q: &Query) -> (i64, i64) {
    let page = q.get("page").and_then(|v| v.parse::<i64>().ok()).unwrap_or(1).clamp(1, 100_000);
    let per = q.get("per_page").and_then(|v| v.parse::<i64>().ok()).unwrap_or(25).clamp(1, 200);
    (page, per)
}

pub fn esc_like(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

pub fn parse_date(q: &Query, key: &str) -> AppResult<Option<chrono::NaiveDate>> {
    match q.get(key).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some(v) => chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d").map(Some).map_err(|_| invalid(format!("{key} must be YYYY-MM-DD"))),
    }
}

fn csv_cell(v: &Value) -> String {
    let s = match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    let s = if s.starts_with(['=', '+', '-', '@']) { format!("'{s}") } else { s };
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

pub fn csv_response(filename: &str, columns: &[&str], rows: &[Value]) -> Response {
    let mut out = columns.join(",");
    out.push('\n');
    for r in rows {
        let line: Vec<String> = columns.iter().map(|c| csv_cell(r.get(*c).unwrap_or(&Value::Null))).collect();
        out.push_str(&line.join(","));
        out.push('\n');
    }
    ([(header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{filename}\""))], out).into_response()
}

pub fn dec(v: &Value) -> rust_decimal::Decimal {
    match v {
        Value::Number(n) => n.to_string().parse().unwrap_or_default(),
        Value::String(s) => s.parse().unwrap_or_default(),
        _ => rust_decimal::Decimal::ZERO,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn csv_cells_are_protected_from_formula_injection() {
        assert_eq!(csv_cell(&json!("=SUM(A1)")), "'=SUM(A1)");
        assert_eq!(csv_cell(&json!("a,b")), "\"a,b\"");
        assert_eq!(csv_cell(&json!(null)), "");
    }

    #[test]
    fn like_escaping_and_decimals() {
        assert_eq!(esc_like("50%_off"), "50\\%\\_off");
        assert_eq!(dec(&json!(450.5)).to_string(), "450.5");
        assert_eq!(dec(&json!("12.30")).to_string(), "12.30");
    }
}
