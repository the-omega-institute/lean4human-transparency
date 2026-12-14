use crate::{ledger::Ledger, merkle::Checkpoint, policy};
use axum::{
    Json, Router,
    extract::{
        Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::{
    sync::watch,
    time::{Duration, interval, timeout},
};

pub type Shared = Arc<Mutex<Ledger>>;

#[derive(Clone)]
struct Updates {
    checkpoints: watch::Receiver<Checkpoint>,
    anchors: watch::Receiver<Option<Value>>,
}

impl Updates {
    // verus-boundary 01432fa3a57fea4fda3431d0cc2e23364b5b8f16b9d21ba0edac5937cdafacf8 Clone the two watch values before encoding a public JSON text frame.
    fn snapshot(&mut self) -> Message {
        // Read the receipt first so a concurrent append cannot put it ahead of the checkpoint.
        let anchor = self.anchors.borrow_and_update().clone();
        let checkpoint = self.checkpoints.borrow_and_update().clone();
        Message::text(json!({"checkpoint":checkpoint,"anchor":anchor}).to_string())
    }

    // verus-boundary af0bdc880da15e527ca00d1992c5dc531cbd64ca66df7babff66bef7846a81ae Handle Axum control frames, timer deadlines and watch changes without holding a database guard across a write.
    async fn stream(mut self, mut socket: WebSocket) {
        let mut heartbeat = interval(Duration::from_secs(25));
        heartbeat.tick().await;
        let mut awaiting_pong = false;
        let mut outgoing = self.snapshot();
        loop {
            if !matches!(
                timeout(Duration::from_secs(10), socket.send(outgoing)).await,
                Ok(Ok(()))
            ) {
                return;
            }
            outgoing = loop {
                tokio::select! {
                    changed = self.checkpoints.changed() => {
                        if changed.is_err() { return; }
                        break self.snapshot();
                    }
                    changed = self.anchors.changed() => {
                        if changed.is_err() { return; }
                        break self.snapshot();
                    }
                    _ = heartbeat.tick() => {
                        if awaiting_pong { return; }
                        awaiting_pong = true;
                        break Message::Ping(Default::default());
                    }
                    incoming = socket.recv() => match incoming {
                        Some(Ok(Message::Pong(_))) => awaiting_pong = false,
                        Some(Ok(Message::Ping(_))) => (),
                        _ => return,
                    }
                }
            };
        }
    }
}

// verus-boundary 36acdc891d26f4ee62be66efa895314f09864379c22c5bfe753b1cb5d92bcafc Register a read-only Axum upgrade with bounded input frames.
pub fn live(
    checkpoints: watch::Receiver<Checkpoint>,
    anchors: watch::Receiver<Option<Value>>,
) -> Router {
    let updates = Updates {
        checkpoints,
        anchors,
    };
    Router::new().route(
        "/v1/ws",
        get(move |ws: WebSocketUpgrade| async move {
            ws.read_buffer_size(4096)
                .write_buffer_size(1024)
                .max_message_size(1024)
                .max_frame_size(1024)
                .on_upgrade(move |socket| updates.stream(socket))
        }),
    )
}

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

// verus-boundary 305bc6ddfb623fc1a4f6d82c5fdbe200e957f916cd178e0f36f4d1d4f3e1164c Decode HTTP requests, apply asset and asset_byte before filesystem IO, and validate SQLite page bounds.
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
        "/" if html => Some(("index.html", "text/html; charset=utf-8", "no-cache")),
        "/explorer" | "/explorer/" => Some(("index.html", "text/html; charset=utf-8", "no-cache")),
        _ if path.starts_with("/assets/") => {
            let file = &path[1..];
            let (stem, ext) = file["assets/".len()..]
                .rsplit_once('.')
                .ok_or(StatusCode::NOT_FOUND)?;
            // Vite's eight-byte URL-safe digest can itself contain hyphens.
            if !policy::asset(
                stem.len(),
                stem.bytes().rev().nth(8) == Some(b'-'),
                stem.bytes().all(policy::asset_byte),
                ext == "js",
                ext == "css",
            ) {
                return Err(StatusCode::NOT_FOUND);
            }
            let mime = if ext == "js" {
                "text/javascript; charset=utf-8"
            } else {
                "text/css; charset=utf-8"
            };
            Some((file, mime, "public, max-age=31536000, immutable"))
        }
        _ => None,
    };
    if let Some((file, mime, cache)) = file {
        let root = tokio::fs::canonicalize(&dist)
            .await
            .map_err(|_| StatusCode::NOT_FOUND)?;
        let target = root.join(file);
        let resolved = tokio::fs::canonicalize(&target)
            .await
            .map_err(|_| StatusCode::NOT_FOUND)?;
        if resolved != target {
            return Err(StatusCode::NOT_FOUND);
        }
        let bytes = tokio::fs::read(resolved)
            .await
            .map_err(|_| StatusCode::NOT_FOUND)?;
        return Ok((
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, cache),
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
