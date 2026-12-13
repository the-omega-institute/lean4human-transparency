use anyhow::{bail, ensure, Context, Result};
use reqwest::blocking::Client;
use serde_json::{json, Map, Value};
use std::{env, fs, io, thread, time::Duration};
mod policy;
mod sources;

struct Target {
    prod: bool,
    org: String,
    project: String,
    app: String,
}

// verus-boundary 85bb99858083a5df683166f60408cfd4a3cf38b5d7127a9c0687fd1faf6c0cbe Decode branch and environment names before calling branch.
fn target() -> Result<Target> {
    let branch = env::var("GITHUB_REF_NAME")?;
    let prod =
        policy::branch(branch == "main", branch == "dev").context("invalid release branch")?;
    let t = Target {
        prod,
        org: env::var("CD_ORG")?,
        project: env::var("CD_PROJECT")?,
        app: env::var("CD_APP")?,
    };
    for s in [&t.org, &t.project, &t.app] {
        ensure!(
            !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'),
            "invalid target"
        );
    }
    Ok(t)
}

// verus-boundary e7b62bce38c4faf61430cab5b27f70c043749f71e471a4c8f3a2304f08cc9be9 Serialize the pinned digest and deployment settings for chrono-cd.
fn spec(t: &Target, digest: &str) -> Result<Value> {
    let hash = digest.strip_prefix("sha256:").context("digest required")?;
    ensure!(
        hash.len() == 64
            && hash
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
        "invalid digest"
    );
    let sources = sources::settings(t.prod)?;
    Ok(json!({"target_org_id":t.org,"services":{(t.app.clone()):{
        "image":format!("ghcr.io/the-omega-institute/lean4human-transparency-app@{digest}"),
        "port":8080,"health_path":"/healthz","replicas":1,"env":sources,"routes":["/"],"expose":"public",
        "volumes":[{"name":"history","mount_path":"/data","type":"pvc","size":"1Gi"}],
        "resources":{"cpu_request":"100m","memory_request":"128Mi","cpu_limit":"500m","memory_limit":"512Mi"}
    }}}))
}

// verus-boundary 2073faeb80dabc5cbd412ab89dfd0584625ec18f882b41bf0836a6bf7bebfa77 Encode required NyxID object fields.
fn object(fields: Value) -> Value {
    let keys: Vec<_> = fields.as_object().unwrap().keys().collect();
    json!({"type":"object","properties":fields,"required":keys})
}

// verus-boundary 800b30aec5a7b00a9e2679d748b9be89074330935b74519ed37b81c4e58a06d8 Bind NyxID endpoint identifiers using the verified endpoint predicate.
fn scope(t: &Target, services: &Value) -> Result<Value> {
    ensure!(
        services.as_array().is_some_and(|a| a.len() == 1)
            && services[0]["service_slug"] == "chrono-cd",
        "unexpected service"
    );
    let exact = |v: Value| json!({"type":"exact","value":v});
    let mut spec = spec(t, &format!("sha256:{}", "0".repeat(64)))?;
    let fields = spec["services"][&t.app]
        .as_object_mut()
        .context("service")?;
    for v in fields.values_mut() {
        *v = exact(v.take());
    }
    fields.insert("image".into(), json!({"type":"string","max_length":512}));
    let body = object(
        json!({"target_org_id":exact(json!(t.org)),"services":object(json!({(t.app.clone()):object(json!(fields))}))}),
    );
    let mut rules = Map::new();
    for (method, suffix) in [("GET", ""), ("PUT", ""), ("GET", "/status")] {
        let path = format!("/api/v1/projects/{{project}}/apps/{{app}}{suffix}");
        let ops: Vec<_> = services[0]["operations"]
            .as_array()
            .context("operations")?
            .iter()
            .filter(|op| op["method"] == method && op["path"] == path)
            .collect();
        let id = ops
            .first()
            .and_then(|op| op["endpoint_id"].as_str())
            .unwrap_or_default();
        ensure!(
            policy::endpoint(ops.len(), !id.is_empty(), rules.contains_key(id)),
            "unexpected operation"
        );
        let mut r = json!({"path":{"project":exact(json!(t.project)),"app":exact(json!(t.app))},"query":{"org_id":{"required":true,"rule":exact(json!(t.org))}}});
        if method == "PUT" {
            r["body"] = body.clone();
        }
        rules.insert(id.into(), r);
    }
    Ok(Value::Object(rules))
}

// verus-boundary d0ae6e28cdb4ed447ca08991b11913949bad328350cfd250e7ae2f88a9583823 Read live identity, source settings and fixed service fields for write.
fn plan(t: &Target, expected: &Value, current: &Value) -> Result<bool> {
    let services = &current["spec"]["services"];
    let present = !current.is_null();
    let identity = current["owner"] == t.org
        && current["project"] == t.project
        && current["name"] == t.app
        && current["generation"].as_u64().is_some_and(|n| n > 0);
    let matched = sources::compare(&services[&t.app], &expected["services"][&t.app]);
    policy::write(
        t.prod,
        present,
        identity,
        services.as_object().is_some_and(|m| m.len() == 1) && matched.is_some(),
        matched == Some(true),
    )
    .context("unexpected app, owner or service configuration")
}

// verus-boundary 68fac282b21a6f6df63dd38d9253f8b6d2b004e722166bacd5390be7715c7f8d Verify rollout identity and fetch the fingerprinted static JS and CSS referenced by the deployed page.
fn deploy(t: &Target) -> Result<()> {
    let key = env::var("CHRONO_CD_API_KEY")?;
    let digest = env::var("DIGEST")?;
    let body = spec(t, &digest)?;
    let client = Client::builder()
        .timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let request = |suffix: &str, update: Option<u64>| -> Result<Value> {
        let url = format!(
            "https://api.nyxid.ai/api/v1/proxy/s/chrono-cd/api/v1/projects/{}/apps/{}{}?org_id={}",
            t.project, t.app, suffix, t.org
        );
        let req = match update {
            Some(generation) => client
                .put(url)
                .header("If-Match", generation.to_string())
                .json(&body),
            None => client.get(url),
        };
        let res = req
            .header("X-API-Key", &key)
            .header("Accept", "application/json")
            .send()?;
        if res.status().as_u16() == 404 && suffix.is_empty() && update.is_none() {
            let error: Value = res.json()?;
            ensure!(
                error["error"] == "app_not_found" || error["error"] == "not_found",
                "missing target"
            );
            return Ok(Value::Null);
        }
        Ok(res.error_for_status()?.json()?)
    };
    let before = request("", None)?;
    let generation = before["generation"].as_u64().unwrap_or(0);
    let changed = plan(t, &body, &before)?;
    let accepted = if changed {
        request("", Some(generation))?
    } else {
        before
    };
    let actual = accepted["generation"].as_u64().context("generation")?;
    ensure!(
        policy::generation(generation, actual, changed) && !plan(t, &body, &accepted)?,
        "write mismatch"
    );
    println!("accepted generation {actual}");
    if changed {
        thread::sleep(Duration::from_secs(480));
    }
    let status = request("/status", None)?;
    let service = &status["services"][&t.app];
    let pods: Vec<_> = service["pods"]
        .as_array()
        .context("pods")?
        .iter()
        .filter(|p| p["ready"] == true)
        .collect();
    ensure!(
        policy::ready(
            status["phase"] == "ready",
            status["route"]["serving"] == true,
            service["ready"] == 1 && pods.len() == 1,
            pods.first().is_some_and(
                |p| p["app_container"]["image_id"] == body["services"][&t.app]["image"]
            )
        ),
        "rollout not ready"
    );
    let live = request("", None)?;
    ensure!(
        !plan(t, &body, &live)? && live["generation"] == actual,
        "superseded"
    );
    let origin = live["url"].as_str().context("public URL")?;
    let page = client
        .get(format!("{origin}/explorer/"))
        .send()?
        .error_for_status()?
        .text()?;
    for (attribute, suffix) in [("src", ".js"), ("href", ".css")] {
        let marker = format!(r#"{attribute}="/assets/index-"#);
        let asset = page
            .split_once(&marker)
            .and_then(|(_, tail)| tail.split_once('"'))
            .map(|(name, _)| name)
            .context("missing explorer asset")?;
        let hash = asset
            .strip_suffix(suffix)
            .context("unexpected explorer asset")?;
        ensure!(
            policy::fingerprint(
                hash.len(),
                hash.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            ),
            "invalid asset name"
        );
        let response = client
            .get(format!("{origin}/assets/index-{asset}"))
            .send()?;
        ensure!(
            response.status().is_success() && !response.bytes()?.is_empty(),
            "missing asset bytes"
        );
    }
    let receipt = json!({"sha":env::var("GITHUB_SHA")?,"tree":env::var("TREE")?,"run":env::var("GITHUB_RUN_ID")?,
        "attempt":env::var("GITHUB_RUN_ATTEMPT")?,"origin":origin,"generation":actual,"digest":digest});
    fs::write("verified.json", receipt.to_string())?;
    Ok(())
}

// verus-boundary 901f22fd0cd6b1664464d2345662e31db8126c4550bb3ac14a9129915097ba96 Dispatch trusted CLI operations and read deployment inputs.
fn main() -> Result<()> {
    let t = target()?;
    match env::args().nth(1).as_deref() {
        Some("scope") => println!("{}", scope(&t, &serde_json::from_reader(io::stdin())?)?),
        Some("deploy") => deploy(&t)?,
        _ => bail!("scope or deploy expected"),
    }
    Ok(())
}
