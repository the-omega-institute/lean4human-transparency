#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_spec(ok =>
    ensures ok == (want < size && want == index && size == observed_size && bytes_match && verified)
))]
pub fn accept_entry(
    want: u64,
    size: u64,
    index: u64,
    observed_size: u64,
    bytes_match: bool,
    verified: bool,
) -> bool {
    want < size && want == index && size == observed_size && bytes_match && verified
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok =>
    ensures ok == (from <= to && from == previous && to == current && anchor_matches && verified)
))]
pub fn accept_history(
    from: u64,
    to: u64,
    previous: u64,
    current: u64,
    anchor_matches: bool,
    verified: bool,
) -> bool {
    from <= to && from == previous && to == current && anchor_matches && verified
}

#[cfg_attr(verus_keep_ghost, verus_spec(ok =>
    ensures ok == (same_root && start <= size && count <= size - start &&
       next == start + count && (next == size || start < next))
))]
pub fn accept_page(start: u64, size: u64, count: u64, next: u64, same_root: bool) -> bool {
    same_root
        && start <= size
        && count <= size - start
        && next == start + count
        && (next == size || start < next)
}
