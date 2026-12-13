use super::{Collection, Sink, Source};
use crate::{merkle::valid_hash, policy};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

// verus-boundary 46f49b699e73c3e8f5910c629d8f48fadb2f7a76b51f9c951686bd5341e9102b Scan a GitHub decimal string and pass its width and leading digit to source_id.
fn github_id(s: &str) -> bool {
    policy::source_id(
        s.len(),
        s.starts_with('0'),
        s.bytes().all(|b| b.is_ascii_digit()),
    )
}
// verus-boundary 8b94b690fd7042bae16d076a66f373bd410b8a95ba751cd7666ff9574247f4a1 Remove the public problem prefix and apply problem to the ASCII identifier.
fn problem_id(s: &str) -> bool {
    s.strip_prefix("L4H-").is_some_and(|id| {
        policy::problem(
            id.len(),
            id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'),
        )
    })
}

// verus-boundary 5d0f41538bdc3f261df9c213199d980affc4cf000300904b69225f8cf324d089 Decode an optional JSON continuation and apply cursor to the returned and previous positions.
fn cursor(
    value: Option<&Value>,
    last: Option<&str>,
    before: Option<&str>,
) -> Result<Option<String>> {
    let v = value.context("missing cursor")?;
    if v.is_null() {
        return Ok(None);
    }
    let next = v.as_str().context("invalid cursor")?;
    ensure!(
        policy::cursor(
            true,
            Some(next) == last,
            before.is_none_or(|old| next < old)
        ),
        "unexpected cursor"
    );
    Ok(Some(next.into()))
}

// verus-boundary 1f40f25dbbf626cd7c988202e3891b70ea5964b58d9b90b0a642adae88b527e1 Extract a required string from a public JSON record or return its field name.
fn field<'a>(data: &'a Value, key: &str) -> Result<&'a str> {
    data.get(key)
        .and_then(Value::as_str)
        .with_context(|| format!("missing field {key}"))
}

// verus-boundary b92650d80b571292ffe62e7d8061601a30bd523e66b13c7f61a471222ac72a42 Page over both verdict streams, apply binding and receipt, then persist the allowed JSON fields.
async fn receipts(source: &dyn Source, sink: &Sink<'_>, id: &str) -> Result<()> {
    ensure!(problem_id(id), "invalid problem ID");
    let mut binding = None;
    let mut before: [Option<String>; 2] = [None, None];
    loop {
        let mut path = format!("/api/v1/problems/{id}");
        let mut separator = '?';
        for (side, key) in ["proofBefore", "disproofBefore"].into_iter().enumerate() {
            if let Some(bound) = &before[side] {
                path.push_str(&format!("{separator}{key}={bound}"));
                separator = '&';
            }
        }
        let page = source.get(path).await?;
        let repo = field(&page["repository"], "id")?;
        let digest = field(&page["target"], "digest")?;
        let prefix = format!("lean4human:{repo}:{digest}");
        ensure!(
            policy::binding(
                field(&page, "problemId")? == id,
                binding.as_ref().is_none_or(|old| old == &prefix),
                valid_hash(digest),
                github_id(repo)
            ),
            "wrong problem binding"
        );
        let mut batch = vec![];
        for (side, (verdict, key, next)) in [
            ("proved", "proofs", "nextProofBefore"),
            ("disproved", "disproofs", "nextDisproofBefore"),
        ]
        .into_iter()
        .enumerate()
        {
            if binding.is_some() && before[side].is_none() {
                continue;
            }
            let rows = page[key].as_array().context("invalid receipt list")?;
            let mut last = None;
            for row in rows {
                let sha = field(row, "proofSha")?;
                let run = field(row, "runId")?;
                let pr = field(row, "pullRequestNumber")?;
                let attempt = row["runAttempt"].as_u64().context("invalid attempt")?;
                let commit = matches!(sha.len(), 40 | 64)
                    && sha
                        .bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase());
                let ordered = last
                    .or(before[side].as_deref())
                    .is_none_or(|previous| sha < previous);
                ensure!(
                    policy::receipt(github_id(run) && github_id(pr), commit, ordered, attempt),
                    "invalid receipt"
                );
                last = Some(sha);
                batch.push((format!("{prefix}:{sha}"),json!({"problemId":id,"repositoryId":repo,
                    "targetDigest":digest,"proofSha":sha,"verdict":verdict,"runId":run,"runAttempt":attempt,"pullRequestNumber":pr})));
            }
            before[side] = cursor(page.get(next), last, before[side].as_deref())?;
        }
        for (id, data) in batch {
            sink.append(&id, &data)?;
        }
        binding = Some(prefix);
        if before.iter().all(Option::is_none) {
            return Ok(());
        }
    }
}

// SHA and problem IDs are not arrival times. Revisit all pages after restart
// to include late records, using durable event identity for deduplication.
// verus-boundary 3b3c54b37c4fdeeb873ccb2dc5e038cfb28fc5715a6da3b22860653fa70f50f4 Traverse public catalog pages and apply complete to failures across independent requests.
pub fn collect<'a>(source: &'a dyn Source, sink: Sink<'a>) -> Collection<'a> {
    Box::pin(async move {
        let mut before: Option<String> = None;
        let mut failed = 0;
        loop {
            let mut path =
                String::from("/api/v1/problems?tag.status=proved&tag.status=disproved&limit=50");
            if let Some(id) = &before {
                path.push_str(&format!("&before={id}"))
            }
            let page = source.get(path).await?;
            let rows = page["problems"].as_array().context("invalid catalog")?;
            let last = rows.last().and_then(|v| v["problemId"].as_str());
            let next = cursor(page.get("nextBefore"), last, before.as_deref())?;
            ensure!(
                next.as_deref().is_none_or(problem_id),
                "invalid next problem"
            );
            for row in rows {
                let Some(id) = row["problemId"]
                    .as_str()
                    .filter(|_| matches!(row["status"].as_str(), Some("proved" | "disproved")))
                else {
                    failed += 1;
                    continue;
                };
                if let Err(error) = receipts(source, &sink, id).await {
                    eprintln!("public receipts: {error:#}");
                    failed += 1;
                }
            }
            before = next;
            if before.is_none() {
                break;
            }
        }
        ensure!(policy::complete(failed), "{failed} failed problems");
        Ok(())
    })
}
