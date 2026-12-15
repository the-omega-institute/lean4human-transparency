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

#[cfg_attr(verus_keep_ghost,verus_spec(delay => ensures
    delay as int == if 2 * (previous as int) <= ceiling as int {
        2 * (previous as int)
    } else {
        ceiling as int
    },
))]
pub fn next_sweep_retry(previous: u64, ceiling: u64) -> u64 {
    if previous <= ceiling / 2 {
        previous * 2
    } else {
        ceiling
    }
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures ok == (code >= 200 && code < 300)))]
pub fn source_status(code: u16) -> bool {
    code >= 200 && code < 300
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures ok == (https && canonical)))]
pub fn public_origin(https: bool, canonical: bool) -> bool {
    https && canonical
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures ok == !equal))]
pub fn changed(equal: bool) -> bool {
    !equal
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures ok == (size>0 && (size>attempted || due))))]
pub fn anchor_due(size: u64, attempted: u64, due: bool) -> bool {
    size > 0 && (size > attempted || due)
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures ok == (
    (48 <= b && b <= 57) || (65 <= b && b <= 90) || (97 <= b && b <= 122) || b == 45 || b == 95
)))]
pub fn asset_byte(b: u8) -> bool {
    (b >= 48 && b <= 57) || (b >= 65 && b <= 90) || (b >= 97 && b <= 122) || b == 45 || b == 95
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures ok == (length>9 && separator && allowed && (js || css))))]
pub fn asset(length: usize, separator: bool, allowed: bool, js: bool, css: bool) -> bool {
    length > 9 && separator && allowed && (js || css)
}
