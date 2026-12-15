//! The only code aware of data sources. Each plugin owns its event namespace.
pub mod lean4human;
pub mod lean4human_policy;
mod live;
use crate::{policy, server::Shared};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{env::VarError, future::Future, pin::Pin, sync::Arc, time::Duration};
use tokio::{sync::Notify, task::JoinSet};

pub type PageFuture<'a> = Pin<Box<dyn Future<Output = Result<Value>> + Send + 'a>>;
/// Returns true when the subscriber accepts the incoming value.
pub type SourceUpdate = Arc<dyn Fn(Value) -> bool + Send + Sync>;

pub trait Source: Sync {
    fn get(&self, path: String) -> PageFuture<'_>;
    fn subscribe(&self, path: &'static str, update: SourceUpdate) -> Collection<'_>;
}

pub struct PublicSite {
    base: reqwest::Url,
    http: reqwest::Client,
}
impl Source for PublicSite {
    // verus-boundary 1bc1ea30cca179094ba4906a872acf6595ba4dcc37178b73c640c60850704624 Forward the authorized origin, static path and plugin callback to the WSS transport.
    fn subscribe(&self, path: &'static str, update: SourceUpdate) -> Collection<'_> {
        Box::pin(live::socket(&self.base, path, update))
    }

    // verus-boundary 7b674672d4eb84b0ee58ed944e46196012f52dd0fa3d3992c5c1cc2d38f21521 Apply source_status to the same-origin HTTP response before decoding JSON.
    fn get(&self, path: String) -> PageFuture<'_> {
        Box::pin(async move {
            let url = self.base.join(&path)?;
            ensure!(url.origin() == self.base.origin(), "unexpected origin");
            let response = self.http.get(url).send().await?;
            let status = response.status().as_u16();
            ensure!(policy::source_status(status), "public source HTTP {status}");
            Ok(response.json().await?)
        })
    }
}

impl PublicSite {
    // verus-boundary cf44d410cdf7302acdc6eb57600739338feb0ca66b2b7af6ac7267c4d24ada7a Build a per-source HTTPS client with a request deadline and redirects disabled.
    pub fn new(base: reqwest::Url) -> Result<Self> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(Self { base, http })
    }
}

pub type Collection<'a> = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;
pub type Follow = for<'a> fn(&'a dyn Source, Sink<'a>, &'a Notify, &'a Notify) -> Collection<'a>;
#[derive(Clone, Copy)]
pub struct Plugin {
    pub name: &'static str,
    pub url_env: &'static str,
    pub collect: for<'a> fn(&'a dyn Source, Sink<'a>) -> Collection<'a>,
    pub follow: Option<Follow>,
}
pub const PLUGINS: &[Plugin] = &[Plugin {
    name: "lean4human",
    url_env: "SOURCE_URL",
    collect: lean4human::collect,
    follow: Some(live::follow),
}];

// Sibling collector modules cannot access a ledger handle or change this namespace.
mod scoped {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{
        collections::HashMap,
        sync::{Mutex, Weak},
    };

    type Readers = HashMap<String, Weak<tokio::sync::Mutex<()>>>;

    #[derive(Clone)]
    pub struct Sink<'a> {
        namespace: &'a str,
        log: &'a Shared,
        readers: Arc<Mutex<Readers>>,
    }

    impl Sink<'_> {
        // Serialize only competing reads of the same problem. Otherwise an older
        // response from the sweep could undo a newer observation in the log.
        // verus-boundary 30054951fa194601dbc174e233a8188bd226e40899dc9818204873271d2c9f60 Acquire the Tokio guard for this in-flight detail read without locking the ledger.
        pub(super) async fn reading(&self, key: &str) -> Result<tokio::sync::OwnedMutexGuard<()>> {
            let lock = {
                let mut readers = self
                    .readers
                    .lock()
                    .map_err(|_| anyhow::anyhow!("reader lock poisoned"))?;
                readers.retain(|_, v| v.strong_count() > 0);
                let entry = readers.entry(key.to_owned()).or_default();
                let lock = entry.upgrade().unwrap_or_default();
                *entry = Arc::downgrade(&lock);
                lock
            };
            Ok(lock.lock_owned().await)
        }
        // verus-boundary 402a6f1a7e26ba4eeef85f78222b992a800ac5c9763b6457532b4f4e18ef7e35 Check the event namespace using route before obtaining the ledger lock.
        fn authorize(&self, id: &str) -> Result<std::sync::MutexGuard<'_, crate::ledger::Ledger>> {
            let (namespace, key) = id.split_once(':').unwrap_or_default();
            ensure!(
                policy::route(self.namespace == namespace, !key.is_empty()),
                "plugin namespace mismatch"
            );
            self.log
                .lock()
                .map_err(|_| anyhow::anyhow!("ledger poisoned"))
        }

        // verus-boundary d2f405659dcf101cb73de38a3ca9b4fdb438c5e03443085ad7a10faad6576fdc Use the namespace-checked ledger handle to append the serialized event.
        pub fn append(&self, id: &str, data: &Value) -> Result<()> {
            self.authorize(id)?.append(id, data)?;
            Ok(())
        }

        // verus-boundary 93286125ff19e486d0800c5b5484003be9edb7b1fe010c71615d5bb6e3f4d09f Read one exact scoped ID from SQLite and decode its immutable JSON payload.
        pub fn existing(&self, id: &str) -> Result<Option<Value>> {
            let current = self.authorize(id)?.latest_in(id, &format!("{id}\0"))?;
            let Some((stored, entry)) = current else {
                return Ok(None);
            };
            ensure!(stored == id, "unexpected event id");
            Ok(Some(serde_json::from_str::<Value>(&entry)?["data"].take()))
        }

        // verus-boundary fbd6e942b073297e405c2992113b338747d3c2315881ee03ecc220baa414b99c Compare the latest scoped payload using changed and derive the next SHA-256 observation ID.
        pub fn observe(&self, related_id: &str, data: &Value) -> Result<()> {
            let mut log = self.authorize(related_id)?;
            let prefix = format!("{related_id}:observed:");
            let latest = log.latest_in(&prefix, &format!("{related_id}:observed;"))?;
            let previous = if let Some((id, entry)) = latest {
                if !policy::changed(serde_json::from_str::<Value>(&entry)?["data"] == *data) {
                    return Ok(());
                }
                Some(id)
            } else {
                None
            };
            let digest = Sha256::digest(serde_json::to_vec(&(previous, data))?);
            log.append(&format!("{prefix}{}", hex::encode(digest)), data)?;
            Ok(())
        }
    }

    impl Plugin {
        // verus-boundary 49aae9965d974f25b8a5dd9a1e97d890224cde43443dac033c57567711c01933 Attach the registered namespace to the shared ledger and per-source in-flight reads.
        pub(super) fn sink<'a>(&self, log: &'a Shared) -> Sink<'a> {
            Sink {
                namespace: self.name,
                log,
                readers: Arc::default(),
            }
        }

        // verus-boundary 8220ba5bbe700a72fcbe8e1ad91ddefae263102f4faefadef56a07066f12da6f Pass only the configured source and its scoped sink to the collector.
        pub fn scan<'a>(&'a self, origin: &'a dyn Source, log: &'a Shared) -> Collection<'a> {
            (self.collect)(origin, self.sink(log))
        }
    }
}
pub use scoped::Sink;

// verus-boundary df9b73581d4f8288d9e0bd442a7974218dff134cd3d61826979b47f6f049280e Parse the optional environment URL and check its canonical origin with public_origin.
fn configured(value: Result<String, VarError>) -> Result<Option<reqwest::Url>> {
    let text = match value {
        Ok(text) => text,
        Err(VarError::NotPresent) => return Ok(None),
        Err(VarError::NotUnicode(_)) => anyhow::bail!("non-UTF-8 URL"),
    };
    let base = reqwest::Url::parse(&text).context("invalid origin")?;
    ensure!(
        policy::public_origin(
            base.scheme() == "https",
            text == base.origin().ascii_serialization()
        ),
        "public HTTPS origin required"
    );
    Ok(Some(base))
}

pub const INTERVAL: Duration = Duration::from_secs(3600);
const FIRST_SWEEP_RETRY: Duration = Duration::from_secs(60);

// verus-boundary fed3fc15fa624d7127590d4e8f6030cd4de828af6f3c76b4a89950c36e985e7f Run one Tokio task per configured origin and signal completion without retaining a ledger lock.
pub fn start<S: Source + Send + 'static>(
    plugins: &[Plugin],
    log: &Shared,
    completed: &Arc<Notify>,
    env: impl Fn(&str) -> Result<String, VarError>,
    connect: impl Fn(reqwest::Url) -> Result<S>,
) -> JoinSet<()> {
    let mut jobs = JoinSet::new();
    for &plugin in plugins {
        let site = match configured(env(plugin.url_env))
            .and_then(|value| value.map(&connect).transpose())
        {
            Ok(Some(site)) => site,
            Ok(None) => continue,
            Err(error) => {
                eprintln!(
                    "{}: configuration {}: {error:#}",
                    plugin.name, plugin.url_env
                );
                continue;
            }
        };
        let log = log.clone();
        let completed = completed.clone();
        jobs.spawn(async move {
            let sink = plugin.sink(&log);
            let reconcile = Notify::new();
            let periodic = async {
                let mut retry = FIRST_SWEEP_RETRY;
                if plugin.follow.is_some() {
                    // Establish the initial cursor before scanning, even on a quiet stream.
                    let _ =
                        tokio::time::timeout(Duration::from_secs(2), reconcile.notified()).await;
                }
                loop {
                    let delay = match (plugin.collect)(&site, sink.clone()).await {
                        Err(error) => {
                            eprintln!("{}: {error:#}", plugin.name);
                            let delay = retry;
                            retry = Duration::from_secs(policy::next_sweep_retry(
                                retry.as_secs(),
                                INTERVAL.as_secs(),
                            ));
                            delay
                        }
                        Ok(()) => {
                            retry = FIRST_SWEEP_RETRY;
                            if let Ok(ledger) = log.lock()
                                && let Ok(c) = ledger.checkpoint(None)
                            {
                                println!(
                                    "{}",
                                    serde_json::json!({"source":plugin.name,"collected":c})
                                );
                            }
                            INTERVAL
                        }
                    };
                    completed.notify_one();
                    tokio::select! {
                        _=tokio::time::sleep(delay)=>(),
                        _=reconcile.notified()=>(),
                    }
                }
            };
            let stream = async {
                if let Some(follow) = plugin.follow {
                    if let Err(error) = follow(&site, sink.clone(), &reconcile, &completed).await {
                        eprintln!("{} subscription stopped: {error:#}", plugin.name);
                    }
                }
            };
            tokio::join!(periodic, stream);
        });
    }
    jobs
}
