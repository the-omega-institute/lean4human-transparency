//! The only code aware of data sources. Each plugin owns its event namespace.
pub mod lean4human;
use crate::{policy, server::Shared};
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{future::Future, pin::Pin};

pub type PageFuture<'a> = Pin<Box<dyn Future<Output = Result<Value>> + Send + 'a>>;
pub trait Source: Sync {
    fn get(&self, path: String) -> PageFuture<'_>;
}

pub struct PublicSite {
    pub base: reqwest::Url,
    pub http: reqwest::Client,
}
impl Source for PublicSite {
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

pub struct Sink<'a> {
    pub namespace: &'a str,
    pub log: &'a Shared,
}
impl Sink<'_> {
    // verus-boundary 7eecf27ef8c52149a8cd997b4a87b08fc3636f8ce6fa310f81e47711272ea94e Split the plugin namespace and apply route before locking the ledger for append.
    pub fn append(&self, id: &str, data: &Value) -> Result<()> {
        let (namespace, key) = id.split_once(':').unwrap_or_default();
        ensure!(
            policy::route(self.namespace == namespace, !key.is_empty()),
            "plugin namespace mismatch"
        );
        self.log
            .lock()
            .map_err(|_| anyhow::anyhow!("ledger poisoned"))?
            .append(id, data)?;
        Ok(())
    }
}
pub type Collection<'a> = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;
pub struct Plugin {
    pub name: &'static str,
    pub collect: for<'a> fn(&'a dyn Source, Sink<'a>) -> Collection<'a>,
}
pub const PLUGINS: &[Plugin] = &[Plugin {
    name: "lean4human",
    collect: lean4human::collect,
}];

// verus-boundary 87816a5c411d8f5091c9e95d6a56863dc8746dc9c79d1d3fe6c576950f3eb5c5 Dispatch asynchronous collectors and pass their failure count to complete.
pub async fn scan(origin: &dyn Source, log: &Shared, plugins: &[Plugin]) -> Result<()> {
    let mut failed = 0;
    for p in plugins {
        if let Err(e) = (p.collect)(
            origin,
            Sink {
                namespace: p.name,
                log,
            },
        )
        .await
        {
            eprintln!("{}: {e:#}", p.name);
            failed += 1;
        }
    }
    ensure!(policy::complete(failed), "{failed} failed sources");
    Ok(())
}
