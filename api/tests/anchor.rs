use anyhow::{Result, bail};
use axum::{
    body::{Body, to_bytes},
    http::{self, StatusCode},
};
use ots_client::ots::{
    notary::TimeAttestation,
    op::Op,
    serialize::{Reader, Writer},
    timestamp::{DetachedTimestampFile, Timestamp},
};
use reqwest::{Method, Request};
use sha2::{Digest, Sha256};
use std::path::Path;
use tower::ServiceExt;
use transparency::anchor::{router, sync_with};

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

async fn get(dir: &Path, file: &str) -> (http::response::Parts, Vec<u8>) {
    let request = http::Request::get(format!("/v1/anchors/{file}"))
        .body(Body::empty())
        .unwrap();
    let response = router(dir.into()).oneshot(request).await.unwrap();
    let (headers, body) = response.into_parts();
    (headers, to_bytes(body, 65536).await.unwrap().to_vec())
}

#[tokio::test]
async fn downloads_are_paired_and_idempotent_and_upgrade_the_nested_commitment() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let dir = folder.path();
    let text = format!("{}\n", root());
    let digest = Sha256::digest(text.as_bytes());
    assert_eq!(get(dir, "latest").await.0.status, StatusCode::NOT_FOUND);

    sync_with(dir, 829, &root(), POOL, async |req: Request| {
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
    sync_with(dir, 829, &root(), POOL, async |req: Request| {
        assert_eq!(req.method(), Method::GET);
        assert_eq!(req.url().as_str(), url);
        Ok(None)
    })
    .await?;
    assert_eq!(get(dir, "829.ots").await.1, original);

    sync_with(dir, 829, &root(), POOL, async |req: Request| {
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
    sync_with(dir, 829, &root(), POOL, async |_| panic!("resubmission")).await?;
    assert!(
        sync_with(dir, 829, &"cd".repeat(32), POOL, async |_| panic!(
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
    assert!(
        sync_with(dir, 1, &root(), POOL, async |_| bail!("offline"))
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
            sync_with(dir, 1, &root(), POOL, async |_| Ok(Some(invalid.clone())))
                .await
                .is_err()
        );
    }
    assert_eq!(get(dir, "latest").await.0.status, StatusCode::NOT_FOUND);
    sync_with(dir, 1, &root(), POOL, async |_| Ok(Some(pending(CALENDAR)))).await?;
    let original = get(dir, "1.ots").await.1;
    assert!(
        sync_with(dir, 1, &root(), POOL, async |_| bail!("calendar offline"))
            .await
            .is_err()
    );
    assert_eq!(get(dir, "1.ots").await.1, original);
    assert!(
        sync_with(dir, 2, &"bb".repeat(32), POOL, async |req: Request| {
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
