use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    env, fs,
    path::PathBuf,
    sync::{Arc, Mutex},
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

// verus-boundary 9cbc9090aa3444098c08b12af48c59fff90d70f1510bc9a6a11def7aae722bbb Bind Axum and drive independent collector jobs and OTS using anchor_due.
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
    let feed = transparency::anchor::Feed::open(&dir);
    let live = server::live(log.subscribe(), feed.subscribe());
    let log = Arc::new(Mutex::new(log));
    let app = server::router(log.clone(), "web/dist".into())
        .merge(transparency::anchor::router(&feed))
        .merge(live);
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let mut stop = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
    let completed = Arc::new(tokio::sync::Notify::new());
    let mut jobs = plugins::start(
        plugins::PLUGINS,
        &log,
        &completed,
        |key| env::var(key),
        plugins::PublicSite::new,
    );
    let anchors = async {
        let mut deadline = tokio::time::Instant::now() + plugins::INTERVAL;
        let mut attempted = 0;
        loop {
            tokio::select! {
                _ = completed.notified()=>(),
                _ = tokio::time::sleep_until(deadline)=>(),
            }
            let due = tokio::time::Instant::now() >= deadline;
            let checkpoint = log
                .lock()
                .map_err(|_| anyhow::anyhow!("log lock poisoned"))
                .and_then(|db| db.checkpoint(None));
            match checkpoint {
                Ok(c) if transparency::policy::anchor_due(c.size, attempted, due) => {
                    attempted = c.size;
                    deadline = tokio::time::Instant::now() + plugins::INTERVAL;
                    if let Err(error) = transparency::anchor::sync(&feed, c.size, &c.root).await {
                        eprintln!("anchor failed: {error:#}");
                    }
                }
                other => {
                    if let Err(error) = other {
                        eprintln!("checkpoint failed: {error}");
                    }
                    if due {
                        deadline = tokio::time::Instant::now() + plugins::INTERVAL;
                    }
                }
            }
        }
    };
    let service = axum::serve(listener, app).with_graceful_shutdown(async move {
        tokio::select! {_=term.recv()=>(),_=stop.recv()=>()}
    });
    let result = tokio::select! {
        result = service => result,
        _ = anchors => unreachable!(),
    };
    jobs.shutdown().await;
    Ok(result?)
}
