use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    env, fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use transparency::{
    ledger::Ledger,
    merkle::{Checkpoint, Proof, Snapshot, verify, verify_snapshot},
    plugins, server,
};

// verus-boundary 381f492d3043f924cb58aa3eb574966aea6cb175fc28194e1878476392e66e38 Decode checkpoint and proof or snapshot files before invoking the shared verifier and writing JSON.
fn offline(args: &[String]) -> Result<()> {
    ensure!(
        args.len() >= 3,
        "usage: transparency verify PROOF CHECKPOINT | replay CHECKPOINT PAGE..."
    );
    let checkpoint = match args[0].as_str() {
        "verify" if args.len() == 3 => {
            let proof: Proof = serde_json::from_slice(&fs::read(&args[1])?)?;
            let pinned: Checkpoint = serde_json::from_slice(&fs::read(&args[2])?)?;
            ensure!(
                verify(&proof, &pinned),
                "proof does not match saved checkpoint"
            );
            match proof {
                Proof::Inclusion { checkpoint, .. } | Proof::Consistency { checkpoint, .. } => {
                    checkpoint
                }
            }
        }
        "replay" => {
            let pinned: Checkpoint = serde_json::from_slice(&fs::read(&args[1])?)?;
            let mut pages = Vec::<Snapshot>::new();
            for path in &args[2..] {
                let bytes = fs::read(path)?;
                if bytes.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'[') {
                    pages.extend(serde_json::from_slice::<Vec<Snapshot>>(&bytes)?);
                } else {
                    pages.push(serde_json::from_slice(&bytes)?)
                }
            }
            ensure!(
                verify_snapshot(&pages, &pinned),
                "snapshot does not match saved checkpoint"
            );
            pinned
        }
        _ => anyhow::bail!("invalid command"),
    };
    println!("{}", serde_json::to_string(&checkpoint)?);
    Ok(())
}

// verus-boundary d8baf4921dc5fa3ce1f7243487810356860c0fbe44c301676dfc9af1997bc2ba Bind TCP, create the HTTPS client, and drive Axum, plugin collection and OTS synchronization.
#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if !args.is_empty() {
        return offline(&args);
    }
    let dir = PathBuf::from(env::var("LOG_DIR").context("LOG_DIR required")?);
    let log = Ledger::open(&dir)?;
    let port = env::var("PORT")
        .unwrap_or_else(|_| "8080".into())
        .parse::<u16>()?;
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    println!("{}", json!({"checkpoint":log.checkpoint(None)?}));
    let log = Arc::new(Mutex::new(log));
    let app = server::router(log.clone(), "web/dist".into())
        .merge(transparency::anchor::router(dir.clone()));
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let mut stop = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
    let source = match env::var("SOURCE_URL") {
        Ok(url) => {
            let base = reqwest::Url::parse(&url)?;
            ensure!(
                base.scheme() == "https" && base.username().is_empty() && base.password().is_none(),
                "public HTTPS origin required"
            );
            Some(plugins::PublicSite {
                base,
                http: reqwest::Client::builder()
                    .redirect(reqwest::redirect::Policy::none())
                    .timeout(Duration::from_secs(30))
                    .build()?,
            })
        }
        Err(env::VarError::NotPresent) => None,
        Err(error) => return Err(error.into()),
    };
    let collect = async move {
        if let Some(site) = source {
            loop {
                let result = plugins::scan(&site, &log, plugins::PLUGINS).await;
                if let Err(e) = &result {
                    eprintln!("collection failed: {e:#}");
                }
                let checkpoint = log
                    .lock()
                    .map_err(|_| anyhow::anyhow!("log lock poisoned"))
                    .and_then(|db| db.checkpoint(None));
                match checkpoint {
                    Ok(c) => {
                        if result.is_ok() {
                            println!("{}", json!({"collected":c}));
                        }
                        if let Err(e) = transparency::anchor::sync(&dir, c.size, &c.root).await {
                            eprintln!("anchor failed: {e:#}");
                        }
                    }
                    Err(error) => eprintln!("checkpoint failed: {error}"),
                }
                tokio::time::sleep(Duration::from_secs(3600)).await;
            }
        } else {
            std::future::pending::<()>().await
        }
    };
    let service = axum::serve(listener, app).with_graceful_shutdown(async move {
        tokio::select! {_=term.recv()=>(),_=stop.recv()=>()}
    });
    tokio::select! {
        result = service => result?,
        _ = collect => anyhow::bail!("collector exited unexpectedly"),
    }
    Ok(())
}
