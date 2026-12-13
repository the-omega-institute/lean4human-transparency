use crate::{ledger::Ledger, policy};
use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use serde_json::json;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

pub type Shared = Arc<Mutex<Ledger>>;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    q: Option<String>,
    before: Option<u64>,
    start: Option<u64>,
    limit: Option<u64>,
}

// verus-boundary e5e552263bde8460afe74a7253f6e1ad42cd371b0b75805ba0ea9af658e962f3 Parse a URL segment and check its canonical decimal rendering through route_number.
fn number(text: &str) -> Option<u64> {
    text.parse::<u64>()
        .ok()
        .filter(|n| policy::route_number(*n, n.to_string() == text))
}

// verus-boundary 0d9515a809db483858e80c8c2021d7a27a7fbeb4184efb0f7df8ff3998e9fe8b Decode Axum queries and Accept headers, apply verified bounds and return SQLite results or web assets.
async fn handle(
    State((log, dist)): State<(Shared, PathBuf)>,
    uri: Uri,
    headers: HeaderMap,
    Query(page): Query<Page>,
) -> Result<Response, StatusCode> {
    let path = uri.path();
    let html = headers
        .get(header::ACCEPT)
        .and_then(|s| s.to_str().ok())
        .is_some_and(|s| {
            s.split(',').any(|mime| {
                let mut parts = mime.split(';');
                parts
                    .next()
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("text/html"))
                    && !parts.any(|p| {
                        p.trim()
                            .strip_prefix("q=")
                            .is_some_and(|q| q.parse::<f32>() == Ok(0.0))
                    })
            })
        });
    let file = match path {
        "/" if html => Some(("index.html", "text/html; charset=utf-8")),
        "/explorer" | "/explorer/" => Some(("index.html", "text/html; charset=utf-8")),
        "/assets/style.css" => Some(("assets/style.css", "text/css; charset=utf-8")),
        "/assets/log_web.js" => Some(("assets/log_web.js", "text/javascript; charset=utf-8")),
        "/assets/log_web_bg.wasm" => Some(("assets/log_web_bg.wasm", "application/wasm")),
        _ => None,
    };
    if let Some((file, mime)) = file {
        let bytes = tokio::fs::read(dist.join(file))
            .await
            .map_err(|_| StatusCode::NOT_FOUND)?;
        return Ok((
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "no-cache"),
                (header::VARY, "Accept"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            bytes,
        )
            .into_response());
    }
    let log = log.lock().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let latest = log
        .checkpoint(None)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let result = match path {
        "/healthz" => json!({"ready":true}),

        "/" | "/v1/checkpoint" => json!(latest),
        "/v1/entries" => {
            if page.start.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let q = page.q.unwrap_or_default();
            let before = page.before.unwrap_or(latest.size);
            let limit = page.limit.unwrap_or(20);
            if !policy::page(limit, q.encode_utf16().count(), q.contains('\0'), before) {
                return Err(StatusCode::BAD_REQUEST);
            }
            log.entries(before, limit, &q)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        }
        _ => {
            let parts = path.split('/').collect::<Vec<_>>();
            let parse = |n: &str| number(n).ok_or(StatusCode::NOT_FOUND);
            match parts.as_slice() {
                ["", "v1", "snapshot", n] => {
                    let size = parse(n)?;
                    let start = page.start.unwrap_or(0);
                    let limit = page.limit.unwrap_or(100);
                    if page.q.is_some()
                        || page.before.is_some()
                        || !policy::snapshot(start, size, latest.size, limit)
                    {
                        return Err(StatusCode::BAD_REQUEST);
                    }
                    log.snapshot(size, start, limit)
                        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                }
                ["", "v1", "checkpoint", n] => json!(
                    log.checkpoint(Some(parse(n)?))
                        .map_err(|_| StatusCode::NOT_FOUND)?
                ),
                ["", "v1", "inclusion", i, n] => json!(
                    log.inclusion(parse(i)?, parse(n)?)
                        .map_err(|_| StatusCode::NOT_FOUND)?
                ),
                ["", "v1", "consistency", a, b] => json!(
                    log.consistency(parse(a)?, parse(b)?)
                        .map_err(|_| StatusCode::NOT_FOUND)?
                ),
                _ => return Err(StatusCode::NOT_FOUND),
            }
        }
    };
    Ok((
        [
            (header::VARY, "Accept"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Json(result),
    )
        .into_response())
}

// verus-boundary 331bda8521ff124a7cf1b25fece504141603e12357e0d6dc068154a509e5b29e Attach the read-only Axum service to the shared ledger and static file directory.
pub fn router(log: Shared, dist: PathBuf) -> Router {
    Router::new().fallback_service(get(handle).with_state((log, dist)))
}
