//! Detached OTS receipts are optional. Only the digest of root.txt leaves the service.
use crate::{anchor_policy as policy, merkle::valid_hash};
use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{Path as Route, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use ots_client::{
    calendar::{DEFAULT_AGGREGATORS, UrlWhitelist},
    ots::{
        notary::TimeAttestation,
        op::{MAX_MSG_LENGTH, Op},
        serialize::{Reader, Writer},
        timestamp::{DetachedTimestampFile, Timestamp},
    },
};
use reqwest::{Client, Method, Request};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Params, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
    time::Duration,
};
use tokio::sync::watch;

const DB: &str = "anchors.sqlite";

// Only the OTS job writes these two append-only tables. Rebuild this small
// index once on restart so pending tails never turn page reads into scans.
#[derive(Clone, Copy, Default)]
struct History {
    version: i64,
    bitcoin: Option<i64>,
}

#[derive(Clone)]
pub struct Feed {
    dir: PathBuf,
    latest: watch::Sender<Option<Value>>,
    history: Arc<RwLock<Option<History>>>,
}

impl Feed {
    // verus-boundary 91ab97b87a46b5db6685322422c2060437845e2517dfb51d23aa962cfaa7abc9 Restore the watch value from the optional SQLite receipt store without blocking ledger startup on calendar errors.
    pub fn open(dir: &Path) -> Self {
        let feed = Self {
            dir: dir.into(),
            latest: watch::Sender::new(None),
            history: Arc::default(),
        };
        if let Err(error) = feed.restore() {
            eprintln!("cannot load latest receipt: {error:#}");
        }
        feed
    }

    // verus-boundary 720f997123be9de2743d7545d7683522e6e0b17f3855d4fcaeb15d2274d8bcbb Subscribe to the last persisted receipt through Tokio watch.
    pub fn subscribe(&self) -> watch::Receiver<Option<Value>> {
        self.latest.subscribe()
    }

    // verus-boundary 51e8b271c77f21e37dea14dfd9d7b1b11324200270884808bba8ee275a5b7392 Rebuild the append count and highest Bitcoin size from persisted submissions and later upgrades.
    fn restore(&self) -> Result<()> {
        let mut history = self
            .history
            .write()
            .map_err(|_| anyhow::anyhow!("OTS index poisoned"))?;
        let Some(db) = open_readonly(&self.dir.join(DB))? else {
            *history = Some(History::default());
            return Ok(());
        };
        let saved = db.query_row(
            "SELECT count(*) + (SELECT count(*) FROM upgrades),
                    max(size) FILTER (WHERE upgraded=1), (SELECT max(size) FROM upgrades)
             FROM submissions",
            [],
            |r| {
                Ok(History {
                    version: r.get(0)?,
                    bitcoin: r.get::<_, Option<i64>>(1)?.max(r.get(2)?),
                })
            },
        )?;
        *history = Some(saved);
        if saved.version != 0 {
            let latest = receipt(&db, None)?.context("missing OTS receipt")?;
            latest.validate()?;
            self.latest.send_replace(Some(latest.latest(saved.version)));
        }
        Ok(())
    }

    // verus-boundary 11384e62c01018e25e7ff514fb7c342b5fa9faf57b129b724f0266aeaad522f4 Serialize commit and index update with page readers and publish next_version to Tokio watch after SQLite succeeds.
    fn insert(
        &self,
        db: &mut Connection,
        sql: &str,
        values: impl Params,
        bitcoin: Option<i64>,
    ) -> Result<()> {
        let tx = db.transaction()?;
        tx.execute(sql, values)?;
        let latest = receipt(&tx, None)?.context("missing OTS receipt")?;
        latest.validate()?;
        let mut history = self
            .history
            .write()
            .map_err(|_| anyhow::anyhow!("OTS index poisoned"))?;
        let state = history.as_mut().context("missing OTS index")?;
        let version = policy::next_version(state.version).context("OTS version out of range")?;
        tx.commit()?;
        state.version = version;
        state.bitcoin = state.bitcoin.max(bitcoin);
        drop(history);
        self.latest.send_replace(Some(latest.latest(version)));
        Ok(())
    }
}

// verus-boundary 5a78f7315b1fb65e0ffdaa19b1dd85e2934b5112e4aacd29650be9c31010cd5f Encode the exact public root-file bytes before hashing.
fn root_text(root: &str) -> String {
    format!("{root}\n")
}

// verus-boundary acdccaadd1e977b3f6413fd84592fc0ec48b59c51afed913a05f6791b799e9fc Use the OTS detached-file codec and enforce decoder depth limits on combined proofs.
fn encode(tree: Timestamp) -> Result<Vec<u8>> {
    let mut writer = Writer::new();
    DetachedTimestampFile::new(Op::Sha256, tree).serialize(&mut writer)?;
    let bytes = writer.into_bytes();
    // Reject a combined path that exceeds the protocol's recursion bound.
    DetachedTimestampFile::deserialize(&mut Reader::new(&bytes))?;
    Ok(bytes)
}

// verus-boundary 69637c37dc2a3452093af070a6ec21584e364c677632c135f13918793a8bb1aa Decode a complete OTS response against the supplied digest.
fn decode(bytes: &[u8], commitment: &[u8]) -> Result<Timestamp> {
    let mut reader = Reader::new(bytes);
    let tree = Timestamp::deserialize(&mut reader, commitment.to_vec())?;
    reader.assert_eof()?;
    Ok(tree)
}

// verus-boundary c2e02e2d195a8d3adec41ce6c8ffb4b22d8010dcab9903dc8ddb055c8dcbe351 Decode the Bitcoin leaves of the OTS tree, retaining distinct heights on 32-byte commitments within height_ok.
fn bitcoin(tree: &Timestamp) -> Result<BTreeSet<u64>> {
    let mut heights = BTreeSet::new();
    for (msg, a) in tree.all_attestations() {
        if let TimeAttestation::Bitcoin { height } = a
            && msg.len() == 32
        {
            ensure!(policy::height_ok(*height), "invalid Bitcoin height");
            heights.insert(*height);
        }
    }
    Ok(heights)
}

// verus-boundary 0e8f8f5b4a108d8b0016c7181225f45f754b4b3566353ca0b0875b9dbb9e2680 Parse the external URI and supply origin, whitelist and commitment length to pending.
fn pending(tree: &Timestamp) -> Option<(Vec<u8>, String)> {
    let whitelist = UrlWhitelist::with_defaults();
    tree.all_attestations().into_iter().find_map(|(msg, a)| {
        let TimeAttestation::Pending { uri } = a else {
            return None;
        };
        let url = reqwest::Url::parse(uri).ok()?;
        policy::pending(
            url.origin().ascii_serialization() == *uri,
            whitelist.contains(uri),
            !msg.is_empty() && msg.len() <= MAX_MSG_LENGTH,
        )
        .then(|| (msg.to_vec(), uri.clone()))
    })
}

// verus-boundary 0c9d40e33e51a59bdb8c1faf5e4d67de7e00faff7eca7cc7eebdaadf1052ec76 Bind a decoded proof to its matching OTS subtree via Timestamp::merge.
fn attach(tree: &mut Timestamp, path: &Timestamp) -> Result<bool> {
    if tree.msg == path.msg {
        tree.merge(path.clone())?;
        return Ok(true);
    }
    for child in tree.ops.values_mut() {
        if attach(child, path)? {
            return Ok(true);
        }
    }
    Ok(false)
}

// verus-boundary 0559c063109b03149f23d7efdcb91870e5d501242464829d09a397b5e743ac78 Limit streamed reqwest response chunks with fits and classify calendar HTTP errors.
async fn send(http: &Client, request: Request) -> Result<Option<Vec<u8>>> {
    let lookup = request.method() == Method::GET;
    let mut response = http.execute(request).await?;
    if lookup && response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    ensure!(
        response.status() == StatusCode::OK,
        "OTS calendar HTTP {}",
        response.status()
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            policy::fits(bytes.len(), chunk.len()),
            "OTS reply exceeds 10 kB"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(Some(bytes))
}

// verus-boundary 6d2ec4e2585a271d45b079911d9d657ee05e8de27220a6e6c39714896b9d7e2a Encode an OpenTimestamps v1 HTTP request.
fn request(method: Method, url: &str) -> Result<Request> {
    let mut req = Request::new(method, url.parse()?);
    req.headers_mut()
        .insert(header::ACCEPT, "application/vnd.opentimestamps.v1".parse()?);
    Ok(req)
}

// verus-boundary 3ad948baf02ef5a426faaa9ab3ece815b46634357c53dc7a33c6f8e523f3b8cc Use append before sending SHA-256 and receipt before persisting the detached proof.
async fn submit(
    feed: &Feed,
    db: &mut Connection,
    size: i64,
    root: &str,
    pool: &str,
    fetch: &impl AsyncFn(Request) -> Result<Option<Vec<u8>>>,
) -> Result<()> {
    let previous = db
        .query_row(
            "SELECT root FROM submissions WHERE size=?1",
            [size],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    if !crate::policy::append(previous.is_some(), previous.as_deref() == Some(root))
        .context("existing OTS receipt has a different root")?
    {
        return Ok(());
    }
    let digest = Sha256::digest(root_text(root));
    let mut req = request(Method::POST, &format!("{pool}/digest"))?;
    req.headers_mut().insert(
        header::CONTENT_TYPE,
        "application/x-www-form-urlencoded".parse()?,
    );
    *req.body_mut() = Some(digest.to_vec().into());
    let bytes = fetch(req).await?.context("missing OTS reply")?;
    let tree = decode(&bytes, &digest)?;
    let upgraded = policy::receipt(!bitcoin(&tree)?.is_empty(), pending(&tree).is_some())
        .context("no accepted OTS attestation")?;
    feed.insert(
        db,
        "INSERT INTO submissions VALUES(?1,?2,?3,?4,?5)",
        params![size, root, pool, upgraded, encode(tree)?],
        upgraded.then_some(size),
    )
}

// verus-boundary 869e2bb99d3ede33e11070d35163b2e0c9e1cb2a1ea94f9f943bcb7765e7fd2f Query the pending OTS commitment and append the new Bitcoin path in SQLite.
async fn upgrade(
    feed: &Feed,
    db: &mut Connection,
    size: i64,
    root: &str,
    proof: &[u8],
    fetch: &impl AsyncFn(Request) -> Result<Option<Vec<u8>>>,
) -> Result<()> {
    let (mut tree, _) = bound_proof(size, root, proof, false)?;
    let (commitment, uri) = pending(&tree).context("missing OTS calendar")?;
    let url = format!("{uri}/timestamp/{}", hex::encode(&commitment));
    let Some(bytes) = fetch(request(Method::GET, &url)?).await? else {
        return Ok(());
    };
    let path = decode(&bytes, &commitment)?;
    if !bitcoin(&path)?.is_empty() {
        ensure!(attach(&mut tree, &path)?, "unbound OTS path");
        feed.insert(
            db,
            "INSERT INTO upgrades VALUES(?1,?2)",
            params![size, encode(tree)?],
            Some(size),
        )?;
    }
    Ok(())
}

// verus-boundary 5677ee0945e719d7f6abf58f3a7713a65f35abbaf57c0d457da707b0efd0b427 Select the OTS library pool and validate the checkpoint with size_ok before SQLite IO.
pub async fn sync_with(
    feed: &Feed,
    size: u64,
    root: &str,
    pool: &str,
    fetch: impl AsyncFn(Request) -> Result<Option<Vec<u8>>>,
) -> Result<()> {
    ensure!(DEFAULT_AGGREGATORS.contains(&pool), "unrecognized OTS pool");
    ensure!(
        policy::size_ok(size, valid_hash(root)),
        "invalid checkpoint"
    );
    let mut db = Connection::open(feed.dir.join(DB))?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS submissions(
        size INTEGER PRIMARY KEY,root TEXT NOT NULL,calendar TEXT NOT NULL,
        upgraded INTEGER NOT NULL,proof BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS upgrades(
        size INTEGER PRIMARY KEY REFERENCES submissions(size),proof BLOB NOT NULL);",
    )?;
    if feed
        .history
        .read()
        .map_err(|_| anyhow::anyhow!("OTS index poisoned"))?
        .is_none()
    {
        feed.restore()?;
    }
    let pending = db
        .prepare(
            "SELECT size,root,proof FROM submissions WHERE upgraded=0
         AND size NOT IN (SELECT size FROM upgrades) ORDER BY size",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Vec<u8>>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut result = submit(feed, &mut db, i64::try_from(size)?, root, pool, &fetch).await;
    // Upgrade earlier checkpoints independently of this hour's submission.
    for (n, root, proof) in pending {
        result = result.and(upgrade(feed, &mut db, n, &root, &proof, &fetch).await);
    }
    result
}

// verus-boundary 8909e2a7efb88405f3b26f45f6d2e0486d7a12a4c2f0431d61c121a6fdd2b485 Read optional OTS settings and construct the HTTPS client with redirects disabled.
pub async fn sync(feed: &Feed, size: u64, root: &str) -> Result<()> {
    let pool = match env::var("OTS_CALENDAR") {
        Err(env::VarError::NotPresent) => return Ok(()),
        value => value?,
    };
    if size == 0 {
        return Ok(());
    }
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .user_agent("lean4human-transparency")
        .build()?;
    sync_with(feed, size, root, &pool, async |request| {
        send(&client, request).await
    })
    .await
}

struct Receipt {
    size: i64,
    root: String,
    calendar: String,
    upgraded: bool,
    proof: Vec<u8>,
}

impl Receipt {
    // verus-boundary 4b5ac8fbeb012306e6fa330a29cc5d195c69d4ef02fbd87b4c16474dbf7be79c Encode the persisted OTS classification from receipt for HTTP and WebSocket clients.
    fn status(&self) -> Value {
        let status = if self.upgraded { "upgraded" } else { "pending" };
        json!({"size":self.size,"root":self.root,"calendar":self.calendar,"status":status})
    }

    // verus-boundary d0fcca753b77432ce648df763735eab6192bce1be5dd6d0a61a75c91c1ed8e67 Add the committed append count to the shared HTTP and WebSocket representation.
    fn latest(&self, version: i64) -> Value {
        let mut value = self.status();
        value["historyVersion"] = json!(version);
        value
    }

    // verus-boundary 52a6f0399e37a3163a29b43c548dc0a3d101aa637c054c639db9c59285662937 Validate the effective SQLite proof through bound_proof before exposing metadata or bytes.
    fn validate(&self) -> Result<BTreeSet<u64>> {
        Ok(bound_proof(self.size, &self.root, &self.proof, self.upgraded)?.1)
    }

    // verus-boundary 6bc17f36d56649e5800d095e5816cb4298e88081f91b31609a2aa33f46653c49 Read the final immutable ledger entry at this checkpoint and serialize its ingestion time alongside the OTS heights.
    fn row(&self, log: Option<&Connection>) -> Result<Value> {
        let heights = self.validate()?;
        let mut value = self.status();
        let recorded_at = if let Some(log) = log {
            log.prepare_cached(
                "SELECT json_extract(e.entry, '$.recordedAt') FROM checkpoints c
                 JOIN entries e ON e.idx=c.size-1 WHERE c.size=?1 AND c.root=?2",
            )?
            .query_row(params![self.size, self.root], |r| {
                r.get::<_, Option<String>>(0)
            })
            .context("missing matching ledger checkpoint")?
        } else {
            None
        };
        value["recordedAt"] = json!(recorded_at);
        value["bitcoinHeights"] = json!(heights);
        Ok(value)
    }
}

// verus-boundary f1b37ac9d625309f63379db541cc8d8298a491ede8471edf7d74d27eac9a813a Use the detached OTS codec and SHA-256 of the exact public file, then check size_ok, receipt and bound against SQLite.
fn bound_proof(
    size: i64,
    root: &str,
    proof: &[u8],
    upgraded: bool,
) -> Result<(Timestamp, BTreeSet<u64>)> {
    ensure!(
        policy::size_ok(size.try_into()?, valid_hash(root)),
        "invalid OTS checkpoint"
    );
    // The pinned codec can panic on an overflowing variable-length integer.
    let file =
        std::panic::catch_unwind(|| DetachedTimestampFile::deserialize(&mut Reader::new(proof)))
            .map_err(|_| anyhow::anyhow!("invalid OTS encoding"))??;
    let heights = bitcoin(&file.timestamp)?;
    let has_bitcoin = !heights.is_empty();
    let accepted = policy::receipt(
        has_bitcoin,
        !has_bitcoin && pending(&file.timestamp).is_some(),
    );
    ensure!(
        policy::bound(
            file.file_hash_op == Op::Sha256,
            file.file_digest() == &Sha256::digest(root_text(root))[..],
            accepted.is_some(),
            upgraded,
            has_bitcoin
        ),
        "invalid OTS binding or classification"
    );
    Ok((file.timestamp, heights))
}

// verus-boundary 5d36e8020cb77670d35ac621ca371ded7e38a4669fc74b01b36a57fd14a4bbd2 Distinguish an absent optional SQLite store from a read error and never create files on GET.
fn open_readonly(path: &Path) -> Result<Option<Connection>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    Ok(Some(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?))
}

// verus-boundary 6ef995326913b5d0b5c437bcd84843a36e4679773cb48a3cdd7a83afc174f0d3 Copy the effective SQLite receipts in one primary-key range, bounded by the page and one lookahead row.
fn receipts(db: &Connection, first: i64, last: i64, limit: i64) -> Result<Vec<Receipt>> {
    let mut stmt = db.prepare(
        "SELECT s.size, root, calendar, upgraded, u.size IS NOT NULL, COALESCE(u.proof,s.proof)
         FROM submissions s LEFT JOIN upgrades u USING(size)
         WHERE s.size BETWEEN ?1 AND ?2 ORDER BY s.size DESC LIMIT ?3",
    )?;
    let mut rows = stmt.query([first, last, limit])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let direct: i64 = row.get(3)?;
        let later: bool = row.get(4)?;
        ensure!(direct == 0 || (direct == 1 && !later), "invalid OTS status");
        result.push(Receipt {
            size: row.get(0)?,
            root: row.get(1)?,
            calendar: row.get(2)?,
            upgraded: direct == 1 || later,
            proof: row.get(5)?,
        });
    }
    Ok(result)
}

// verus-boundary cce4094959eef669ab986c7a905873183668760bf982422bead1e10250389df1 Select an exact size or the largest SQLite primary key using the same effective proof as history.
fn receipt(db: &Connection, size: Option<i64>) -> Result<Option<Receipt>> {
    Ok(receipts(db, size.unwrap_or(i64::MIN), size.unwrap_or(i64::MAX), 1)?.pop())
}

#[derive(Deserialize)]
struct Page {
    limit: Option<u64>,
    before: Option<u64>,
}

// verus-boundary 50a812a9db4a69ea12c218ca83037a6b6431847786c71554a63191cb0ceb7534 Seek at the exclusive SQLite cursor, look ahead one size and resolve at most one extra proof for the global Bitcoin summary.
fn history(feed: &Feed, limit: u64, before: Option<u64>) -> Result<Value> {
    let guard = feed
        .history
        .read()
        .map_err(|_| anyhow::anyhow!("OTS index poisoned"))?;
    let state = guard.context("missing OTS index")?;
    if state.version == 0 {
        return Ok(json!({"anchors":[],"nextBefore":null,"latestBitcoin":null}));
    }
    let db = open_readonly(&feed.dir.join(DB))?.context("missing OTS database")?;
    let upper = before.map(i64::try_from).transpose()?.unwrap_or(i64::MAX);
    let mut page = receipts(&db, i64::MIN, upper - 1, i64::try_from(limit + 1)?)?;
    let next = if page.len() as u64 > limit {
        page.pop();
        page.last().map(|r| r.size)
    } else {
        None
    };
    let extra = match state.bitcoin {
        Some(size) if !page.iter().any(|r| r.size == size) => {
            Some(receipt(&db, Some(size))?.context("missing Bitcoin proof")?)
        }
        _ => None,
    };
    drop(guard);
    let log = open_readonly(&feed.dir.join("log.sqlite"))?;
    let mut anchors = Vec::new();
    let mut best = extra.as_ref().map(|r| r.row(log.as_ref())).transpose()?;
    for r in page {
        let row = r.row(log.as_ref())?;
        if Some(r.size) == state.bitcoin {
            best = Some(row.clone());
        }
        anchors.push(row);
    }
    Ok(json!({"anchors":anchors,"nextBefore":next,"latestBitcoin":best}))
}

// verus-boundary 486e1a26e352f50a0f5482dbeabc1529a38cb61df13d1d63f57018673b945900 Enforce page bounds on Axum query parameters and run blocking SQLite and OTS reads away from WebSocket tasks.
async fn list(State(feed): State<Feed>, Query(query): Query<Page>) -> Result<Response, StatusCode> {
    let limit = query.limit.unwrap_or(20);
    if !policy::page(limit, query.before.unwrap_or(1)) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let value = tokio::task::spawn_blocking(move || history(&feed, limit, query.before))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(value)).into_response())
}

// verus-boundary 35b4d34bebaeb6fb88a1af60d617353005a6e69775228094c05740db1ea941d2 Use size_ok to parse the route and encode the paired attachment or status JSON.
async fn download(
    State(feed): State<Feed>,
    Route(file): Route<String>,
) -> Result<Response, StatusCode> {
    let size = if file == "latest" {
        None
    } else {
        let n = file
            .strip_suffix(".ots")
            .or_else(|| file.strip_suffix(".txt"))
            .ok_or(StatusCode::NOT_FOUND)?;
        Some(
            n.parse::<u64>()
                .ok()
                .filter(|v| policy::size_ok(*v, v.to_string() == n))
                .ok_or(StatusCode::NOT_FOUND)?,
        )
    };
    let (r, version) = tokio::task::spawn_blocking(move || -> Result<_, StatusCode> {
        let guard = feed
            .history
            .read()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let state = guard.ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
        if state.version == 0 {
            return Err(StatusCode::NOT_FOUND);
        }
        let db = open_readonly(&feed.dir.join(DB))
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
        let r = receipt(&db, size.map(|n| n as i64))
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .ok_or(StatusCode::NOT_FOUND)?;
        drop(guard);
        r.validate()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        Ok((r, state.version))
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    if size.is_none() {
        return Ok((
            [(header::CACHE_CONTROL, "no-store")],
            Json(r.latest(version)),
        )
            .into_response());
    }
    let (suffix, mime, bytes) = if file.ends_with(".txt") {
        (
            "",
            "text/plain; charset=utf-8",
            root_text(&r.root).into_bytes(),
        )
    } else {
        (".ots", "application/octet-stream", r.proof)
    };
    let disposition = format!("attachment; filename=\"root-{}.txt{suffix}\"", r.size);
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_DISPOSITION, disposition.as_str()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}

// verus-boundary 969941b63db65b4a87de2e7254477a694b9950e24bf6e90ee7188cc2e387677d Register the OTS read route with Axum.
pub fn router(feed: &Feed) -> Router {
    Router::new()
        .route("/v1/anchors", get(list))
        .route("/v1/anchors/{file}", get(download))
        .with_state(feed.clone())
}
