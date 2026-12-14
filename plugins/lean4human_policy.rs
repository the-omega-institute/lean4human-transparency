#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
    ok == (epoch_valid && ids_valid && count <= 128 && count <= end && (count > 0 || end == 0)),
))]
pub fn window(end: u64, count: u64, epoch_valid: bool, ids_valid: bool) -> bool {
    epoch_valid && ids_valid && count <= 128 && count <= end && (count > 0 || end == 0)
}

// None requires a fresh catalog sweep. Some(0) is a duplicate publication.
#[cfg_attr(verus_keep_ghost,verus_spec(result => ensures
    (same_epoch && seen <= end && end - seen <= count) ==> result == Some((end - seen) as u64),
    (!same_epoch || seen > end || end - seen > count) ==> result.is_none(),
))]
pub fn missing(same_epoch: bool, seen: u64, end: u64, count: u64) -> Option<u64> {
    if same_epoch && seen <= end && end - seen <= count {
        Some(end - seen)
    } else {
        None
    }
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
    ok == (!more || (is_last && decreasing)),
))]
pub fn cursor(more: bool, is_last: bool, decreasing: bool) -> bool {
    !more || (is_last && decreasing)
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
    ok == (same_problem && same_source && valid_digest && valid_repository),
))]
pub fn binding(
    same_problem: bool,
    same_source: bool,
    valid_digest: bool,
    valid_repository: bool,
) -> bool {
    same_problem && same_source && valid_digest && valid_repository
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
    ok == (match_id && valid_commit && ordered && (absent || (attempt >= 1 && attempt <= 9007199254740991))),
))]
pub fn receipt(
    match_id: bool,
    valid_commit: bool,
    ordered: bool,
    absent: bool,
    attempt: u64,
) -> bool {
    match_id && valid_commit && ordered && (absent || (attempt >= 1 && attempt <= 9007199254740991))
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
    ok == (length>0 && length<=20 && !leading_zero && numeric),
))]
pub fn source_id(length: usize, leading_zero: bool, numeric: bool) -> bool {
    length > 0 && length <= 20 && !leading_zero && numeric
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures ok == (length>0 && length<=96 && valid)))]
pub fn problem(length: usize, valid: bool) -> bool {
    length > 0 && length <= 96 && valid
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
    ok == (problem && repository && target && commit && verdict),
))]
pub fn same_event(
    problem: bool,
    repository: bool,
    target: bool,
    commit: bool,
    verdict: bool,
) -> bool {
    problem && repository && target && commit && verdict
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
    ok == (github && credentials_absent && clean_path && exact_repo),
))]
pub fn repository_url(
    github: bool,
    credentials_absent: bool,
    clean_path: bool,
    exact_repo: bool,
) -> bool {
    github && credentials_absent && clean_path && exact_repo
}
