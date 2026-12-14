use super::{Collection, Sink, Source, lean4human_policy as policy};
use crate::merkle::valid_hash;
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
// verus-boundary 1f4b1e3bc0463ee6cfd94fcc1e02e7e6fe4daa2f88f8d81405b33f7162059550 Remove the public problem prefix and apply problem to the ASCII identifier.
pub(super) fn problem_id(s: &str) -> bool {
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

// verus-boundary 632c2f5805d665f25c272afb5811d62bccb49022ed569649402147f8959b5d2c Scan a public commit string for the supported lowercase Git hash encodings.
fn commit(s: &str) -> bool {
    matches!(s.len(), 40 | 64)
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// verus-boundary b86489047a6dea5d7e21b2ae140448346df5a9b1c74247ea3bae9f8d27d106a0 Decode the URL and apply repository_url before constructing any GitHub links.
fn repository(text: &str) -> Option<String> {
    let url = reqwest::Url::parse(text).ok()?;
    let path = url.path().trim_end_matches('/');
    let valid = path.split('/').skip(1).all(|p| {
        !p.is_empty()
            && p.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    });
    policy::repository_url(
        url.origin().ascii_serialization() == "https://github.com",
        url.username().is_empty() && url.password().is_none(),
        url.query().is_none() && url.fragment().is_none(),
        path.matches('/').count() == 2
            && valid
            && text.trim_end_matches('/') == format!("https://github.com{path}"),
    )
    .then(|| format!("https://github.com{path}"))
}

// verus-boundary af21cc3bda6e7274ef9af3bd1d85da734c1bb0eacb4b8a7b704e22f1fcb35657 Decode optional public RFC 3339 timestamps with chrono without inferring missing dates.
fn timestamp(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|s| chrono::DateTime::parse_from_rfc3339(s).is_ok())
}

// verus-boundary 36c360a6c805ab054c9727eb25ac7b10885adf2c310cccedda3176d29cbce073 Project public metadata and validated GitHub links into the bilingual JSON display contract.
fn observation(page: &Value, row: &Value, event: &str, data: &Value) -> Value {
    let target = &page["target"];
    let accepted = &page["acceptedSolution"];
    let repo = page["repository"]["url"].as_str().and_then(repository);
    let link = |path: String| repo.as_ref().map(|url| format!("{url}/{path}"));
    let mut fields = vec![];
    let mut add = |key: &str, zh: &str, en: &str, value: Option<&str>, href: Option<String>| {
        let mut field = json!({"key":key,"label":{"zh":zh,"en":en},"value":value.filter(|s|!s.is_empty()).unwrap_or("未知 / Unknown")});
        if let Some(url) = href {
            field["href"] = json!(url);
        }
        fields.push(field);
    };
    let id = page["problemId"].as_str();
    let title = page["title"].as_str().filter(|s| !s.is_empty()).or(id);
    let mut subtitle = data["verdict"].as_str().unwrap_or_default().to_owned();
    let pr = row["pullRequestNumber"].as_str();
    if let Some(number) = pr {
        subtitle.push_str(&format!(" · PR #{number}"));
    }
    let author = &row["author"];
    let login = author["login"].as_str().filter(|v| !v.is_empty());
    if let Some(name) = login {
        subtitle.push_str(&format!(" · @{name}"));
    }
    add(
        "verdict",
        "来源判定",
        "Source verdict",
        data["verdict"].as_str(),
        None,
    );
    add("problemId", "题目编号", "Problem ID", id, None);
    add(
        "publishedAt",
        "发布时间",
        "Published",
        timestamp(&page["publishedAt"]),
        None,
    );
    add(
        "source",
        "题目来源",
        "Source",
        page["source"].as_str(),
        None,
    );
    add(
        "leanStatement",
        "Lean 命题",
        "Lean statement",
        page["leanStatement"].as_str(),
        None,
    );
    add("target.id", "目标", "Target", target["id"].as_str(), None);
    add(
        "target.digest",
        "目标摘要",
        "Target digest",
        target["digest"].as_str(),
        None,
    );
    add(
        "repository.id",
        "题仓编号",
        "Repository ID",
        data["repositoryId"].as_str(),
        repo.clone(),
    );
    for (key, zh, en, sha) in [
        (
            "target.baselineSha",
            "题目基线",
            "Baseline commit",
            &target["baselineSha"],
        ),
        ("proofSha", "验证提交", "Verified commit", &row["proofSha"]),
    ] {
        let sha = sha.as_str().filter(|s| commit(s));
        add(
            key,
            zh,
            en,
            sha,
            sha.and_then(|s| link(format!("commit/{s}"))),
        );
    }
    add(
        "trureturingRevision",
        "验证器版本",
        "Verifier revision",
        row["trureturingRevision"].as_str(),
        None,
    );
    add("author.login", "PR 作者", "PR author", login, None);
    add(
        "author.githubId",
        "作者 GitHub ID",
        "Author GitHub ID",
        author["githubId"].as_str().filter(|s| github_id(s)),
        None,
    );
    add(
        "pullRequestNumber",
        "验证对应的 PR",
        "Verified PR",
        pr,
        pr.and_then(|s| link(format!("pull/{s}"))),
    );
    add(
        "pullRequestCreatedAt",
        "PR 创建时间",
        "PR created",
        timestamp(&row["pullRequestCreatedAt"]),
        None,
    );
    let run = row["runId"].as_str();
    let attempt = row["runAttempt"].as_u64().map(|n| n.to_string());
    add(
        "runId",
        "CI 运行",
        "CI run",
        run,
        run.and_then(|r| {
            link(match &attempt {
                Some(n) => format!("actions/runs/{r}/attempts/{n}"),
                None => format!("actions/runs/{r}"),
            })
        }),
    );
    add(
        "runAttempt",
        "CI 尝试次数",
        "Run attempt",
        attempt.as_deref(),
        None,
    );
    let approved = accepted["pullRequestNumber"]
        .as_str()
        .filter(|s| github_id(s));
    add(
        "acceptedSolution.pullRequestNumber",
        "主站采纳的 PR",
        "Site-accepted PR",
        approved,
        approved.and_then(|s| link(format!("pull/{s}"))),
    );
    if approved.is_some() {
        add(
            "acceptedSolution.login",
            "采纳 PR 的作者",
            "Accepted PR author",
            accepted["login"].as_str(),
            None,
        );
        add(
            "acceptedSolution.githubId",
            "采纳作者 GitHub ID",
            "Accepted author GitHub ID",
            accepted["githubId"].as_str().filter(|s| github_id(s)),
            None,
        );
        add(
            "acceptedSolution.pullRequestCreatedAt",
            "采纳 PR 的创建时间",
            "Accepted PR created",
            timestamp(&accepted["pullRequestCreatedAt"]),
            None,
        );
        let sha = accepted["mergeSha"].as_str().filter(|s| commit(s));
        add(
            "acceptedSolution.mergeSha",
            "采纳合并提交",
            "Accepted merge commit",
            sha,
            sha.and_then(|s| link(format!("commit/{s}"))),
        );
    }
    json!({"schemaVersion":1,"type":"proof.observed","relatedId":event,
        "presentation":{"title":title,"subtitle":subtitle,"fields":fields}})
}

// verus-boundary 71185c68ad20822f8a08f0150b9f3d004b603cc7cdc5c33e4e4986c4c61c1f3f Decode both verdict streams and apply binding, receipt and same_event before sending records to the scoped sink.
pub(super) async fn receipts(source: &dyn Source, sink: &Sink<'_>, id: &str) -> Result<()> {
    ensure!(problem_id(id), "invalid problem ID");
    let _reading = sink.reading(id).await?;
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
                let run = &row["runId"];
                let pr = &row["pullRequestNumber"];
                let attempt = &row["runAttempt"];
                let valid_ids = [run, pr]
                    .iter()
                    .all(|v| v.is_null() || v.as_str().is_some_and(github_id));
                let ordered = last
                    .or(before[side].as_deref())
                    .is_none_or(|previous| sha < previous);
                ensure!(
                    policy::receipt(
                        valid_ids,
                        commit(sha),
                        ordered,
                        attempt.is_null(),
                        attempt.as_u64().unwrap_or(0)
                    ),
                    "invalid receipt"
                );
                last = Some(sha);
                batch.push((format!("{prefix}:{sha}"),json!({"problemId":id,"repositoryId":repo,
                    "targetDigest":digest,"proofSha":sha,"verdict":verdict,"runId":run,"runAttempt":attempt,"pullRequestNumber":pr}),row));
            }
            before[side] = cursor(page.get(next), last, before[side].as_deref())?;
        }
        for (id, data, row) in batch {
            if let Some(old) = sink.existing(&id)? {
                ensure!(
                    policy::same_event(
                        old["problemId"] == data["problemId"],
                        old["repositoryId"] == data["repositoryId"],
                        old["targetDigest"] == data["targetDigest"],
                        old["proofSha"] == data["proofSha"],
                        old["verdict"] == data["verdict"]
                    ),
                    "event identity conflict"
                );
            } else {
                sink.append(&id, &data)?;
            }
            sink.observe(&id, &observation(&page, row, &id, &data))?;
        }
        binding = Some(prefix);
        if before.iter().all(Option::is_none) {
            return Ok(());
        }
    }
}

// SHA and problem IDs are not arrival times. Revisit all pages after restart
// to include late records, using durable event identity for deduplication.
// verus-boundary 8382062ff29e2458a95e375c516ea4aac4d43effea75339fb7a287b95f7b8059 Traverse public catalog pages and apply complete to failures across independent requests.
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
        ensure!(crate::policy::complete(failed), "{failed} failed problems");
        Ok(())
    })
}
