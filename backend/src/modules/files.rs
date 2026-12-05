use crate::{audit, auth::Auth, db, error::*, state::AppState};
use axum::{extract::{Multipart, Path, State}, http::{header, StatusCode}, response::{IntoResponse, Response}, routing::{get, post}, Json, Router};
use serde_json::{json, Value};
use uuid::Uuid;

fn sniff(b: &[u8]) -> Option<(&'static str, &'static str)> {
    if b.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) { Some(("png", "image/png")) }
    else if b.starts_with(&[0xFF, 0xD8, 0xFF]) { Some(("jpg", "image/jpeg")) }
    else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") { Some(("gif", "image/gif")) }
    else if b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" { Some(("webp", "image/webp")) }
    else { None }
}

async fn upload(State(st): State<AppState>, a: Auth, mut mp: Multipart) -> AppResult<(StatusCode, Json<Value>)> {
    let allowed = (a.user.role == "merchant_owner" || a.user.role == "staff") && (a.can("products.edit") || a.can("settings.edit") || a.can("products.create")) || a.user.role == "supplier";
    if !allowed { return Err(forbidden("You are not allowed to upload files")); }
    let field = mp.next_field().await.map_err(|_| bad("Invalid upload"))?.ok_or_else(|| bad("No file was sent"))?;
    let data = field.bytes().await.map_err(|_| bad("The file is too large or unreadable"))?;
    if data.is_empty() || data.len() > 2 * 1024 * 1024 { return Err(invalid("Images must be between 1 byte and 2 MB")); }
    let (ext, _) = sniff(&data).ok_or_else(|| invalid("Only PNG, JPEG, GIF, or WebP images are allowed"))?;
    let name = format!("{}.{}", Uuid::new_v4(), ext);
    tokio::fs::create_dir_all(&st.cfg.upload_dir).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    tokio::fs::write(std::path::Path::new(&st.cfg.upload_dir).join(&name), &data).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut tx = db::begin(&st.pool, &a.db_ctx()).await?;
    audit::log(&mut tx, &a, "file.uploaded", "file", Some(&name), json!({ "bytes": data.len() })).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "url": format!("/api/v1/files/{name}") }))))
}

async fn serve(State(st): State<AppState>, Path(name): Path<String>) -> AppResult<Response> {
    let valid = name.len() == 40 && name.chars().enumerate().all(|(i, c)| match i { 8 | 13 | 18 | 23 => c == '-', 36 => c == '.', 37..=39 => c.is_ascii_lowercase(), _ => c.is_ascii_hexdigit() && !c.is_ascii_uppercase() })
        || (name.len() == 41 && name.ends_with(".webp") && name[..36].chars().all(|c| c.is_ascii_hexdigit() || c == '-'));
    if !valid { return Err(AppError::NotFound); }
    let data = tokio::fs::read(std::path::Path::new(&st.cfg.upload_dir).join(&name)).await.map_err(|_| AppError::NotFound)?;
    let (_, mime) = sniff(&data).ok_or(AppError::NotFound)?;
    Ok(([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "public, max-age=86400"), (header::CONTENT_DISPOSITION, "inline")], data).into_response())
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/uploads", post(upload)).route("/files/{name}", get(serve))
}
