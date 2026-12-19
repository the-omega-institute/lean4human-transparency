use anyhow::{Result, bail};
use axum::{
    body::{Body, to_bytes},
    http::{self, StatusCode},
};
use futures_util::StreamExt;
use ots_client::ots::{
    notary::TimeAttestation,
    op::Op,
    serialize::{Reader, Writer},
    timestamp::{DetachedTimestampFile, Timestamp},
};
use reqwest::{Method, Request};
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::{Arc, Mutex};
use tokio::{
    net::{TcpListener, TcpStream},
    time::{Duration, timeout},
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use tower::ServiceExt;
use transparency::anchor::{Feed, router, sync_with};
use transparency::{ledger::Ledger, server};

const POOL: &str = "https://a.pool.opentimestamps.org";
const CALENDAR: &str = "https://alice.btc.calendar.opentimestamps.org";

fn root() -> String {
    "ab".repeat(32)
}

fn serialize(timestamp: &Timestamp) -> Vec<u8> {
    let mut writer = Writer::new();
    timestamp.serialize(&mut writer).unwrap();
    writer.into_bytes()
}

fn pending(uri: &str) -> Vec<u8> {
    let mut tree = Timestamp::new(vec![0; 32]);
    tree.add_op(Op::Sha256)
        .unwrap()
        .add_op(Op::Prepend(vec![1; 4]))
        .unwrap()
        .add_op(Op::Append(vec![2; 8]))
        .unwrap()
        .attestations
        .insert(TimeAttestation::Pending {
            uri: uri.to_owned(),
        });
    serialize(&tree)
}

fn upgrade() -> Vec<u8> {
    let mut tree = Timestamp::new(vec![0; 32]);
    tree.add_op(Op::Sha256)
        .unwrap()
        .attestations
        .insert(TimeAttestation::Bitcoin { height: 900000 });
    serialize(&tree)
}

async fn read(app: &axum::Router, file: &str) -> (http::response::Parts, Vec<u8>) {
    let request = http::Request::get(format!("/v1/anchors{file}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let (headers, body) = response.into_parts();
    (headers, to_bytes(body, 65536).await.unwrap().to_vec())
}

async fn request(dir: &Path, file: &str) -> (http::response::Parts, Vec<u8>) {
    read(&router(&Feed::open(dir)), file).await
}

async fn get(dir: &Path, file: &str) -> (http::response::Parts, Vec<u8>) {
    request(dir, &format!("/{file}")).await
}

async fn history(dir: &Path, query: &str) -> Value {
    let (parts, body) = request(dir, query).await;
    assert_eq!(parts.status, StatusCode::OK);
    assert_eq!(parts.headers["cache-control"], "no-store");
    serde_json::from_slice(&body).unwrap()
}

#[tokio::test]
async fn empty_history_and_invalid_pages_do_not_create_storage() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let empty = json!({"anchors":[],"nextBefore":null,"latestBitcoin":null});
    for valid in ["", "?limit=1", "?limit=20&before=1"] {
        assert_eq!(history(dir.path(), valid).await, empty);
    }
    for invalid in [
        "?limit=0",
        "?limit=21",
        "?limit=-1",
        "?limit=2&limit=3",
        "?before=-1",
        "?before=0",
        "?before=9007199254740992",
        "?before=a",
    ] {
        assert_eq!(
            request(dir.path(), invalid).await.0.status,
            StatusCode::BAD_REQUEST
        );
    }
    assert!(dir.path().read_dir()?.next().is_none());
    Ok(())
}

#[tokio::test]
async fn legacy_volume_pages_twenty_at_a_time_and_decodes_only_selected_proofs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let feed = Feed::open(dir.path());
    sync_with(&feed, 1, &root(), POOL, async |_| {
        Ok(Some(pending(CALENDAR)))
    })
    .await?;
    let db = Connection::open(dir.path().join("anchors.sqlite"))?;
    db.execute_batch("WITH RECURSIVE sizes(n) AS (SELECT 2 UNION ALL SELECT n+1 FROM sizes WHERE n<21)
        INSERT INTO submissions SELECT n,root,calendar,upgraded,proof FROM sizes,submissions WHERE size=1;")?;
    let first = history(dir.path(), "").await;
    assert_eq!(first["anchors"].as_array().unwrap().len(), 20);
    assert_eq!(first["anchors"][0]["size"], 21);
    assert_eq!(first["anchors"][19]["size"], 2);
    assert_eq!(first["nextBefore"], 2);
    assert_eq!(first["latestBitcoin"], Value::Null);
    let last = history(dir.path(), "?before=2").await;
    assert_eq!(last["anchors"].as_array().unwrap().len(), 1);
    assert_eq!(last["anchors"][0]["size"], 1);
    assert_eq!(last["nextBefore"], Value::Null);
    db.execute("UPDATE submissions SET proof=x'00' WHERE size=1", [])?;
    assert_eq!(history(dir.path(), "?limit=20").await, first);
    assert_eq!(
        request(dir.path(), "?before=2").await.0.status,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    Ok(())
}

#[tokio::test]
async fn existing_router_tracks_direct_and_late_paths_across_sparse_pages() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let feed = Feed::open(dir.path());
    let app = router(&feed);
    let mut tree = Timestamp::new(vec![0; 32]);
    tree.attestations
        .insert(TimeAttestation::Bitcoin { height: 21 });
    tree.attestations
        .insert(TimeAttestation::Litecoin { height: 5 });
    let child = tree.add_op(Op::Sha256)?;
    child
        .attestations
        .insert(TimeAttestation::Bitcoin { height: 21 });
    child
        .attestations
        .insert(TimeAttestation::Bitcoin { height: 20 });
    child
        .add_op(Op::Append(vec![1]))?
        .attestations
        .insert(TimeAttestation::Bitcoin { height: 6 });
    sync_with(&feed, 1, &root(), POOL, async |_| {
        Ok(Some(pending(CALENDAR)))
    })
    .await?;
    sync_with(&feed, 7, &root(), POOL, async |req| {
        Ok(Some(if req.method() == Method::POST {
            serialize(&tree)
        } else {
            upgrade()
        }))
    })
    .await?;
    sync_with(&feed, 13, &root(), POOL, async |_| {
        Ok(Some(pending(CALENDAR)))
    })
    .await?;
    let latest: Value = serde_json::from_slice(&read(&app, "/latest").await.1)?;
    assert_eq!(latest["historyVersion"], 4);
    assert_eq!(latest["status"], "pending");
    let page: Value = serde_json::from_slice(&read(&app, "?limit=2").await.1)?;
    assert_eq!(page["nextBefore"], 7);
    assert_eq!(page["anchors"][1], page["latestBitcoin"]);
    assert_eq!(page["latestBitcoin"]["bitcoinHeights"], json!([20, 21]));
    assert_eq!(page["latestBitcoin"]["recordedAt"], Value::Null);
    let old = history(dir.path(), "?before=7").await;
    assert_eq!(old["anchors"][0]["size"], 1);
    assert_eq!(old["anchors"][0]["bitcoinHeights"], json!([900000]));
    assert_eq!(old["latestBitcoin"], page["latestBitcoin"]);
    assert_eq!(old["nextBefore"], Value::Null);
    let last = history(dir.path(), "?before=1").await;
    assert_eq!(last["anchors"], json!([]));
    assert_eq!(last["latestBitcoin"], page["latestBitcoin"]);
    Ok(())
}

#[tokio::test]
async fn corrupt_proofs_fail_closed_without_exposing_bytes_or_contacting_calendar() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let feed = Feed::open(dir.path());
    sync_with(&feed, 1, &root(), POOL, async |_| {
        Ok(Some(pending(CALENDAR)))
    })
    .await?;
    let db = Connection::open(dir.path().join("anchors.sqlite"))?;
    let original = get(dir.path(), "1.ots").await.1;
    let mut trailing = original.clone();
    trailing.push(0);
    let mut wrong = original.clone();
    wrong[33] ^= 1;
    for proof in [vec![0], trailing, wrong] {
        db.execute("UPDATE submissions SET proof=?1", [proof])?;
        let app = router(&feed);
        for path in ["", "/latest", "/1.ots", "/1.txt"] {
            assert_eq!(
                read(&app, path).await.0.status,
                StatusCode::INTERNAL_SERVER_ERROR
            );
        }
        assert!(
            sync_with(&feed, 1, &root(), POOL, async |_| panic!(
                "unbound commitment"
            ))
            .await
            .is_err()
        );
    }
    db.execute("UPDATE submissions SET proof=?1, upgraded=1", [&original])?;
    assert_eq!(
        request(dir.path(), "").await.0.status,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    db.execute("UPDATE submissions SET upgraded=0", [])?;
    sync_with(&feed, 2, &root(), POOL, async |req| {
        Ok(Some(if req.method() == Method::POST {
            pending(CALENDAR)
        } else {
            upgrade()
        }))
    })
    .await?;
    db.execute("UPDATE upgrades SET proof=?1", [&original])?;
    assert_eq!(
        request(dir.path(), "?limit=1").await.0.status,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        get(dir.path(), "1.ots").await.0.status,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(get(dir.path(), "2.ots").await.0.status, StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn history_keeps_prior_version_on_failed_sqlite_write_and_rejects_unsafe_height() -> Result<()>
{
    let dir = tempfile::tempdir()?;
    let feed = Feed::open(dir.path());
    let mut bad = Timestamp::new(vec![0; 32]);
    bad.attestations.insert(TimeAttestation::Bitcoin {
        height: 9007199254740992,
    });
    assert!(
        sync_with(&feed, 1, &root(), POOL, async |_| Ok(Some(serialize(&bad))))
            .await
            .is_err()
    );
    assert_eq!(
        history(dir.path(), "").await,
        json!({"anchors":[],"latestBitcoin":null,"nextBefore":null})
    );
    sync_with(&feed, 1, &root(), POOL, async |_| {
        Ok(Some(pending(CALENDAR)))
    })
    .await?;
    let watch = feed.subscribe();
    let db = Connection::open(dir.path().join("anchors.sqlite"))?;
    db.execute_batch("CREATE TRIGGER reject BEFORE INSERT ON upgrades BEGIN SELECT RAISE(ABORT,'disk error'); END")?;
    assert!(
        sync_with(&feed, 1, &root(), POOL, async |_| Ok(Some(upgrade())))
            .await
            .is_err()
    );
    assert!(!watch.has_changed()?);
    assert_eq!(watch.borrow().as_ref().unwrap()["historyVersion"], 1);
    assert_eq!(history(dir.path(), "").await["latestBitcoin"], Value::Null);
    db.execute_batch("DROP TRIGGER reject")?;
    sync_with(&feed, 1, &root(), POOL, async |_| Ok(Some(upgrade()))).await?;
    assert_eq!(watch.borrow().as_ref().unwrap()["historyVersion"], 2);
    assert_eq!(
        *watch.borrow(),
        *Feed::open(dir.path()).subscribe().borrow()
    );
    Ok(())
}

async fn frame(socket: &mut WebSocketStream<MaybeTlsStream<TcpStream>>) -> Result<Value> {
    let message = timeout(Duration::from_secs(2), socket.next())
        .await?
        .unwrap()?;
    Ok(serde_json::from_str(message.to_text()?)?)
}

#[tokio::test]
async fn live_checkpoint_precedes_receipt_and_reconnect_catches_up() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let log = Arc::new(Mutex::new(Ledger::open(dir.path())?));
    let feed = Feed::open(dir.path());
    let app = server::router(log.clone(), dir.path().into())
        .merge(router(&feed))
        .merge(server::live(
            log.lock().unwrap().subscribe(),
            feed.subscribe(),
        ));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("ws://{}/v1/ws", listener.local_addr()?);
    let (stop, done) = tokio::sync::oneshot::channel();
    let service = axum::serve(listener, app).with_graceful_shutdown(async { done.await.unwrap() });
    let client = async {
        let (mut socket, _) = connect_async(&url).await?;
        let empty = log.lock().unwrap().checkpoint(None)?;
        assert_eq!(
            frame(&mut socket).await?,
            json!({"checkpoint":empty,"anchor":null})
        );
        log.lock().unwrap().append("first", &json!(1))?;
        let first = log.lock().unwrap().checkpoint(None)?;
        assert_eq!(
            frame(&mut socket).await?,
            json!({"checkpoint":first,"anchor":null})
        );
        log.lock().unwrap().append("first", &json!(1))?;
        assert!(log.lock().unwrap().append("first", &json!(2)).is_err());
        sync_with(&feed, 1, &first.root, POOL, async |_| {
            Ok(Some(pending(CALENDAR)))
        })
        .await?;
        let receipt: Value = serde_json::from_slice(&get(dir.path(), "latest").await.1)?;
        assert_eq!(receipt["status"], "pending");
        assert_eq!(
            frame(&mut socket).await?,
            json!({"checkpoint":first,"anchor":receipt})
        );
        log.lock().unwrap().append("second", &json!(2))?;
        let second = log.lock().unwrap().checkpoint(None)?;
        assert_eq!(
            frame(&mut socket).await?,
            json!({"checkpoint":second,"anchor":receipt})
        );
        let mut slow_receipts = feed.subscribe();
        sync_with(&feed, 2, &second.root, POOL, async |req| {
            Ok((req.method() == Method::POST).then(|| pending(CALENDAR)))
        })
        .await?;
        let mut newer = frame(&mut socket).await?;
        assert_eq!(newer["anchor"]["historyVersion"], 2);
        let stamped: Value = serde_json::from_str(
            log.lock().unwrap().entries(1, 1, "")?["entries"][0]["entry"]
                .as_str()
                .unwrap(),
        )?;
        sync_with(&feed, 2, &second.root, POOL, async |req| {
            assert_eq!(req.method(), Method::GET);
            let digest = Sha256::digest(format!("{}\n", first.root));
            let commitment = [&[1; 4][..], &Sha256::digest(digest)[..], &[2; 8][..]].concat();
            Ok(req
                .url()
                .path()
                .ends_with(&hex::encode(commitment))
                .then(upgrade))
        })
        .await?;
        newer["anchor"]["historyVersion"] = json!(3);
        assert_eq!(frame(&mut socket).await?, newer);
        let proof: Value = serde_json::from_slice(&get(dir.path(), "latest").await.1)?;
        assert_eq!(proof["status"], "pending");
        assert_eq!(slow_receipts.borrow_and_update().as_ref(), Some(&proof));
        assert!(!slow_receipts.has_changed()?);
        let page = history(dir.path(), "?limit=1").await;
        assert_eq!(page["nextBefore"], 2);
        assert_eq!(page["anchors"][0]["bitcoinHeights"], json!([]));
        assert_eq!(
            page["latestBitcoin"],
            json!({"size":1,"root":first.root,"calendar":POOL,
            "status":"upgraded","bitcoinHeights":[900000],"recordedAt":stamped["recordedAt"]})
        );
        let older = history(dir.path(), "?limit=1&before=2").await;
        assert_eq!(
            older,
            json!({"anchors":[page["latestBitcoin"]],"latestBitcoin":page["latestBitcoin"],"nextBefore":null})
        );
        socket.close(None).await?;
        let mut slow = log.lock().unwrap().subscribe();
        for i in 3..=20 {
            log.lock().unwrap().append(&i.to_string(), &json!(i))?;
        }
        let latest = log.lock().unwrap().checkpoint(None)?;
        assert_eq!(*slow.borrow_and_update(), latest);
        assert!(!slow.has_changed()?);
        let (mut socket, _) = connect_async(&url).await?;
        assert_eq!(
            frame(&mut socket).await?,
            json!({"checkpoint":latest,"anchor":proof})
        );
        socket.close(None).await?;
        Ok::<(), anyhow::Error>(())
    };
    let (result, served) = tokio::join!(
        async {
            let result = client.await;
            stop.send(()).unwrap();
            result
        },
        async { service.await }
    );
    served?;
    result
}

#[tokio::test]
async fn publish_pending_before_older_upgrade_and_keep_latest_on_restart() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let dir = folder.path();
    let feed = Feed::open(dir);
    sync_with(&feed, 1, &root(), POOL, async |_| {
        Ok(Some(pending(CALENDAR)))
    })
    .await?;
    let live = std::cell::RefCell::new(feed.subscribe());
    let original = get(dir, "1.ots").await.1;
    let second = "bb".repeat(32);
    sync_with(&feed, 2, &second, POOL, async |req: Request| {
        if req.method() == Method::POST {
            return Ok(Some(pending(CALENDAR)));
        }
        let mut live = live.borrow_mut();
        assert!(live.has_changed()?);
        let current = live.borrow_and_update();
        let current = current.as_ref().unwrap();
        assert_eq!(current["size"], 2);
        assert_eq!(current["status"], "pending");
        assert_eq!(current["historyVersion"], 2);
        Ok(Some(upgrade()))
    })
    .await?;
    assert_ne!(get(dir, "1.ots").await.1, original);
    assert!(live.into_inner().has_changed()?);
    let latest: Value = serde_json::from_slice(&get(dir, "latest").await.1)?;
    assert_eq!(latest["historyVersion"], 3);
    assert_eq!(latest["root"], second);
    assert_eq!(Feed::open(dir).subscribe().borrow().as_ref(), Some(&latest));
    Ok(())
}

#[tokio::test]
async fn downloads_are_paired_and_idempotent_and_upgrade_the_nested_commitment() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let dir = folder.path();
    let feed = Feed::open(dir);
    let text = format!("{}\n", root());
    let digest = Sha256::digest(text.as_bytes());
    assert_eq!(get(dir, "latest").await.0.status, StatusCode::NOT_FOUND);

    sync_with(&feed, 829, &root(), POOL, async |req: Request| {
        assert_eq!(req.method(), Method::POST);
        assert_eq!(req.url().as_str(), format!("{POOL}/digest"));
        assert_eq!(req.headers()["accept"], "application/vnd.opentimestamps.v1");
        assert_eq!(req.body().unwrap().as_bytes().unwrap(), &digest[..]);
        Ok(Some(pending(CALENDAR)))
    })
    .await?;
    let latest: serde_json::Value = serde_json::from_slice(&get(dir, "latest").await.1)?;
    assert_eq!(latest["status"], "pending");
    assert_eq!(latest["size"], 829);
    assert_eq!(latest["root"], root());
    assert_eq!(latest["calendar"], POOL);
    let (headers, downloaded) = get(dir, "829.txt").await;
    assert_eq!(
        headers.headers["content-disposition"],
        "attachment; filename=\"root-829.txt\""
    );
    assert_eq!(downloaded, text.as_bytes());
    let (headers, original) = get(dir, "829.ots").await;
    assert_eq!(
        headers.headers["content-disposition"],
        "attachment; filename=\"root-829.txt.ots\""
    );
    let proof = DetachedTimestampFile::deserialize(&mut Reader::new(&original))?;
    assert_eq!(proof.file_hash_op, Op::Sha256);
    assert_eq!(proof.file_digest(), &digest[..]);
    // The calendar can prepend time and append a nonce to the aggregate.
    let commitment = [&[1; 4][..], &Sha256::digest(digest)[..], &[2; 8][..]].concat();
    let url = format!("{CALENDAR}/timestamp/{}", hex::encode(&commitment));
    sync_with(&feed, 829, &root(), POOL, async |req: Request| {
        assert_eq!(req.method(), Method::GET);
        assert_eq!(req.url().as_str(), url);
        Ok(None)
    })
    .await?;
    assert_eq!(get(dir, "829.ots").await.1, original);

    sync_with(&feed, 829, &root(), POOL, async |req: Request| {
        assert_eq!(req.url().as_str(), url);
        Ok(Some(upgrade()))
    })
    .await?;
    let latest: serde_json::Value = serde_json::from_slice(&get(dir, "latest").await.1)?;
    assert_eq!(latest["status"], "upgraded");
    let upgraded = get(dir, "829.ots").await.1;
    let proof = DetachedTimestampFile::deserialize(&mut Reader::new(&upgraded))?;
    assert_eq!(proof.file_digest(), &digest[..]);
    assert!(
        proof
            .timestamp
            .all_attestations()
            .iter()
            .any(
                |(message, attestation)| *message == &Sha256::digest(&commitment)[..]
                    && matches!(attestation, TimeAttestation::Bitcoin { height: 900000 })
            )
    );
    sync_with(&feed, 829, &root(), POOL, async |_| panic!("resubmission")).await?;
    assert!(
        sync_with(&feed, 829, &"cd".repeat(32), POOL, async |_| panic!(
            "conflicting root"
        ))
        .await
        .is_err()
    );
    assert_eq!(get(dir, "829.ots").await.1, upgraded);
    Ok(())
}

#[tokio::test]
async fn failed_submissions_cannot_replace_history_or_prevent_older_upgrades() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let dir = folder.path();
    let feed = Feed::open(dir);
    assert!(
        sync_with(&feed, 1, &root(), POOL, async |_| bail!("offline"))
            .await
            .is_err()
    );
    let mut trailing = pending(CALENDAR);
    trailing.push(0);
    for invalid in [
        trailing,
        vec![0],
        pending("https://127.0.0.1"),
        pending("https://alice.btc.calendar.opentimestamps.org.other"),
    ] {
        assert!(
            sync_with(&feed, 1, &root(), POOL, async |_| Ok(Some(invalid.clone())))
                .await
                .is_err()
        );
    }
    assert_eq!(get(dir, "latest").await.0.status, StatusCode::NOT_FOUND);
    sync_with(&feed, 1, &root(), POOL, async |_| {
        Ok(Some(pending(CALENDAR)))
    })
    .await?;
    let original = get(dir, "1.ots").await.1;
    assert!(
        sync_with(&feed, 1, &root(), POOL, async |_| bail!("calendar offline"))
            .await
            .is_err()
    );
    assert_eq!(get(dir, "1.ots").await.1, original);
    assert!(
        sync_with(&feed, 2, &"bb".repeat(32), POOL, async |req: Request| {
            if req.method() == Method::GET {
                Ok(Some(upgrade()))
            } else {
                bail!("pool offline")
            }
        })
        .await
        .is_err()
    );
    assert_ne!(get(dir, "1.ots").await.1, original);
    assert_eq!(get(dir, "2.ots").await.0.status, StatusCode::NOT_FOUND);
    for invalid in [
        "1",
        "0.txt",
        "01.ots",
        "1.ots.txt",
        "18446744073709551615.ots",
    ] {
        assert_eq!(get(dir, invalid).await.0.status, StatusCode::NOT_FOUND);
    }
    Ok(())
}
