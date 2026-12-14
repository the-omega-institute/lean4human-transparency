use serde_json::json;
use tempfile::tempdir;
use transparency::{ledger::Ledger, merkle::*};

#[test]
fn public_json_requires_successful_http_status() {
    for code in [100, 199, 200, 299, 300, 302, 307, 400, 500] {
        assert_eq!(
            transparency::policy::source_status(code),
            (200..300).contains(&code)
        );
    }
}

#[test]
fn history_and_every_prefix_are_stable() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let mut log = Ledger::open(dir.path())?;

    for index in 0..18 {
        let id = format!("demo:{index}");
        assert_eq!(log.append(&id, &json!({"n":index}))?, index);
        assert_eq!(log.append(&id, &json!({"n":index}))?, index);
        assert!(log.append(&id, &json!(false)).is_err());
    }
    let last = log.checkpoint(None)?;
    drop(log);
    let log = Ledger::open(dir.path())?;
    assert_eq!(log.checkpoint(None)?, last);

    for size in 0..=18 {
        for i in 0..=size {
            assert!(verify(
                &log.consistency(i, size)?,
                &log.checkpoint(Some(i))?
            ));
            if i < size {
                let mut proof = log.inclusion(i, size)?;
                assert!(verify(&proof, &log.checkpoint(Some(size))?));
                if let Proof::Inclusion { entry, .. } = &mut proof {
                    entry.push('!');
                }
                assert!(!verify(&proof, &log.checkpoint(Some(size))?));
            }
        }
    }
    Ok(())
}

#[test]
fn checkpoint_failure_rolls_back_and_corruption_never_resets() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let mut log = Ledger::open(dir.path())?;
    let db = rusqlite::Connection::open(dir.path().join("log.sqlite"))?;
    let mut committed = log.subscribe();
    db.execute_batch(
        "CREATE TRIGGER fault BEFORE INSERT ON checkpoints BEGIN SELECT RAISE(ABORT,'fault'); END",
    )?;
    assert!(log.append("a", &json!(1)).is_err());
    assert!(!committed.has_changed()?);
    assert_eq!(log.checkpoint(None)?.size, 0);
    db.execute_batch("DROP TRIGGER fault")?;
    assert_eq!(log.append("a", &json!(1))?, 0);
    assert_eq!(*committed.borrow_and_update(), log.checkpoint(None)?);
    assert_eq!(log.append("a", &json!(1))?, 0);
    assert!(log.append("a", &json!(2)).is_err());
    assert!(!committed.has_changed()?);
    for table in ["entries", "nodes", "checkpoints"] {
        for sql in [
            format!("DELETE FROM {table}"),
            format!("UPDATE {table} SET rowid=rowid"),
        ] {
            assert!(
                db.execute_batch(&sql)
                    .unwrap_err()
                    .to_string()
                    .contains("immutable")
            );
        }
    }
    drop(log);
    db.execute_batch("DROP TRIGGER entries_update; UPDATE entries SET entry='{}'")?;
    assert!(Ledger::open(dir.path()).is_err());
    Ok(())
}

use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;
use transparency::server::{Shared, router};

#[tokio::test]
async fn read_only_routes_and_web_assets() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let log: Shared = Arc::new(Mutex::new(Ledger::open(dir.path())?));
    for name in ["first", "Other", "FIRST-2"] {
        log.lock().unwrap().append(name, &json!({"tag":name}))?;
    }
    let dist = dir.path().join("dist");
    std::fs::create_dir_all(dist.join("assets"))?;
    std::fs::write(dist.join("index.html"), "app")?;
    let app = router(log.clone(), dist);
    for (uri, accept, code) in [
        ("/", "*/*", 200),
        ("/", "text/html", 200),
        ("/explorer/", "*/*", 200),
        ("/explorer", "text/html", 200),
        ("/", "text/html;q=0", 200),
        ("/assets/../log.sqlite", "*/*", 404),
        ("/assets/%2e%2e%2flog.sqlite", "*/*", 404),
        ("/v1/snapshot/1?limit=2", "*/*", 200),
        ("/v1/checkpoint/2", "*/*", 200),
        ("/v1/inclusion/3/3", "*/*", 404),
        ("/v1/consistency/3/2", "*/*", 404),
        ("/v1/entries?limit=101", "*/*", 400),
        ("/v1/entries?q=query&q=more", "*/*", 400),
        ("/v1/entries?before=-1", "*/*", 400),
        ("/v1/entries?before=9007199254740992", "*/*", 400),
        ("/v1/entries?limit=0", "*/*", 400),
        ("/v1/entries?q=%00", "*/*", 400),
        ("/v1/entries?unknown=x", "*/*", 400),
        ("/v1/entries?q=first&limit=1", "*/*", 200),
        ("/v1/entries?before=2&q=first", "*/*", 200),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::get(uri)
                    .header("accept", accept)
                    .body(Body::empty())?,
            )
            .await?;
        assert_eq!(response.status(), code, "{uri}");
        let html = accept == "text/html" || uri == "/explorer/";
        if code == 200 {
            assert_eq!(
                response.headers()["cache-control"],
                if html { "no-cache" } else { "no-store" }
            );
            assert_eq!(
                response.headers()["content-type"],
                if html {
                    "text/html; charset=utf-8"
                } else {
                    "application/json"
                }
            );
            assert_eq!(response.headers()["vary"], "Accept");
        }
        let bytes = to_bytes(response.into_body(), 10_000).await?;
        if html {
            assert_eq!(bytes, "app")
        }
        if uri.starts_with("/v1/entries") && code == 200 {
            let result: serde_json::Value = serde_json::from_slice(&bytes)?;
            let index = if uri.contains("before") { 0 } else { 2 };
            assert_eq!(result["entries"][0]["index"], index);
            if let Proof::Inclusion { entry, .. } = log.lock().unwrap().inclusion(index, 3)? {
                assert_eq!(result["entries"][0]["entry"], entry)
            }
            assert_eq!(
                result["nextBefore"],
                if index == 0 { json!(null) } else { json!(2) }
            );
        }
    }
    assert_eq!(
        app.oneshot(Request::post("/").body(Body::empty())?)
            .await?
            .status(),
        405
    );
    Ok(())
}

#[tokio::test]
async fn fingerprinted_assets_and_fresh_html() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let log: Shared = Arc::new(Mutex::new(Ledger::open(dir.path())?));
    let dist = dir.path().join("dist");
    let assets = dist.join("assets");
    std::fs::create_dir_all(&assets)?;
    let app = router(log, dist.clone());
    for (path, name, mime) in [
        ("/", "index-aB0_Xy-z.js", "text/javascript; charset=utf-8"),
        (
            "/explorer/",
            "index-1B_4-xyZ.css",
            "text/css; charset=utf-8",
        ),
        (
            "/",
            "proof-worker--zY9Q43_.js",
            "text/javascript; charset=utf-8",
        ),
    ] {
        std::fs::write(dist.join("index.html"), name)?;
        std::fs::write(assets.join(name), name)?;
        let html = app
            .clone()
            .oneshot(
                Request::get(path)
                    .header("accept", "text/html")
                    .body(Body::empty())?,
            )
            .await?;
        assert_eq!(html.headers()["cache-control"], "no-cache");
        assert_eq!(to_bytes(html.into_body(), 1024).await?, name);
        let response = app
            .clone()
            .oneshot(Request::get(format!("/assets/{name}")).body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), 200, "{name}");
        assert_eq!(response.headers()["content-type"], mime);
        assert_eq!(
            response.headers()["cache-control"],
            "public, max-age=31536000, immutable"
        );
        assert_eq!(response.headers()["x-content-type-options"], "nosniff");
        assert_eq!(to_bytes(response.into_body(), 1024).await?, name);
    }
    Ok(())
}

#[tokio::test]
async fn rejects_existing_unversioned_invalid_or_escaping_assets() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let log: Shared = Arc::new(Mutex::new(Ledger::open(dir.path())?));
    let dist = dir.path().join("dist");
    let assets = dist.join("assets");
    std::fs::create_dir_all(assets.join("nested"))?;
    let app = router(log, dist.clone());
    for name in [
        "style.css",
        "log_web.js",
        "log_web_bg.wasm",
        "index-1234567.js",
        "index-123456789.js",
        "-12345678.js",
        "index-12345678.js.map",
        "index-12345678.wasm",
        "index-12345678.html",
        "index-1234.678.css",
        "index-12345%67.js",
        "index-12345678.JS",
        "nested/index-12345678.js",
        "../index-12345678.js",
        "%2e%2e%2findex-12345678.js",
    ] {
        std::fs::write(assets.join(name), "must not be served")?;
        let response = app
            .clone()
            .oneshot(Request::get(format!("/assets/{name}")).body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), 404, "{name}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            dir.path().join("log.sqlite"),
            assets.join("index-abcdefgh.js"),
        )?;
        let response = app
            .oneshot(Request::get("/assets/index-abcdefgh.js").body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), 404);
    }
    Ok(())
}

use std::collections::VecDeque;
use transparency::plugins::{PLUGINS, PageFuture, Plugin, Source};

struct Pages(Mutex<VecDeque<serde_json::Value>>);
impl Source for Pages {
    fn subscribe<'a>(
        &'a self,
        _: &'static str,
        _: &'a tokio::sync::watch::Sender<serde_json::Value>,
    ) -> transparency::plugins::Collection<'a> {
        panic!("a one-shot scan only uses HTTP")
    }
    fn get(&self, path: String) -> PageFuture<'_> {
        Box::pin(async move {
            let mut pages = self.0.lock().unwrap();
            let next = pages.pop_front().unwrap();
            assert_eq!(next["path"], path);
            anyhow::ensure!(next["page"] != json!(null), "offline");
            Ok(next["page"].clone())
        })
    }
}
#[tokio::test]
async fn source_identity_fields_and_recovery() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let log = Arc::new(Mutex::new(Ledger::open(dir.path())?));
    let first = json!({"path":"/api/v1/problems?tag.status=proved&tag.status=disproved&limit=50",
        "page":{"problems":[{"problemId":"L4H-10","status":"proved"}],"nextBefore":null}});
    let sha = "a".repeat(40);
    let citation = json!({"proofSha":sha,"runId":"23","pullRequestNumber":"12","runAttempt":1,"author":"private"});
    let detail = json!({"path":"/api/v1/problems/L4H-10","page":{"problemId":"L4H-10","target":{"digest":"0".repeat(64)},
        "repository":{"id":"22"},"proofs":[citation],"disproofs":[],"nextProofBefore":sha,"nextDisproofBefore":null}});
    let mut tail = detail.clone();
    tail["path"] = json!(format!("/api/v1/problems/L4H-10?proofBefore={sha}"));
    tail["page"]["proofs"][0]["proofSha"] = json!("9".repeat(40));
    tail["page"]["nextProofBefore"] = json!(null);
    let mut failed = tail.clone();
    failed["page"] = json!(null);
    let mut late = detail.clone();
    let mut newer = citation.clone();
    newer["proofSha"] = json!("d".repeat(40));
    late["page"]["proofs"] = json!([newer, citation]);
    let pages = Pages(Mutex::new(
        [first.clone(), detail, failed, first, late, tail].into(),
    ));
    assert!(PLUGINS[0].scan(&pages, &log).await.is_err());
    assert_eq!(log.lock().unwrap().checkpoint(None)?.size, 2);
    PLUGINS[0].scan(&pages, &log).await?;
    assert_eq!(log.lock().unwrap().checkpoint(None)?.size, 6);
    assert!(
        !log.lock()
            .unwrap()
            .entries(6, 10, "")?
            .to_string()
            .contains("private")
    );
    let plugins = [
        Plugin {
            url_env: "MOCK_URL",
            name: "wrong",
            follow: None,
            collect: |_, sink| {
                Box::pin(async move { sink.append("lean4human:other", &json!(true)) })
            },
        },
        Plugin {
            url_env: "MOCK_URL",
            name: "independent",
            follow: None,
            collect: |_, sink| Box::pin(async move { sink.append("independent:2", &json!(true)) }),
        },
    ];
    assert!(plugins[0].scan(&pages, &log).await.is_err());
    plugins[1].scan(&pages, &log).await?;
    assert_eq!(log.lock().unwrap().checkpoint(None)?.size, 7);
    Ok(())
}

#[test]
fn pages_at_fixed_size_survive_concurrent_additions_and_reject_splicing() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let mut log = Ledger::open(dir.path())?;
    for i in 0..13 {
        log.append(&i.to_string(), &json!({"i":i}))?;
    }
    let pinned = log.checkpoint(None)?;
    let mut pages = vec![serde_json::from_value::<Snapshot>(log.snapshot(13, 0, 7)?)?];
    log.append("extra", &json!("extra"))?;
    assert_eq!(pages[0].next_start, Some(7));
    pages.push(serde_json::from_value(log.snapshot(13, 7, 7)?)?);
    assert!(verify_snapshot(&pages, &pinned));
    assert!(!verify_snapshot(&pages[..1], &pinned));
    assert!(!verify_snapshot(&pages, &log.checkpoint(None)?));
    pages[1].entries[0].entry.push('!');
    assert!(!verify_snapshot(&pages, &pinned));
    assert!(log.snapshot(13, 14, 100).is_err());
    assert!(log.snapshot(13, 0, 1001).is_err());
    assert!(log.snapshot(13, 0, 0).is_err());
    Ok(())
}

// SHA-256 vectors from transparency-dev/merkle v0.0.2 testonly/constants.go.
#[test]
fn independent_seven_leaf_rfc9162_path() {
    let checkpoint = Checkpoint {
        size: 7,
        root: "ddb89be403809e325750d3d263cd78929c2942b7942a34b77e122c9594a74c8c".into(),
    };
    let four = "d37ee418976dd95753c1c73862b9398fa2a2cf9b4ff0fdfe8b30cd95209614b7".to_owned();
    let mut proof = Proof::Inclusion {
        checkpoint: checkpoint.clone(),
        index: 4,
        entry: "01".into(),
        path: vec![leaf("@ABC"), leaf("PQRSTUVW"), four],
    };
    assert!(verify(&proof, &checkpoint));
    assert_eq!(trace(&proof).last().unwrap().2, checkpoint.root);
    if let Proof::Inclusion { path, .. } = &mut proof {
        path.push(leaf("extra"));
    }
    assert!(!verify(&proof, &checkpoint));
}

#[tokio::test]
async fn observations_preserve_old_leaves_and_track_reversions() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let mut log = Ledger::open(dir.path())?;
    let digest = "1".repeat(64);
    let sha = "a".repeat(40);
    let event = format!("lean4human:22:{digest}:{sha}");
    log.append(
        &event,
        &json!({"problemId":"L4H-10","repositoryId":"22","targetDigest":digest,
        "proofSha":sha,"verdict":"proved","runId":"23","runAttempt":1,"pullRequestNumber":"12"}),
    )?;
    let pinned = log.checkpoint(None)?;
    let log = Arc::new(Mutex::new(log));
    let catalog = json!({"path":"/api/v1/problems?tag.status=proved&tag.status=disproved&limit=50",
        "page":{"problems":[{"problemId":"L4H-10","status":"proved"}],"nextBefore":null}});
    let detail = json!({"path":"/api/v1/problems/L4H-10","page":{
        "problemId":"L4H-10","title":"Prime example","source":"Reference","leanStatement":"theorem p : True",
        "publishedAt":"2026-01-01T00:00:00Z",
        "target":{"digest":digest,"baselineSha":"b".repeat(40),"id":"p"},
        "repository":{"id":"22","url":"https://github.com/example/problem"},
        "proofs":[{"proofSha":sha,"runId":"23","runAttempt":1,"pullRequestNumber":"12",
                "pullRequestCreatedAt":"2026-01-02T00:00:00Z","author":{"githubId":"42","login":"public","email":"private"},
                "commitUrl":"https://github.com/other/wrong","runUrl":"http://invalid.example"}],
        "acceptedSolution":{"pullRequestNumber":"14","mergeSha":"d".repeat(40),"githubId":"43","login":"other"},
        "disproofs":[],"nextProofBefore":null,"nextDisproofBefore":null}});
    let mut missing = detail.clone();
    let page = &mut missing["page"];
    page["acceptedSolution"] = json!(null);
    page["repository"]["url"] = json!("https://user@github.com/test/repo");
    page["proofs"][0] =
        json!({"proofSha":sha,"runId":null,"runAttempt":null,"pullRequestNumber":null});
    let mut changed = detail.clone();
    changed["page"]["proofs"][0]["runAttempt"] = json!(2);
    let mut conflict = detail.clone();
    conflict["page"]["disproofs"] = conflict["page"]["proofs"].take();
    conflict["page"]["proofs"] = json!([]);
    for (page, expected, ok) in [
        (detail.clone(), 2, true),
        (detail.clone(), 2, true),
        (changed, 3, true),
        (missing, 4, true),
        (detail, 5, true),
        (conflict, 5, false),
    ] {
        let pages = Pages(Mutex::new([catalog.clone(), page].into()));
        assert_eq!(PLUGINS[0].scan(&pages, &log).await.is_ok(), ok);
        assert_eq!(log.lock().unwrap().checkpoint(None)?.size, expected);
    }
    let ledger = log.lock().unwrap();
    assert_eq!(ledger.checkpoint(Some(1))?, pinned);
    assert!(verify(&ledger.consistency(1, 5)?, &pinned));
    let records: Snapshot = serde_json::from_value(ledger.snapshot(5, 0, 10)?)?;
    assert!(verify_snapshot(
        std::slice::from_ref(&records),
        &ledger.checkpoint(None)?
    ));
    let observations = records.entries[1..]
        .iter()
        .map(|row| serde_json::from_str::<serde_json::Value>(&row.entry))
        .collect::<Result<Vec<_>, _>>()?;
    assert_ne!(observations[0]["id"], observations[3]["id"]);
    let data = &observations[0]["data"];
    assert_eq!(data, &observations[3]["data"]);
    assert_eq!(data["schemaVersion"], 1);
    assert_eq!(data["type"], "proof.observed");
    assert_eq!(data["relatedId"], event);
    let display = &data["presentation"];
    assert_eq!(display["title"], "Prime example");
    let mut facts = std::collections::BTreeMap::new();
    for field in display["fields"].as_array().unwrap() {
        let key = field["key"].as_str().expect("stable field name");
        assert!(facts.insert(key, &field["value"]).is_none());
    }
    assert_eq!(facts["pullRequestNumber"], "12");
    assert_eq!(facts["acceptedSolution.pullRequestNumber"], "14");
    assert_eq!(facts["author.githubId"], "42");
    assert_eq!(facts["verdict"], "proved");
    let text = display.to_string();
    for part in [
        "theorem p : True",
        "Reference",
        "public",
        "42",
        "2026-01-02T00:00:00Z",
        "https://github.com/example/problem/pull/12",
        "https://github.com/example/problem/pull/14",
        "https://github.com/example/problem/actions/runs/23/attempts/1",
    ] {
        assert!(text.contains(part), "{part}");
    }
    assert!(
        !text.contains("private")
            && !text.contains("other/wrong")
            && !text.contains("invalid.example")
    );
    let incomplete = observations[2]["data"]["presentation"].to_string();
    assert!(incomplete.contains("Unknown"));
    assert!(!incomplete.contains("href") && !incomplete.contains("public"));
    Ok(())
}

#[tokio::test]
async fn simultaneous_verdict_cursors_end_independently() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let log = Arc::new(Mutex::new(Ledger::open(dir.path())?));
    let catalog = json!({"path":"/api/v1/problems?tag.status=proved&tag.status=disproved&limit=50",
        "page":{"problems":[{"problemId":"L4H-10","status":"disproved"}],"nextBefore":null}});
    let path = "/api/v1/problems/L4H-10";
    let row = |c: &str| json!({"proofSha":c.repeat(40),"runId":"2","pullRequestNumber":"4","runAttempt":1});
    let detail = |path: &str, proof: &str, disproof: &str, a: Option<&str>, b: Option<&str>| {
        json!({"path":path,"page":{"problemId":"L4H-10","target":{"digest":"0".repeat(64)},
            "repository":{"id":"22"},"proofs":[row(proof)],"disproofs":[row(disproof)],
            "nextProofBefore":a.map(|c| c.repeat(40)), "nextDisproofBefore":b.map(|c| c.repeat(40))}})
    };
    let pages = Pages(Mutex::new(
        [
            catalog,
            detail(path, "f", "e", Some("f"), Some("e")),
            detail(
                &format!(
                    "{path}?proofBefore={}&disproofBefore={}",
                    "f".repeat(40),
                    "e".repeat(40)
                ),
                "d",
                "c",
                None,
                Some("c"),
            ),
            // When proofBefore is absent, the server can repeat a whole page of proofs.
            detail(
                &format!("{path}?disproofBefore={}", "c".repeat(40)),
                "a",
                "b",
                Some("a"),
                None,
            ),
        ]
        .into(),
    ));
    PLUGINS[0].scan(&pages, &log).await?;
    assert!(pages.0.lock().unwrap().is_empty());
    let ledger = log.lock().unwrap();
    assert_eq!(ledger.checkpoint(None)?.size, 10);
    for (index, (sha, verdict)) in [
        ("f", "proved"),
        ("e", "disproved"),
        ("d", "proved"),
        ("c", "disproved"),
        ("b", "disproved"),
    ]
    .into_iter()
    .enumerate()
    {
        let Proof::Inclusion { entry, .. } = ledger.inclusion(index as u64 * 2, 10)? else {
            panic!()
        };
        let parsed: serde_json::Value = serde_json::from_str(&entry)?;
        assert_eq!(parsed["data"]["proofSha"], sha.repeat(40));
        assert_eq!(parsed["data"]["verdict"], verdict);
    }
    Ok(())
}

#[tokio::test]
async fn invalid_problem_and_nonadvancing_page_do_not_repeat() {
    let dir = tempdir().unwrap();
    let log = Arc::new(Mutex::new(Ledger::open(dir.path()).unwrap()));
    let catalog = "/api/v1/problems?tag.status=proved&tag.status=disproved&limit=50";
    let page = json!({"problems":[{"problemId":"L4H-10","status":"proved"}],"nextBefore":"L4H-10"});
    let pages=Pages(Mutex::new([
      json!({"path":catalog,"page":page}),
      json!({"path":"/api/v1/problems/L4H-10","page":{"problemId":"L4H-11","repository":{"id":"1"},"target":{"digest":"c".repeat(64)}}}),
      json!({"path":format!("{catalog}&before=L4H-10"),"page":page})
    ].into()));
    assert!(PLUGINS[0].scan(&pages, &log).await.is_err());
    assert_eq!(log.lock().unwrap().checkpoint(None).unwrap().size, 0);
    assert!(pages.0.lock().unwrap().is_empty());
}
