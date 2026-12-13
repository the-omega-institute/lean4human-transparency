#[allow(dead_code)]
#[path = "../../api/src/merkle.rs"]
mod merkle;
#[allow(dead_code)]
#[path = "../../api/src/policy.rs"]
mod policy;
#[path = "policy.rs"]
#[cfg(any(test, target_arch = "wasm32"))]
mod selection;

#[cfg(any(test, target_arch = "wasm32"))]
mod display {
    use serde::Deserialize;

    #[derive(Deserialize)]
    pub struct Label {
        pub zh: String,
        pub en: String,
    }

    #[derive(Deserialize)]
    pub struct Field {
        pub label: Label,
        pub value: String,
        pub href: Option<String>,
    }

    #[derive(Deserialize)]
    pub struct Presentation {
        pub title: String,
        pub subtitle: String,
        pub fields: Vec<Field>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Details {
        schema_version: u64,
        #[serde(rename = "type")]
        pub kind: String,
        pub related_id: Option<String>,
        pub presentation: Presentation,
    }

    pub struct Event {
        pub id: String,
        pub recorded_at: String,
        pub details: Option<Details>,
    }

    // verus-boundary 301a0e4103c135fe371b0fe1fc0f9882562861810b7651ec4afe7bd01d4dfcf6 Decode the JSON envelope and call supported for versioned presentation data.
    pub fn event(entry: &str) -> Event {
        let mut json = serde_json::from_str::<serde_json::Value>(entry).unwrap_or_default();
        let details = json
            .get_mut("data")
            .and_then(|data| serde_json::from_value::<Details>(data.take()).ok())
            .filter(|d| {
                super::selection::supported(
                    d.schema_version,
                    !d.kind.trim().is_empty(),
                    !d.presentation.title.trim().is_empty(),
                )
            });
        Event {
            id: json["id"].as_str().unwrap_or_default().to_owned(),
            recorded_at: json["recordedAt"].as_str().unwrap_or_default().to_owned(),
            details,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::display::event;
    use super::selection::*;
    #[test]
    fn a_source_can_publish_labels_and_links_without_browser_specific_fields() {
        let data = event(
            r#"{"id":"x:2","recordedAt":"2026-12-01T12:34:56.123Z","data":{"schemaVersion":1,"type":"observation","relatedId":"x:1","presentation":{"title":"A","subtitle":"B","fields":[{"label":{"en":"Source","zh":"来源"},"value":"example","href":"https://example.org/source"}]}}}"#,
        );
        assert_eq!(data.id, "x:2");
        assert_eq!(data.recorded_at, "2026-12-01T12:34:56.123Z");
        let details = data.details.unwrap();
        assert_eq!(details.kind, "observation");
        assert_eq!(details.related_id.as_deref(), Some("x:1"));
        assert_eq!(details.presentation.title, "A");
        assert_eq!(details.presentation.subtitle, "B");
        let field = &details.presentation.fields[0];
        assert_eq!(field.label.zh, "来源");
        assert_eq!(field.label.en, "Source");
        assert_eq!(field.value, "example");
        assert_eq!(field.href.as_deref(), Some("https://example.org/source"));
    }
    #[test]
    fn an_unknown_or_incomplete_presentation_preserves_the_identifier() {
        for data in [
            r#"{}"#,
            r#"{"schemaVersion":2,"type":"x","presentation":{"title":"A","subtitle":"B","fields":[]}}"#,
            r#"{"schemaVersion":1,"type":"x","presentation":{"title":"","subtitle":"B","fields":[]}}"#,
            r#"{"schemaVersion":1,"type":"x","presentation":{"title":"A","subtitle":"B","fields":[{}]}}"#,
        ] {
            let item = event(&format!(r#"{{"id":"source:legacy","data":{data}}}"#));
            assert_eq!(item.id, "source:legacy");
            assert!(item.details.is_none());
        }
        assert!(event("invalid").details.is_none());
    }
    #[test]
    fn external_links_require_https_host_and_no_credentials() {
        assert!(allow_link(true, true, true));
        assert!(!allow_link(false, true, true));
        assert!(!allow_link(true, false, true));
        assert!(!allow_link(true, true, false));
    }
    #[test]
    fn history_download_requires_contiguous_nonempty_pages_and_a_fixed_root() {
        assert!(accept_page(0, 0, 0, 0, true));
        assert!(accept_page(0, 3, 2, 2, true));
        assert!(accept_page(2, 3, 1, 3, true));
        assert!(!accept_page(1, 3, 0, 1, true));
        assert!(!accept_page(1, 3, 1, 3, true));
        assert!(!accept_page(1, 3, 2, 3, false));
        assert!(!accept_page(2, 3, u64::MAX, 1, true));
        assert!(!accept_page(4, 3, 0, 4, true));
    }
    #[test]
    fn matching_receipt_required() {
        assert!(accept_entry(1, 2, 1, 2, true, true));
        assert!(!accept_entry(1, 2, 0, 2, true, true));
        assert!(!accept_entry(1, 2, 1, 3, true, true));
        assert!(!accept_entry(2, 2, 2, 2, true, true));
        assert!(!accept_entry(1, 2, 1, 2, false, true));
        assert!(!accept_entry(1, 2, 1, 2, true, false));
    }
    #[test]
    fn compare_including_empty_equal_divergent_and_missing_anchor() {
        assert!(accept_history(0, 0, 0, 0, true, true));
        assert!(accept_history(0, 1, 0, 1, true, true));
        assert!(!accept_history(1, 0, 1, 0, true, true));
        assert!(!accept_history(1, 2, 2, 2, true, true));
        assert!(!accept_history(1, 2, 1, 3, true, true));
        assert!(!accept_history(1, 2, 1, 2, false, true));
        assert!(!accept_history(1, 2, 1, 2, true, false));
    }
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use super::{
        display::{Field, event},
        merkle::{self, Checkpoint, Proof, Snapshot},
        selection::*,
    };
    use gloo_events::EventListener;
    use gloo_net::http::Request;
    use lucide_yew::{
        ArrowLeft, ArrowRight, Braces as FileJson, Check, ChevronRight, CircleAlert, Copy,
        Download, FileCheck as FileCheck2, FingerprintPattern as Fingerprint, GitCompareArrows,
        Globe, Link2, ListTree, Network, RefreshCw, Search, ShieldCheck, X,
    };
    use serde::{Deserialize, de::DeserializeOwned};
    use wasm_bindgen::{JsCast, prelude::wasm_bindgen};
    use wasm_bindgen_futures::{JsFuture, spawn_local};
    use web_sys::{Blob, File, HtmlAnchorElement, HtmlInputElement, Url, window};
    use yew::prelude::*;

    #[derive(Clone, Deserialize)]
    struct Row {
        index: u64,
        entry: String,
    }
    #[derive(Clone, Deserialize)]
    struct Page {
        entries: Vec<Row>,
        #[serde(rename = "nextBefore")]
        next: Option<u64>,
    }

    // verus-boundary 0c0e9f657098c62487763b86fa023e79a00f4203c2d50db6092bf044b78e15ee Read the browser locale preference and navigator fallback.
    fn zh() -> bool {
        let w = window().unwrap();
        w.local_storage()
            .ok()
            .flatten()
            .and_then(|s| s.get_item("language").ok().flatten())
            .or_else(|| w.navigator().language())
            .is_some_and(|s| s.starts_with("zh"))
    }
    // verus-boundary e4626d7796dc806e03e8b50b1ae3593d2c844ea688138b4801768184afc68436 Render the UI label for the locale returned by browser storage.
    fn t(cn: &'static str, en: &'static str) -> &'static str {
        if zh() { cn } else { en }
    }
    // verus-boundary 4e5283bbb6d0264e9d6c95106766593138a4983fdeb5abb692af3b131b7488c9 Persist the selected locale and reload the browser page.
    fn change_language(_: MouseEvent) {
        let w = window().unwrap();
        if let Ok(Some(s)) = w.local_storage() {
            let _ = s.set_item("language", t("en", "zh"));
            let _ = w.location().reload();
        }
    }
    // verus-boundary dc81dfa9697e6b66ece24bd6cef04f90556b7321044767721c0617a6b6de69ab Format compact ASCII hashes for a title-backed display field.
    fn label(s: &str, n: usize) -> String {
        if s.is_ascii() && s.len() > 2 * n {
            format!("{}…{}", &s[..n], &s[s.len() - n..])
        } else {
            s.into()
        }
    }
    // verus-boundary ae341f0de399cce14cfecbe049dc9a62b9df6eda2b1a9f44c6f9c512047c772d Encode a same-origin explorer route for the navigation bar.
    fn href(path: &str) -> String {
        format!("/explorer/#{path}")
    }

    #[hook]
    // verus-boundary 46444830ecf8bd537eba868d1bc9af062363148f2ffdb88ad4fac1c5dff6e287 Connect Yew state and cancellation to read-only HTTP requests and JSON decoding.
    fn use_read<T: DeserializeOwned + Clone + 'static>(path: Option<String>) -> Result<T, Html> {
        let state = use_state(|| None::<(String, Option<T>)>);
        let serial = use_state(|| 0);
        let out = state.clone();
        use_effect_with((path.clone(), *serial), move |(path, _)| {
            let cancelled = std::rc::Rc::new(std::cell::Cell::new(false));
            let flag = cancelled.clone();
            if let Some(key) = path.clone() {
                spawn_local(async move {
                    let response = Request::get(&format!("/v1/{key}")).send().await;
                    let data = match response {
                        Ok(r) if r.ok() => r.json::<T>().await.ok(),
                        Ok(r) if r.status() == 404 => serde_json::from_str::<T>("null").ok(),
                        _ => None,
                    };
                    if !flag.get() {
                        out.set(Some((key, data)))
                    }
                });
            }
            move || cancelled.set(true)
        });
        match &*state {
        Some((key,data)) if Some(key)==path.as_ref()=>data.clone().ok_or_else(||html!{
            <button class="error" onclick={move |_|serial.set(*serial+1)}><RefreshCw/>{t("读取失败，重试","Unavailable. Retry")}</button>
        }),
        _=>Err(html!{<span role="status">{t("读取中…","Loading…")}</span>})
    }
    }

    #[derive(PartialEq, Properties)]
    struct CopyProps {
        value: String,
        #[prop_or_default]
        link: bool,
    }
    #[component]
    // verus-boundary dc5e4b99a252369da39021a0c9677d619127ad940822c930c11984b524d7951e Render the clipboard button and relay the browser copy result.
    fn CopyText(p: &CopyProps) -> Html {
        let copied = use_state(|| None);
        let value = p.value.clone();
        let answer = copied.clone();
        let onclick = move |_| {
            let promise = window().unwrap().navigator().clipboard().write_text(&value);
            let answer = answer.clone();
            spawn_local(async move { answer.set(Some(JsFuture::from(promise).await.is_ok())) });
        };
        let title = if p.link {
            t("复制固定链接", "Copy permanent link")
        } else {
            t("复制", "Copy")
        };
        html! {<button {title} {onclick}>{match *copied {
            Some(true)=>html!{<Check/>},Some(false)=>html!{<CircleAlert/>},
            None if p.link=>html!{<Link2/>},_=>html!{<Copy/>}
        }}</button>}
    }
    // verus-boundary 0b7cf93058cdaab6fca635df55907b441a44c8b20d4d4472db62fa22335df6de Deliver original bytes through a browser Blob and download anchor.
    fn save(bytes: &str, name: &str) {
        let array = js_sys::Array::of1(&bytes.into());
        let blob = Blob::new_with_str_sequence(&array).unwrap();
        let url = Url::create_object_url_with_blob(&blob).unwrap();
        let a = window()
            .unwrap()
            .document()
            .unwrap()
            .create_element("a")
            .unwrap()
            .unchecked_into::<HtmlAnchorElement>();
        a.set_href(&url);
        a.set_download(name);
        a.click();
        let _ = Url::revoke_object_url(&url);
    }
    // verus-boundary aa80931c996eb8d04b89c1f6c559836c858e16309a70bbc0dfba2e1c069d7bcd Bind a Yew button to the browser download API.
    fn download(bytes: String, name: String, caption: &'static str) -> Html {
        let title = format!("{} {name}", t("下载", "Download"));
        let onclick = move |_| save(&bytes, &name);
        html! {<button {title} {onclick}><Download/>{caption}</button>}
    }

    #[derive(PartialEq, Properties)]
    struct SaveProps {
        checkpoint: Checkpoint,
    }

    // verus-boundary 60786045098eb0241dff96477c92d2c5e9aa5359e5e2b7400c6a69fdd5102996 Read snapshot pages with HTTP and serialize only after accept_page and verify_snapshot.
    async fn fetch_history(cp: &Checkpoint) -> Option<String> {
        let mut start = 0;
        let mut pages = Vec::new();
        loop {
            let response = Request::get(&format!(
                "/v1/snapshot/{}?start={start}&limit=1000",
                cp.size
            ))
            .send()
            .await
            .ok()?;
            if !response.ok() {
                return None;
            }
            let page: Snapshot = response.json().await.ok()?;
            let next = page.next_start;
            if !accept_page(
                start,
                cp.size,
                page.entries.len() as u64,
                next.unwrap_or(cp.size),
                page.checkpoint == *cp,
            ) {
                return None;
            }
            pages.push(page);
            match next {
                None => break,
                Some(n) if n < cp.size => start = n,
                _ => return None,
            }
        }
        if !merkle::verify_snapshot(&pages, cp) {
            return None;
        }
        serde_json::to_string(&pages).ok()
    }

    #[component]
    // verus-boundary e8201e8c011d75e4e8445b33de2202ef23473f8b0eee76247576c7ad9dc6b134 Render browser download controls and surface HTTP and verification failures.
    fn SaveHistory(p: &SaveProps) -> Html {
        let busy = use_state(|| false);
        let failed = use_state(|| false);
        let cp = p.checkpoint.clone();
        let onclick = {
            let failed = failed.clone();
            let busy = busy.clone();
            move |_| {
                busy.set(true);
                failed.set(false);
                let failed = failed.clone();
                let busy = busy.clone();
                let cp = cp.clone();
                spawn_local(async move {
                    match fetch_history(&cp).await {
                        Some(text) => save(&text, &format!("history-{}.json", cp.size)),
                        None => failed.set(true),
                    }
                    busy.set(false);
                });
            }
        };
        html! {<button disabled={*busy} class={classes!((*failed).then_some("error"))} {onclick}>
            if *busy { {t("校验中…","Checking…")} }
            else if *failed { <RefreshCw/> {t("失败，重试","Failed. Retry")} }
            else { <Download/> {t("完整历史","Full history")} }
        </button>}
    }
    // verus-boundary 6779c44a73b4398e5c3ed84d28c782039031c7c399674c463f581aa9dc386779 Format a labeled data row and copy action for the browser.
    fn datum(name: &str, value: &str) -> Html {
        html! {<div class="datum"><dt>{name}</dt><dd><code>{value}</code><CopyText value={value.to_owned()}/></dd></div>}
    }
    // verus-boundary 74fd2374d2a8c033ffe609d55b12c32f779349ec3d30ef9d764d1e4da0158a9d Render validation output and checkpoint provenance in a live region.
    fn status(valid: bool, pinned: bool) -> Html {
        if !valid {
            return html! {<div role="status" class="outcome fail"><CircleAlert/>{t("文件无效，或检查点、原文与证明不匹配","Invalid file or mismatched checkpoint, record or proof")}</div>};
        }
        html! {<div role="status" class="outcome pass"><ShieldCheck/><span>
            {t("Merkle 校验通过","Merkle verification passed")}
            <small>{if pinned {t("与本地保存的历史一致","Matches locally saved history")}else{t("仅核对本站数据，未对照本地历史","Site data only · no local history compared")}}</small>
        </span></div>}
    }

    // verus-boundary cd1f323bf8956f75f54f87733381bee6c5fa8111d9ced9b016b2b1d7e3643662 Apply allow_link to browser-parsed URLs and render localized labels as text.
    fn field_row(field: &Field) -> Html {
        let label = if zh() {
            &field.label.zh
        } else {
            &field.label.en
        };
        let link = field
            .href
            .as_ref()
            .and_then(|text| Url::new(text).ok())
            .filter(|url| {
                allow_link(
                    url.protocol() == "https:",
                    !url.hostname().is_empty(),
                    url.username().is_empty() && url.password().is_empty(),
                )
            });
        html! {<div class="field">
            <dt>{label}</dt>
            <dd>{if let Some(url)=link {
                html!{<a href={url.href()} target="_blank" rel="noopener noreferrer" title={url.href()}>
                    <bdi>{&field.value}</bdi><small><Link2/>{url.host()}</small>
                </a>}
            }else if field.value.chars().nth(120).is_some() {
                html!{<details><summary>
                    <span>{field.value.chars().take(68).collect::<String>()}{"… "}{t("展开","Show more")}</span>
                    <span>{t("收起","Show less")}</span>
                </summary><bdi>{&field.value}</bdi></details>}
            }else{html!{<bdi>{&field.value}</bdi>}}}</dd>
        </div>}
    }

    // verus-boundary 89ad8e06c81216c5d0a638b385379b6591bc2a51012432a7fa7fdc0c4ddd13a8 Render details from the verified entry, falling back to the original text.
    fn record_info(entry: &str) -> Html {
        let item = event(entry);
        html! {<article class="info">
            if let Some(data)=&item.details {
                <h3>{&data.presentation.title}</h3>
                if !data.presentation.subtitle.is_empty(){<p>{&data.presentation.subtitle}</p>}
            }
            <dl>
                if !item.recorded_at.is_empty() {
                    <div class="field"><dt>{t("收录时间","Recorded")}</dt>
                    <dd><time datetime={item.recorded_at.clone()}>{item.recorded_at.replace('T'," ").replace('Z'," UTC")}</time></dd></div>
                }
                if let Some(data)=&item.details {
                    {for data.presentation.fields.iter().map(field_row)}
                    <div class="field"><dt>{t("事件类型","Event type")}</dt><dd><code>{&data.kind}</code></dd></div>
                }
                if !item.id.is_empty() { {datum(t("事件 ID","Event ID"),&item.id)} }
                if let Some(id)=item.details.as_ref().and_then(|data|data.related_id.as_deref()) {
                    {datum(t("关联事件 ID","Related event ID"),id)}
                }
            </dl>
            if item.details.is_none() {<pre>{entry}</pre>}
        </article>}
    }

    #[derive(Clone, Copy, PartialEq)]
    enum View {
        Details,
        Inclusion,
        Original,
    }

    #[derive(Properties, PartialEq)]
    struct DetailProps {
        index: u64,
        size: u64,
        current: Checkpoint,
        expected: Option<String>,
    }
    #[component]
    // verus-boundary e29c6db3707ded7e7289ce5edc74748e32e23ae2b01b416157c914cefe16be76 Bind route, HTTP receipt and Merkle verifier to accept_entry before rendering proof steps.
    fn Detail(p: &DetailProps) -> Html {
        let data = use_read::<Proof>(Some(format!("inclusion/{}/{}", p.index, p.size)));
        let view = use_state(|| View::Details);
        let focus = use_state(|| 0usize);
        let switch = |target| {
            let view = view.clone();
            Callback::from(move |_| view.set(target))
        };
        let copy_url = format!(
            "{}/explorer/#record/{}/{}",
            window().unwrap().location().origin().unwrap(),
            p.index,
            p.size
        );
        let body = match data {
            Err(ref view) => view.clone(),
            Ok(
                ref proof @ Proof::Inclusion {
                    ref checkpoint,
                    index,
                    ref entry,
                    ..
                },
            ) => {
                let valid = accept_entry(
                    p.index,
                    p.size,
                    index,
                    checkpoint.size,
                    p.expected.as_ref().is_none_or(|s| s == entry),
                    merkle::verify(
                        proof,
                        if p.size == p.current.size {
                            &p.current
                        } else {
                            checkpoint
                        },
                    ),
                );
                let mut path = vec![(false, String::new(), merkle::leaf(entry))];
                if valid {
                    path.extend(merkle::trace(proof))
                }
                let len = path.len() - 1;
                let current = (*focus).min(len);
                let (left, sibling, hash) = &path[current];
                html! {<>
                    {status(valid,false)}
                    <div class="line"><div class="segments">
                        <button aria-pressed={(*view==View::Details).to_string()} onclick={switch(View::Details)}><ListTree/>{t("详情","Details")}</button>
                        <button aria-pressed={(*view==View::Inclusion).to_string()} onclick={switch(View::Inclusion)}><Network/>{t("包含证明","Inclusion")}</button>
                        <button aria-pressed={(*view==View::Original).to_string()} onclick={switch(View::Original)}><FileJson/>{t("原文","Raw JSON")}</button>
                    </div><code>{format!("#{}",p.size)}</code></div>
                    if *view==View::Details && valid {
                        {record_info(entry)}
                    } else if *view==View::Original || !valid {
                        <pre>{entry}</pre>
                        {download(entry.clone(),format!("entry-{index}.json"),t("下载原文","Download original"))}
                    } else {
                        if valid {
                          <div class="trail">
                            <div class="line"><b>{t("验证路径","Merkle path")}</b><span>{format!("{current} / {len}")}</span></div>
                            <div class="rungs">{for path.iter().enumerate().map(|(i,(left,_,_))|{
                                let focus=focus.clone();
                                let d=if len==0 {""} else if i==0 {"M19 34H38"} else if i==len {"M0 34H19"} else {"M0 34H38"};
                                html!{<button title={format!("{} {i}",t("步骤","Step"))} aria-pressed={(i==current).to_string()} onclick={move |_|focus.set(i)}>
                                  <svg viewBox="0 0 38 68" aria-hidden="true"><path d={d}/>
                                    if i>0 {
                                      <path class="fork" d={if *left {"M19 34L5 10"}else{"M19 34L5 58"}}/>
                                      <circle class="sibling" cx="5" cy={if *left {"10"}else{"58"}} r="4"/>
                                    }
                                    <circle cx="19" cy="34" r={if i==current{"8"}else{"5"}}/>
                                  </svg>
                                </button>}
                            })}</div>
                            <div class="line ends"><span>{t("叶子","Leaf")}</span><span>{t("树根","Root")}</span></div>
                            <dl>{datum(if current==0 {t("叶子哈希","Leaf hash")} else {t("节点哈希","Node hash")},hash)}
                                if current>0 {{datum(if *left {t("左侧兄弟节点","Left sibling")}else{t("右侧兄弟节点","Right sibling")},sibling)}}
                            </dl>
                          </div>
                        }
                        <dl>{datum(t("检查点树根","Checkpoint root"),&checkpoint.root)}</dl>
                    }
                </>}
            }
            _ => status(false, false),
        };
        html! {<section class="details">
            <div class="line"><h2>{format!("{} #{}",t("记录","Record"),p.index)}</h2>
            <div class="actions"><CopyText value={copy_url} link=true/>
                if let Ok(proof)=&data {{download(serde_json::to_string(proof).unwrap(),format!("inclusion-{}-{}.json",p.index,p.size),t("证明","Proof"))}}
                <a href="#records" class="mobile" title={t("返回列表","Back to list")}><X/></a>
            </div></div>
            {body}
        </section>}
    }

    #[derive(Properties, PartialEq)]
    struct LogProps {
        size: u64,
        current: Checkpoint,
        hash: String,
    }
    #[component]
    // verus-boundary d5309b840005c5168b7f57c7b7950660c4b54f90accbe5a1cc5a4b341f52720c Adapt browser history, search and cursor events to the existing paginated read endpoint.
    fn Records(p: &LogProps) -> Html {
        let text = use_state(String::new);
        let query = use_state(String::new);
        let pages = use_state(|| vec![p.size]);
        let q = js_sys::encode_uri_component(&query).as_string().unwrap();
        let result = use_read::<Page>(
            (p.size != 0)
                .then(|| format!("entries?limit=20&before={}&q={q}", pages.last().unwrap())),
        );
        let row = |idx| {
            result
                .as_ref()
                .ok()
                .and_then(|data| data.entries.iter().find(|r| r.index == idx))
        };
        let pin = p
            .hash
            .strip_prefix("#record/")
            .and_then(|pair| pair.split_once('/'))
            .and_then(|(i, n)| Some((i.parse::<u64>().ok()?, n.parse::<u64>().ok()?)));
        let selected = pin.or_else(|| {
            result
                .as_ref()
                .ok()?
                .entries
                .first()
                .map(|item| (item.index, p.size))
        });
        let next = result.as_ref().ok().and_then(|s| s.next);
        let edit = text.clone();
        let apply = query.clone();
        let page_start = pages.clone();
        let first = p.size;
        let value = text.clone();
        let onsubmit = move |e: SubmitEvent| {
            e.prevent_default();
            apply.set(value.trim().to_owned());
            page_start.set(vec![first]);
            let _ = window().unwrap().location().set_hash("records");
        };
        let prev = pages.clone();
        let forward = pages.clone();
        let back = move |_| {
            if prev.len() > 1 {
                prev.set(prev[..prev.len() - 1].to_vec())
            }
            let _ = window().unwrap().location().set_hash("records");
        };
        let more = move |_| {
            if let Some(n) = next {
                let mut cursors = (*forward).clone();
                cursors.push(n);
                forward.set(cursors)
            }
            let _ = window().unwrap().location().set_hash("records");
        };
        html! {<div class={classes!("records",pin.is_some().then_some("open"))}>
            <section class="listing">
              <form class="search" {onsubmit}><Search/>
                <input type="search" value={(*text).clone()} maxlength="256" placeholder={t("搜索标题、事件 ID 或原文","Search title, event ID or content")}
                  oninput={move |e:InputEvent|edit.set(e.target_unchecked_into::<HtmlInputElement>().value())}/>
                <button type="submit" class="action">{t("搜索","Search")}</button>
              </form>
              <div class="line tablehead"><h2>{if query.is_empty(){t("事件记录","Records")}else{t("搜索结果","Results")}}</h2>
                 <div class="actions"><button title={t("上一页","Previous page")} disabled={pages.len()<2} onclick={back}><ArrowLeft/></button>
                 {pages.len()}<button title={t("下一页","Next page")} disabled={next.is_none()} onclick={more}><ArrowRight/></button></div></div>
              if p.size==0 {<p>{t("尚未收录事件","No entries yet")}</p>}
              else if let Ok(page)=&result {
                if page.entries.is_empty(){<p>{t("无匹配记录","No matching records")}</p>}
                <div class="rows">{for page.entries.iter().map(|row|{
                    let item=event(&row.entry);
                    let title=item.details.as_ref().map(|d|d.presentation.title.as_str()).unwrap_or(&item.id);
                    let subtitle=item.details.as_ref().map(|d|d.presentation.subtitle.as_str()).unwrap_or_default();
                    let at=item.recorded_at.chars().take(19).collect::<String>().replace("T"," ");
                    html!{<a class="record" aria-current={selected.is_some_and(|(i,_)|i==row.index).to_string()} href={format!("#record/{}/{}",row.index,p.size)}>
                       <code>{format!("#{}",row.index)}</code>
                       <span class="subject"><b title={title.to_owned()}>{title}</b>
                         <small>
                             if !subtitle.is_empty() {<span title={subtitle.to_owned()}>{subtitle}</span>}
                             if !at.is_empty() {<time datetime={item.recorded_at.clone()}>{at}{" UTC"}</time>}
                         </small></span>
                       <ChevronRight/>
                    </a>}
                })}</div>
              } else if let Err(view)=&result {{view.clone()}}
            </section>
            if let Some((index,size))=selected {
              <Detail key={format!("{index}/{size}")} {index} {size} current={p.current.clone()} expected={row(index).map(|r|r.entry.clone())}/>
            }
        </div>}
    }

    #[component]
    // verus-boundary af26445aa101c9ee26fcb2b4b026f9e8d9bcc1a66f42538aecd233d5c6eb2e65 Render a comparison of site data decided by accept_history and the Merkle verifier.
    fn Compare(p: &LogProps) -> Html {
        let from = use_state(|| p.size.saturating_sub(1).to_string());
        let to = use_state(|| p.size.to_string());
        let query = use_state(|| None::<(u64, u64)>);
        let range = from
            .parse::<u64>()
            .ok()
            .zip(to.parse::<u64>().ok())
            .filter(|(a, b)| a <= b && *b <= p.size);
        let path = query.map(|(a, b)| format!("consistency/{a}/{b}"));
        let proof = use_read::<Proof>(path);
        let input = |name: &'static str, value: UseStateHandle<String>| {
            let original = (*value).clone();
            let clear = query.clone();
            html! {<label>{name}<input type="number" min="0" max={p.size.to_string()} required=true value={original}
            oninput={move |e:InputEvent|{value.set(e.target_unchecked_into::<HtmlInputElement>().value());clear.set(None)}}/></label>}
        };
        let submit = query.clone();
        html! {<section class="tool">
          <h1>{t("比较检查点","Compare checkpoints")}</h1>
          <form onsubmit={move|e:SubmitEvent| {e.prevent_default();submit.set(range)}}>
            <div class="fields">{input(t("起始规模","Start size"),from)}{input(t("结束规模","End size"),to)}</div>
            <button class="action" disabled={range.is_none()}><GitCompareArrows/>{t("检查一致性","Check consistency")}</button>
            if range.is_none(){<span class="error">{t("请按递增顺序填写已有的检查点","Choose existing checkpoints in order")}</span>}
          </form>
          if let Some((a,b))=*query {
            {match proof {
                Ok(ref data @ Proof::Consistency{ref previous,ref checkpoint,..})=>{
                    let ok=accept_history(a,b,previous.size,checkpoint.size,b!=p.current.size || *checkpoint==p.current,merkle::verify(data,previous));
                    html!{<>
                        {status(ok,false)}
                        {for [previous,checkpoint].iter().map(|c|html!{<div class="line">
                           <strong>{format!("#{}",c.size)}</strong><code>{&c.root}</code>
                           {download(serde_json::to_string(c).unwrap(),format!("checkpoint-{}.json",c.size),"")}
                        </div>})}
                        <div class="line"><span>{format!("{} {}",t("新增条目","New records"),b-a)}</span>
                            {download(serde_json::to_string(data).unwrap(),format!("consistency-{a}-{b}.json"),t("一致性证明","Consistency proof"))}</div>
                    </>}
                }
                Ok(_)=>status(false,false),
                Err(view)=>view
            }}
          }
        </section>}
    }

    // verus-boundary ab823d4ca398c92283ba0656da0d88da9bf429d6195316a087a1b25d59c0d014 Decode a user-selected File in the browser without network requests.
    async fn file_json<T: DeserializeOwned>(file: File) -> Option<T> {
        let text = JsFuture::from(file.text()).await.ok()?.as_string()?;
        serde_json::from_str(&text).ok()
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Evidence {
        Proof(Proof),
        History(Vec<Snapshot>),
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Checkpoint(Checkpoint),
        History(Vec<Snapshot>),
    }

    // verus-boundary a03d32370c7ffe31e72eab2996437fd6a27076fc6011b7c6ffa7e4a28cb043f3 Route File API data through the shared Merkle proof and snapshot verifiers.
    async fn local_proof(file: File, prior: File) -> Option<String> {
        let saved = match file_json(prior).await? {
            Saved::Checkpoint(cp) => cp,
            Saved::History(history) => {
                let cp = &history.first()?.checkpoint;
                if !merkle::verify_snapshot(&history, cp) {
                    return None;
                }
                cp.clone()
            }
        };
        match file_json(file).await? {
            Evidence::Proof(proof) if merkle::verify(&proof, &saved) => {
                serde_json::to_string_pretty(&proof).ok()
            }
            Evidence::History(pages) if merkle::verify_snapshot(&pages, &saved) => {
                serde_json::to_string_pretty(&saved).ok()
            }
            _ => None,
        }
    }

    #[component]
    // verus-boundary 19d81b6876fc07a2c8a8d05023dff1d48a48fbe4bbd3556665ea6f85426d5fa7 Bind browser file selection and the standalone verification result to the local form.
    fn Local() -> Html {
        let proof = use_state(|| None::<File>);
        let prev = use_state(|| None::<File>);
        let result = use_state(|| None::<Option<String>>);
        let busy = use_state(|| false);
        let file_input = |name: &'static str, file: UseStateHandle<Option<File>>| {
            let visible = result.clone();
            html! {<label>{name}<input type="file" accept=".json" disabled={*busy} onchange={move |e:Event| {
                visible.set(None);
                file.set(e.target_unchecked_into::<HtmlInputElement>().files().and_then(|f|f.get(0)))
            }}/></label>}
        };
        let onsubmit = {
            let proof = proof.clone();
            let prev = prev.clone();
            let result = result.clone();
            let busy = busy.clone();
            move |e: SubmitEvent| {
                e.prevent_default();
                if let Some((file, prior)) = (*proof).clone().zip((*prev).clone()) {
                    let result = result.clone();
                    let busy = busy.clone();
                    busy.set(true);
                    result.set(None);
                    spawn_local(async move {
                        let checked = local_proof(file, prior).await;
                        result.set(Some(checked));
                        busy.set(false);
                    });
                }
            }
        };
        html! {<section class="tool">
            <h1>{t("离线核验","Offline verification")}</h1>
            <p>{t("文件仅在本机读取。包含证明和完整历史对应同一规模的检查点，一致性证明对应起始检查点。","Files stay on this device. Inclusion proofs and full histories require a checkpoint of the same size. Consistency proofs require the starting checkpoint.")}</p>
            <form {onsubmit}>
                {file_input(t("待核对的证明或完整历史","Proof or full history to check"),proof.clone())}
                {file_input(t("先前独立保存的检查点或完整历史","Previously saved checkpoint or full history"),prev.clone())}
                <button class="action" disabled={*busy||proof.is_none()||prev.is_none()}><FileCheck2/>{t("本地验证","Verify locally")}</button>
            </form>
            if let Some(value)=&*result {
                {status(value.is_some(),true)}
                if let Some(data)=value {
                    <pre>{data}</pre>
                }
            }
        </section>}
    }

    #[derive(Clone, Deserialize)]
    #[serde(rename_all = "lowercase")]
    enum TimestampState {
        Pending,
        Upgraded,
    }

    #[derive(Clone, Deserialize)]
    struct Timestamp {
        size: u64,
        root: String,
        status: TimestampState,
    }

    #[component]
    // verus-boundary 025a53f691c5a666868531eb6e3d970b148d3852d9f8242cf55a84ba3a8acecf Display the OTS service status and its two download URLs without asserting confirmation.
    fn Anchors(p: &SaveProps) -> Html {
        let latest = use_read::<Option<Timestamp>>(Some("anchors/latest".into()));
        html! {<section class="timestamp">
          <strong>{"OpenTimestamps"}</strong>
          {match latest {
              Err(view)=>view,
              Ok(None)=>html!{<span>{t("暂无时间戳","No timestamp yet")}</span>},
              Ok(Some(Timestamp{size,root,status}))=>{
                  let mismatch=size>p.checkpoint.size || (size==p.checkpoint.size && root!=p.checkpoint.root);
                  html!{<>
                    <code title={root.clone()}>{format!("#{size} · {}",label(&root,8))}</code>
                    <span>{match status{
                      TimestampState::Pending=>t("等待 Bitcoin 确认","Pending Bitcoin confirmation"),
                      TimestampState::Upgraded=>t("已取得 Bitcoin 证明，需独立核验","Bitcoin proof available · verify independently"),
                    }}</span>
                    if mismatch {<span class="error">{t("与当前检查点不匹配","Checkpoint mismatch")}</span>}
                    <div class="actions">
                        <a href={format!("/v1/anchors/{size}.txt")} download={format!("root-{size}.txt")}><Download/>{t("树根","Root")}{".txt"}</a>
                        <a href={format!("/v1/anchors/{size}.ots")} download={format!("root-{size}.txt.ots")}><Download/>{".ots"}</a>
                    </div>
                  </>}
              }
          }}
        </section>}
    }

    #[component]
    // verus-boundary da9b66ffdc75f7f36c86371a36cab89fc449403b0f8c5c15163123dd8ebacb0a Render hash navigation and checkpoint HTTP responses via Yew.
    fn App() -> Html {
        let hash = use_state(|| window().unwrap().location().hash().unwrap_or_default());
        let route = hash.clone();
        use_effect_with((), move |_| {
            let listener = EventListener::new(&window().unwrap(), "hashchange", move |_| {
                let w = window().unwrap();
                route.set(w.location().hash().unwrap_or_default());
                w.scroll_to_with_x_and_y(0.0, 0.0);
            });
            move || drop(listener)
        });
        let mode = match hash.as_str() {
            "#compare" => "compare",
            "#verify" => "verify",
            _ => "records",
        };
        let cp = use_read::<Checkpoint>((mode != "verify").then(|| "checkpoint".into()));
        let main = if mode == "verify" {
            html! {<Local/>}
        } else {
            match cp {
                Ok(cp) => html! {<>
                    <div class="summary">
                        <div class="metric"><Fingerprint/><div><small>{t("检查点","Checkpoint")}</small><strong>{format!("#{}",cp.size)}</strong></div></div>
                        <div class="metric"><div><small>{t("树根","Merkle root")}</small><code title={cp.root.clone()}>{label(&cp.root,12)}</code></div>
                           <CopyText value={cp.root.clone()}/></div>
                        <div class="actions">{download(serde_json::to_string(&cp).unwrap(),format!("checkpoint-{}.json",cp.size),t("检查点","Checkpoint"))}
                          <SaveHistory checkpoint={cp.clone()}/>
                          <button title={t("刷新","Refresh")} onclick={|_|{let _=window().unwrap().location().reload();}}><RefreshCw/></button>
                        </div>
                    </div>
                    <Anchors checkpoint={cp.clone()}/>
                    if mode=="records" { <Records size={cp.size} current={cp.clone()} hash={(*hash).clone()}/> }
                    else { <Compare size={cp.size} current={cp.clone()} hash={(*hash).clone()}/> }
                </>},
                Err(view) => view,
            }
        };
        html! {<>
            <header><div class="bar">
                <a class="logo" href={href("records")}><ListTree/>{"Lean4Human"}<span>{t("公开日志","Transparency")}</span></a>
                <nav>
                  <a href="#records" aria-current={(mode=="records").to_string()}><FileJson/>{t("事件","Records")}</a>
                  <a href="#compare" aria-current={(mode=="compare").to_string()}><GitCompareArrows/>{t("检查点","Compare")}</a>
                  <a href="#verify" aria-current={(mode=="verify").to_string()}><FileCheck2/>{t("本地验证","Verify file")}</a>
                </nav>
                <button class="language" onclick={change_language}><Globe/>{t("English","中文")}</button>
            </div></header>
            <main>{main}</main>
        </>}
    }

    #[wasm_bindgen(start)]
    // verus-boundary c3a4b5c1c8b09e98dfcd69f3555df597e3839cb4df08a8c512f98ee0e3ef44c8 Initialize the WebAssembly document language and mount the Yew application.
    pub fn start() {
        let document = window().unwrap().document().unwrap();
        document.set_title(t("Lean4Human 公开日志", "Lean4Human Transparency"));
        document
            .document_element()
            .unwrap()
            .set_attribute("lang", t("zh-CN", "en"))
            .unwrap();
        yew::Renderer::<App>::new().render();
    }
}
