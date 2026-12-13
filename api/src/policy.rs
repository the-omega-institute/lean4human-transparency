#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// Some(true) appends, Some(false) returns an existing index. Conflicting payloads fail closed.
#[cfg_attr(verus_keep_ghost,verus_spec(result => ensures
    !known ==> result == Some(true),
    known && same ==> result == Some(false),
    known && !same ==> result.is_none(),
))]
pub fn append(known: bool, same: bool) -> Option<bool> {
    if !known {
        Some(true)
    } else if same {
        Some(false)
    } else {
        None
    }
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
  ok == (size <= latest && (index < size || (prefix && index == size))),
))]
pub fn range(index: u64, size: u64, latest: u64, prefix: bool) -> bool {
    size <= latest && (index < size || (prefix && index == size))
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
   ok == (limit >= 1 && limit <= 100 && length <= 256 && !nul && before <= 9007199254740991),
))]
pub fn page(limit: u64, length: usize, nul: bool, before: u64) -> bool {
    limit >= 1 && limit <= 100 && length <= 256 && !nul && before <= 9007199254740991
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
    ok == (match_id && valid_commit && ordered && attempt >= 1 && attempt <= 9007199254740991),
))]
pub fn receipt(match_id: bool, valid_commit: bool, ordered: bool, attempt: u64) -> bool {
    match_id && valid_commit && ordered && attempt >= 1 && attempt <= 9007199254740991
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
    ok == (matches_space && nonempty),
))]
pub fn route(matches_space: bool, nonempty: bool) -> bool {
    matches_space && nonempty
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
   ok == (finished && new_root && (!prefix || old_root)),
))]
pub fn verified_path(finished: bool, new_root: bool, prefix: bool, old_root: bool) -> bool {
    finished && new_root && (!prefix || old_root)
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
    ok == (start<=size && size<=latest && limit>=1 && limit<=1000),
))]
pub fn snapshot(start: u64, size: u64, latest: u64, limit: u64) -> bool {
    start <= size && size <= latest && limit >= 1 && limit <= 1000
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
    ok == (complete && matching_root && matching_count),
))]
pub fn snapshot_matches(complete: bool, matching_root: bool, matching_count: bool) -> bool {
    complete && matching_root && matching_count
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures ok == (length==64 && lower_hex)))]
pub fn hash_shape(length: usize, lower_hex: bool) -> bool {
    length == 64 && lower_hex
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
    ok == (size<=9007199254740991 && hash && (size>0 || empty)),
))]
pub fn checkpoint(size: u64, hash: bool, empty: bool) -> bool {
    size <= 9007199254740991 && hash && (size > 0 || empty)
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
  ok == (old_size<=new_size && valid_current && valid_saved && same_anchor && matching_path),
))]
pub fn accepted(
    old_size: u64,
    new_size: u64,
    valid_current: bool,
    valid_saved: bool,
    same_anchor: bool,
    matching_path: bool,
) -> bool {
    old_size <= new_size && valid_current && valid_saved && same_anchor && matching_path
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
  ok == (old && new_root && path_empty),
))]
pub fn trivial_prefix(old: bool, new_root: bool, path_empty: bool) -> bool {
    old && new_root && path_empty
}

#[cfg_attr(verus_keep_ghost,verus_spec(left => ensures left == (index%2 == 1 || index == last)))]
pub fn sibling_left(index: u64, last: u64) -> bool {
    index % 2 == 1 || index == last
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
  ok == (canonical && value<=9007199254740991),
))]
pub fn route_number(value: u64, canonical: bool) -> bool {
    canonical && value <= 9007199254740991
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures ok == (failed==0)))]
pub fn complete(failed: usize) -> bool {
    failed == 0
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures ok == (code >= 200 && code < 300)))]
pub fn source_status(code: u16) -> bool {
    code >= 200 && code < 300
}
