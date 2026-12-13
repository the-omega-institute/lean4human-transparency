//! Detached OTS receipts are optional. Only the digest of root.txt leaves the service.
use crate::{anchor_policy as policy, merkle::valid_hash};
use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{Path as Route, State},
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
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    env,
    path::{Path, PathBuf},
    time::Duration,
};

const DB: &str = "anchors.sqlite";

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

// verus-boundary e9e702607d1f147aa45c8f4439e109930b9789eb72b633f97ed37c62aa8a6f79 Extract 32-byte Bitcoin attestations for the receipt classification.
fn bitcoin(tree: &Timestamp) -> bool {
    tree.all_attestations()
        .iter()
        .any(|(msg, a)| matches!(a, TimeAttestation::Bitcoin { .. }) && msg.len() == 32)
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

// verus-boundary c2ee97e58a1a096fb897ee23c3f3324d5f2260e93c3a82f60841ce0f9b50bbd3 Use append before sending SHA-256 and receipt before persisting the detached proof.
async fn submit(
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
    let upgraded = policy::receipt(bitcoin(&tree), pending(&tree).is_some())
        .context("no accepted OTS attestation")?;
    db.execute(
        "INSERT INTO submissions VALUES(?1,?2,?3,?4,?5)",
        params![size, root, pool, upgraded, encode(tree)?],
    )?;
    Ok(())
}

// verus-boundary e7ab5370f96d3ecc5a30dfcac01412b96fbf00810eeda72d862461602d8caccc Query the pending OTS commitment and append the new Bitcoin path in SQLite.
async fn upgrade(
    db: &mut Connection,
    size: i64,
    proof: &[u8],
    fetch: &impl AsyncFn(Request) -> Result<Option<Vec<u8>>>,
) -> Result<()> {
    let mut tree = DetachedTimestampFile::deserialize(&mut Reader::new(proof))?.timestamp;
    let (commitment, uri) = pending(&tree).context("missing OTS calendar")?;
    let url = format!("{uri}/timestamp/{}", hex::encode(&commitment));
    let Some(bytes) = fetch(request(Method::GET, &url)?).await? else {
        return Ok(());
    };
    let path = decode(&bytes, &commitment)?;
    if bitcoin(&path) {
        ensure!(attach(&mut tree, &path)?, "unbound OTS path");
        db.execute(
            "INSERT INTO upgrades VALUES(?1,?2)",
            params![size, encode(tree)?],
        )?;
    }
    Ok(())
}

// verus-boundary 28ce55f846bf21f1a2b28f090ea83779fc9ed46e35fb9c27dd492e90de1ed0b5 Select the OTS library pool and validate the checkpoint with size_ok before SQLite IO.
pub async fn sync_with(
    dir: &Path,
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
    let mut db = Connection::open(dir.join(DB))?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS submissions(
        size INTEGER PRIMARY KEY,root TEXT NOT NULL,calendar TEXT NOT NULL,
        upgraded INTEGER NOT NULL,proof BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS upgrades(
        size INTEGER PRIMARY KEY REFERENCES submissions(size),proof BLOB NOT NULL);",
    )?;
    let pending = db
        .prepare(
            "SELECT size,proof FROM submissions WHERE upgraded=0
         AND size NOT IN (SELECT size FROM upgrades) ORDER BY size",
        )?
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut result = submit(&mut db, i64::try_from(size)?, root, pool, &fetch).await;
    // Upgrade earlier checkpoints independently of this hour's submission.
    for (n, proof) in pending {
        result = result.and(upgrade(&mut db, n, &proof, &fetch).await);
    }
    result
}

// verus-boundary 4eb29f9beb6f6b0faf1dae2ea532364a608a0b7b18dc9fbd222b9a6bb73c5bfe Read optional OTS settings and construct the HTTPS client with redirects disabled.
pub async fn sync(dir: &Path, size: u64, root: &str) -> Result<()> {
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
    sync_with(dir, size, root, &pool, async |request| {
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

// verus-boundary 4a11d585326532dfe28ddc200eea3b90595be234a36f18b92490d7d8721bd96b Load a detached proof and its matching root using a read-only SQLite connection.
fn receipt(dir: &Path, size: Option<u64>) -> Result<Option<Receipt>> {
    let db = dir.join(DB);
    if !db.try_exists()? {
        return Ok(None);
    }
    let db = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    Ok(db
        .query_row(
            "SELECT size, root, calendar, upgraded OR u.proof IS NOT NULL,
        COALESCE(u.proof,s.proof) FROM submissions s LEFT JOIN upgrades u USING(size)
        WHERE size=COALESCE(?1,(SELECT MAX(size) FROM submissions))",
            [size.map(i64::try_from).transpose()?],
            |r| {
                Ok(Receipt {
                    size: r.get(0)?,
                    root: r.get(1)?,
                    calendar: r.get(2)?,
                    upgraded: r.get(3)?,
                    proof: r.get(4)?,
                })
            },
        )
        .optional()?)
}

// verus-boundary d5da0e8efb009406ef092f26b6a79433e6703621c2a67e7772764829ab48f9b1 Use size_ok to parse the route and encode the paired attachment or status JSON.
async fn download(
    State(dir): State<PathBuf>,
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
    let r = receipt(&dir, size)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    if size.is_none() {
        let status = if r.upgraded { "upgraded" } else { "pending" };
        return Ok((
            [(header::CACHE_CONTROL, "no-store")],
            Json(json!({
                "size":r.size,"root":r.root,"calendar":r.calendar,"status":status,
            })),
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

// verus-boundary 2a0d590a50b28044dd774fb24bf2d9bb2943b609dc72ef4347c8c805503edfb3 Register the OTS read route with Axum.
pub fn router(dir: PathBuf) -> Router {
    Router::new()
        .route("/v1/anchors/{file}", get(download))
        .with_state(dir)
}
