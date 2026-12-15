use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{Notify, mpsc},
    time::timeout,
};
use transparency::{
    ledger::Ledger,
    plugins::{self, Collection, PageFuture, Source, SourceUpdate},
};

const EPOCH: &str = "43198c70-51fc-4a31-b348-7dbe2fe0ad4a";

fn frame(sequence: u64, ids: &[&str]) -> Value {
    json!({"epoch":EPOCH,"sequence":sequence,"problemIds":ids})
}

fn detail(sha: &str) -> Value {
    json!({"problemId":"L4H-42","repository":{"id":"22"},"target":{"digest":"0".repeat(64)},
        "proofs":[{"proofSha":sha.repeat(40),"runId":"23","runAttempt":1,"pullRequestNumber":"10"}],
        "disproofs":[],"nextProofBefore":null,"nextDisproofBefore":null})
}

struct Site {
    requests: mpsc::UnboundedSender<(String, tokio::sync::oneshot::Sender<Value>)>,
    sockets: mpsc::UnboundedSender<SourceUpdate>,
    disconnect: Arc<Notify>,
}

impl Source for Site {
    fn get(&self, path: String) -> PageFuture<'_> {
        Box::pin(async move {
            let (reply, response) = tokio::sync::oneshot::channel();
            self.requests.send((path, reply)).unwrap();
            let value = response.await?;
            if value.is_null() {
                bail!("offline")
            }
            Ok(value)
        })
    }

    fn subscribe(&self, path: &'static str, update: SourceUpdate) -> Collection<'_> {
        Box::pin(async move {
            assert_eq!(path, "/api/v1/problems/receipts/live");
            assert!(self.sockets.send(update).is_ok());
            self.disconnect.notified().await;
            bail!("peer disconnected")
        })
    }
}

#[tokio::test]
async fn live_detail_bypasses_busy_catalog_and_retries_through_an_unavailable_frame() -> Result<()>
{
    let dir = tempfile::tempdir()?;
    let log = Arc::new(Mutex::new(Ledger::open(dir.path())?));
    let completed = Arc::new(Notify::new());
    let (requests, mut http) = mpsc::unbounded_channel();
    let (sockets, mut live) = mpsc::unbounded_channel();
    let mut jobs = plugins::start(
        plugins::PLUGINS,
        &log,
        &completed,
        |_| Ok("https://example.org".into()),
        |_| {
            Ok(Site {
                requests: requests.clone(),
                sockets: sockets.clone(),
                disconnect: Arc::default(),
            })
        },
    );
    timeout(Duration::from_secs(8), async {
        let socket = live.recv().await.unwrap();
        assert!(socket(frame(0, &[])));
        let (catalog, held) = http.recv().await.unwrap();
        assert!(catalog.starts_with("/api/v1/problems?"));
        assert!(socket(frame(1, &["L4H-42"])));
        let (path, reply) = http.recv().await.unwrap();
        assert_eq!(path, "/api/v1/problems/L4H-42");
        reply.send(detail("a")).unwrap();
        completed.notified().await;
        assert_eq!(log.lock().unwrap().checkpoint(None).unwrap().size, 2);
        assert!(socket(frame(2, &["L4H-42", "L4H-42"])));
        let (path, reply) = http.recv().await.unwrap();
        assert_eq!(path, "/api/v1/problems/L4H-42");
        assert!(!socket(json!({"type":"unavailable"})));
        reply.send(Value::Null).unwrap();
        let (path, reply) = http.recv().await.unwrap();
        assert_eq!(path, "/api/v1/problems/L4H-42");
        reply.send(detail("b")).unwrap();
        completed.notified().await;
        assert_eq!(log.lock().unwrap().checkpoint(None).unwrap().size, 4);
        assert!(socket(frame(2, &["L4H-42", "L4H-42"])));
        held.send(json!({"problems":[],"nextBefore":null})).unwrap();
        completed.notified().await;
        assert!(socket(frame(3, &["L4H-42", "L4H-42", "L4H-42"])));
        let (_, reply) = http.recv().await.unwrap();
        reply.send(detail("b")).unwrap();
        completed.notified().await;
        assert_eq!(log.lock().unwrap().checkpoint(None).unwrap().size, 4);
        jobs.shutdown().await;
        assert!(!socket(frame(3, &["L4H-42", "L4H-42", "L4H-42"])));
    })
    .await?;
    Ok(())
}

#[test]
fn window_limits_and_gaps_require_an_authoritative_sweep() {
    use transparency::plugins::lean4human_policy::{missing, window};
    assert!(window(0, 0, true, true));
    assert!(window(128, 128, true, true));
    for (end, count) in [(1, 0), (1, 2), (129, 129)] {
        assert!(!window(end, count, true, true));
    }
    assert!(!window(1, 1, false, true));
    assert!(!window(1, 1, true, false));
    assert_eq!(missing(true, 2, 130, 128), Some(128));
    assert_eq!(missing(true, 1, 130, 128), None);
    assert_eq!(missing(false, 129, 130, 128), None);
    assert_eq!(missing(true, 130, 130, 128), Some(0));
    assert_eq!(missing(true, 131, 130, 128), None);
}

#[tokio::test]
async fn same_problem_refresh_waits_for_the_inflight_snapshot() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let log = Arc::new(Mutex::new(Ledger::open(dir.path())?));
    let completed = Arc::new(Notify::new());
    let (requests, mut http) = mpsc::unbounded_channel();
    let (sockets, mut live) = mpsc::unbounded_channel();
    let mut jobs = plugins::start(
        plugins::PLUGINS,
        &log,
        &completed,
        |_| Ok("https://example.org".into()),
        |_| {
            Ok(Site {
                requests: requests.clone(),
                sockets: sockets.clone(),
                disconnect: Arc::default(),
            })
        },
    );
    timeout(Duration::from_secs(4), async {
        let socket = live.recv().await.unwrap();
        assert!(socket(frame(0, &[])));
        let (_, catalog) = http.recv().await.unwrap();
        catalog
            .send(json!({"problems":[{"problemId":"L4H-42","status":"proved"}],"nextBefore":null}))
            .unwrap();
        let (_, old) = http.recv().await.unwrap();
        assert!(socket(frame(1, &["L4H-42"])));
        tokio::task::yield_now().await;
        assert!(http.try_recv().is_err());
        old.send(detail("a")).unwrap();
        let (_, next) = http.recv().await.unwrap();
        let mut newer = detail("a");
        newer["proofs"][0]["pullRequestNumber"] = json!("11");
        let mut committed = log.lock().unwrap().subscribe();
        next.send(newer).unwrap();
        committed.changed().await.unwrap();
        let rows = log.lock().unwrap().entries(3, 3, "").unwrap();
        assert_eq!(rows["entries"][0]["index"], 2);
        assert!(
            rows["entries"][0]["entry"]
                .as_str()
                .unwrap()
                .contains("PR #11")
        );
        jobs.shutdown().await;
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn reconnect_resumes_after_last_success_and_recovers_gaps() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let log = Arc::new(Mutex::new(Ledger::open(dir.path())?));
    let completed = Arc::new(Notify::new());
    let disconnect = Arc::new(Notify::new());
    let (requests, mut http) = mpsc::unbounded_channel();
    let (sockets, mut live) = mpsc::unbounded_channel();
    let mut jobs = plugins::start(
        plugins::PLUGINS,
        &log,
        &completed,
        |_| Ok("https://example.org".into()),
        |_| {
            Ok(Site {
                requests: requests.clone(),
                sockets: sockets.clone(),
                disconnect: disconnect.clone(),
            })
        },
    );
    timeout(Duration::from_secs(6), async {
        let socket = live.recv().await.unwrap();
        assert!(socket(frame(1, &["L4H-41"])));
        let (path, reply) = http.recv().await.unwrap();
        assert!(path.starts_with("/api/v1/problems?"));
        reply
            .send(json!({"problems":[],"nextBefore":null}))
            .unwrap();
        completed.notified().await;
        disconnect.notify_one();
        let second = live.recv().await.unwrap();
        assert!(second(frame(3, &["L4H-41", "L4H-42", "L4H-42"])));
        let (path, reply) = http.recv().await.unwrap();
        assert_eq!(path, "/api/v1/problems/L4H-42");
        reply.send(detail("a")).unwrap();
        completed.notified().await;
        // A path-like ID and an unavailable frame must not move the cursor.
        for bad in [frame(4, &["L4H-../private"]), json!({"type":"unavailable"})] {
            assert!(!second(bad));
            tokio::task::yield_now().await;
        }
        assert!(second(frame(4, &["L4H-42"])));
        let (path, reply) = http.recv().await.unwrap();
        assert_eq!(path, "/api/v1/problems/L4H-42");
        reply.send(detail("b")).unwrap();
        completed.notified().await;
        let mut changed = frame(0, &[]);
        changed["epoch"] = json!("13198c70-51fc-4a31-b348-7dbe2fe0ad4a");
        for reset in [frame(133, &["L4H-42"; 128]), changed] {
            assert!(second(reset));
            let (path, reply) = http.recv().await.unwrap();
            assert!(path.starts_with("/api/v1/problems?"));
            reply
                .send(json!({"problems":[],"nextBefore":null}))
                .unwrap();
            completed.notified().await;
        }
        assert_eq!(log.lock().unwrap().checkpoint(None).unwrap().size, 4);
        jobs.shutdown().await;
    })
    .await?;
    Ok(())
}
