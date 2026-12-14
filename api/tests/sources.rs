use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::{
    env::VarError,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::Notify, time::timeout};
use transparency::{
    ledger::Ledger,
    merkle::{Snapshot, verify_snapshot},
    plugins::{self, Collection, PageFuture, Plugin, Sink, Source},
};

struct Origin {
    host: String,
    entered: Arc<Notify>,
    unblock: Arc<Notify>,
}

impl Source for Origin {
    fn subscribe<'a>(
        &'a self,
        _: &'static str,
        _: &'a tokio::sync::watch::Sender<Value>,
    ) -> Collection<'a> {
        panic!("no subscription registered")
    }
    fn get(&self, path: String) -> PageFuture<'_> {
        Box::pin(async move {
            assert_eq!(path, "/records");
            match self.host.as_str() {
                "slow.example" => {
                    self.entered.notify_one();
                    self.unblock.notified().await;
                    bail!("source timed out")
                }
                "offline.example" => bail!("source unavailable"),
                "healthy.example" => Ok(json!({"id":"second:1","value":"ok"})),
                _ => panic!("unexpected source"),
            }
        })
    }
}

fn collect<'a>(source: &'a dyn Source, sink: Sink<'a>) -> Collection<'a> {
    Box::pin(async move {
        let row = source.get("/records".into()).await?;
        sink.append(row["id"].as_str().unwrap(), &row)
    })
}

const FIRST: Plugin = Plugin {
    name: "first",
    follow: None,
    url_env: "FIRST_SOURCE_URL",
    collect,
};
const SECOND: Plugin = Plugin {
    name: "second",
    follow: None,
    url_env: "SECOND_SOURCE_URL",
    collect,
};

#[tokio::test]
async fn separate_origins_progress_while_a_peer_is_suspended_and_replay_after_removal() -> Result<()>
{
    let folder = tempfile::tempdir()?;
    let log = Arc::new(Mutex::new(Ledger::open(folder.path())?));
    let entered = Arc::new(Notify::new());
    let unblock = Arc::new(Notify::new());
    let completed = Arc::new(Notify::new());
    let origins = |url: reqwest::Url| {
        Ok(Origin {
            host: url.host_str().unwrap().to_string(),
            entered: entered.clone(),
            unblock: unblock.clone(),
        })
    };
    let mut jobs = plugins::start(
        &[FIRST, SECOND],
        &log,
        &completed,
        |key| match key {
            "FIRST_SOURCE_URL" => Ok("https://slow.example".into()),
            "SECOND_SOURCE_URL" => Ok("https://healthy.example".into()),
            _ => panic!("undeclared setting"),
        },
        origins,
    );
    timeout(Duration::from_secs(2), entered.notified()).await?;
    timeout(Duration::from_secs(2), completed.notified()).await?;
    let checkpoint = log.lock().unwrap().checkpoint(None)?;
    assert_eq!(checkpoint.size, 1);
    unblock.notify_one();
    timeout(Duration::from_secs(2), completed.notified()).await?;
    jobs.shutdown().await;
    drop(log);
    let log = Arc::new(Mutex::new(Ledger::open(folder.path())?));
    let jobs = plugins::start(
        &[],
        &log,
        &completed,
        |_| panic!("archive read must not consult registration"),
        origins,
    );
    assert!(jobs.is_empty());
    let page: Snapshot = serde_json::from_value(log.lock().unwrap().snapshot(1, 0, 1)?)?;
    let record: Value = serde_json::from_str(&page.entries[0].entry)?;
    assert_eq!(record["id"], "second:1");
    assert!(verify_snapshot(&[page], &checkpoint));
    Ok(())
}

#[tokio::test]
async fn disabled_invalid_or_failed_peer_does_not_disable_the_healthy_collector() -> Result<()> {
    for setting in [
        None,
        Some("http://unsafe.example"),
        Some("https://user@unsafe.example"),
        Some("https://unsafe.example/path"),
        Some("https://unsafe.example/?query"),
        Some("https://unsafe.example#fragment"),
        Some("https://offline.example"),
    ] {
        let folder = tempfile::tempdir()?;
        let log = Arc::new(Mutex::new(Ledger::open(folder.path())?));
        let completed = Arc::new(Notify::new());
        let mut jobs = plugins::start(
            &[FIRST, SECOND],
            &log,
            &completed,
            |key| match key {
                "FIRST_SOURCE_URL" => setting.map(str::to_owned).ok_or(VarError::NotPresent),
                "SECOND_SOURCE_URL" => Ok("https://healthy.example".into()),
                _ => panic!("unknown key"),
            },
            |url| {
                Ok(Origin {
                    host: url.host_str().unwrap().to_string(),
                    entered: Arc::default(),
                    unblock: Arc::default(),
                })
            },
        );
        let expected = if setting == Some("https://offline.example") {
            2
        } else {
            1
        };
        assert_eq!(jobs.len(), expected);
        timeout(Duration::from_secs(2), completed.notified()).await?;
        if log.lock().unwrap().checkpoint(None)?.size == 0 {
            timeout(Duration::from_secs(2), completed.notified()).await?;
        }
        jobs.shutdown().await;
        assert_eq!(log.lock().unwrap().checkpoint(None)?.size, 1);
    }
    Ok(())
}

#[tokio::test]
async fn namespace_guards_apply_to_history_and_observations() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let log = Arc::new(Mutex::new(Ledger::open(folder.path())?));
    let plugin = Plugin {
        collect: |_, sink| {
            Box::pin(async move {
                for wrong in ["second:event", "first:", "no-prefix"] {
                    assert!(sink.append(wrong, &json!(1)).is_err());
                    assert!(sink.existing(wrong).is_err());
                    assert!(sink.observe(wrong, &json!(1)).is_err());
                }
                assert!(sink.existing("first:key")?.is_none());
                sink.append("first:key", &json!({"original":true}))?;
                assert_eq!(sink.existing("first:key")?, Some(json!({"original":true})));
                for value in ["a", "a", "b", "a"] {
                    sink.observe("first:key", &json!({"value":value}))?;
                }
                Ok(())
            })
        },
        ..FIRST
    };
    plugin
        .scan(
            &Origin {
                host: String::new(),
                entered: Arc::default(),
                unblock: Arc::default(),
            },
            &log,
        )
        .await?;
    assert_eq!(log.lock().unwrap().checkpoint(None)?.size, 4);
    Ok(())
}

#[test]
fn new_checkpoint_does_not_wait_for_the_hourly_upgrade() {
    use transparency::policy::anchor_due;
    assert!(!anchor_due(0, 0, true));
    assert!(anchor_due(829, 0, false));
    assert!(!anchor_due(829, 829, false));
    assert!(anchor_due(830, 829, false));
    assert!(anchor_due(830, 830, true));
}
