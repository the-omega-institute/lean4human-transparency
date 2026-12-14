//! Lean4Human sends an ordered window of public problem IDs, never ledger leaves.
use super::{
    Collection, Sink, Source,
    lean4human::{problem_id, receipts},
    lean4human_policy as policy,
};
use anyhow::{Context, Result, bail, ensure};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::Value;
use tokio::{
    sync::{Notify, watch},
    time::{Duration, Instant, sleep, timeout},
};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{Message, protocol::WebSocketConfig},
};

const PATH: &str = "/api/v1/problems/receipts/live";

// verus-boundary 53c1bc3dc960f27d2559e1ee37e91741393e24dcd1cd552fd001f14911e5bcf1 Upgrade the configured HTTPS origin to WSS and bound the size and duration of transport reads.
pub(super) async fn socket(
    base: &reqwest::Url,
    path: &str,
    updates: &watch::Sender<Value>,
) -> Result<()> {
    let mut url = base.join(path)?;
    ensure!(
        base.scheme() == "https" && url.origin() == base.origin(),
        "WSS requires the configured HTTPS origin"
    );
    url.set_scheme("wss")
        .map_err(|_| anyhow::anyhow!("invalid WSS URL"))?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(32768))
        .max_frame_size(Some(32768));
    let (mut ws, _) = timeout(
        Duration::from_secs(10),
        connect_async_with_config(url.as_str(), Some(config), true),
    )
    .await??;
    let mut first = true;
    loop {
        let limit = if first { 10 } else { 75 };
        let msg = timeout(Duration::from_secs(limit), ws.next())
            .await?
            .context("receipt stream ended")??;
        match msg {
            Message::Text(text) => {
                let value: Value = serde_json::from_str(&text)?;
                first = false;
                updates.send_replace(value);
            }
            Message::Ping(_) => timeout(Duration::from_secs(5), ws.flush()).await??,
            Message::Pong(_) => (),
            _ => bail!("receipt stream closed or sent non-text data"),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    epoch: String,
    sequence: u64,
    problem_ids: Vec<String>,
}

// verus-boundary 884cfcb45fc117473baa1233946a7ab09850231c5003a9f0026a1e845b912260 Decode the public UUID and problem identifiers before applying window to the bounded JSON message.
fn decode(value: Value) -> Result<Window> {
    let frame: Window = serde_json::from_value(value)?;
    let epoch = frame.epoch.as_bytes();
    let valid = epoch.len() == 36
        && epoch.iter().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            14 => *b == b'4',
            19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
            _ => b.is_ascii_hexdigit() && !b.is_ascii_uppercase(),
        });
    ensure!(
        policy::window(
            frame.sequence,
            frame.problem_ids.len() as u64,
            valid,
            frame.problem_ids.iter().all(|id| problem_id(id))
        ),
        "invalid public receipt window"
    );
    Ok(frame)
}

// verus-boundary 4a152b0fb82f22d8922c96693e2982a866eb8693c604f38c0e064ea886b067f5 Reconnect the read-only subscription with a bounded Tokio backoff on transport failure.
async fn receive(source: &dyn Source, updates: &watch::Sender<Value>) {
    let mut delay = 1;
    loop {
        let start = Instant::now();
        if let Err(error) = source.subscribe(PATH, updates).await {
            eprintln!("receipt stream disconnected: {error:#}");
        }
        if start.elapsed() >= Duration::from_secs(60) {
            delay = 1
        }
        sleep(Duration::from_secs(delay)).await;
        delay = (delay * 2).min(30);
    }
}

// verus-boundary ebce9435648ce548bac7f4def6dbd2d6a97679d18a0d60e5be438d5bbde2494c Apply missing to the watch window and acknowledge contiguous successful public detail reads.
async fn consume(
    source: &dyn Source,
    sink: Sink<'_>,
    mut updates: watch::Receiver<Value>,
    reconcile: &Notify,
    completed: &Notify,
) -> Result<()> {
    let mut cursor: Option<(String, u64)> = None;
    let mut backoff = 1;
    loop {
        updates.changed().await?;
        let value = updates.borrow_and_update().clone();
        let frame = match decode(value) {
            Ok(frame) => frame,
            Err(error) => {
                eprintln!("receipt stream unavailable: {error:#}");
                continue;
            }
        };
        let count = frame.problem_ids.len();
        let remaining = cursor.as_ref().and_then(|(epoch, seen)| {
            policy::missing(*epoch == frame.epoch, *seen, frame.sequence, count as u64)
        });
        let Some(n) = remaining else {
            // Start the sweep AFTER establishing the watermark. New events during
            // the scan continue through this connection, including on restart.
            println!(
                "{}",
                serde_json::json!({"subscribed":PATH,"epoch":frame.epoch,"sequence":frame.sequence,"reconcile":true})
            );
            cursor = Some((frame.epoch, frame.sequence));
            reconcile.notify_one();
            continue;
        };
        let mut failed = false;
        let mut position = frame.sequence - n;
        // One complete detail read covers adjacent notifications for the same problem.
        for group in frame.problem_ids[count - n as usize..].chunk_by(|a, b| a == b) {
            let id = &group[0];
            position += group.len() as u64;
            match receipts(source, &sink, id).await {
                Ok(()) => {
                    if !failed {
                        cursor = Some((frame.epoch.clone(), position));
                    }
                    completed.notify_one();
                }
                Err(error) => {
                    eprintln!("receipt read failed for {id}: {error:#}");
                    failed = true;
                }
            }
        }
        if failed {
            // Keep the last contiguous cursor. A later window can coalesce this
            // retry, but a failure never requires another upstream publication.
            sleep(Duration::from_secs(backoff)).await;
            backoff = (backoff * 2).min(30);
            updates.mark_changed();
        } else {
            backoff = 1;
        }
    }
}

// verus-boundary 6bc1bf23f0bcb7954659cb592dedc07c269f15957c25b5ecde2c1d33149eacfb Drive the watch producer and consumer together for the lifetime of this plugin.
pub(super) fn follow<'a>(
    source: &'a dyn Source,
    sink: Sink<'a>,
    reconcile: &'a Notify,
    completed: &'a Notify,
) -> Collection<'a> {
    Box::pin(async move {
        let (tx, rx) = watch::channel(Value::Null);
        tokio::select! {
            _=receive(source,&tx)=>unreachable!(),
            result=consume(source,sink,rx,reconcile,completed)=>result,
        }
    })
}
