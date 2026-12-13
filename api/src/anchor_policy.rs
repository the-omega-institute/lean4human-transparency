#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// Some(true) means that there is a Bitcoin path, not that it has been verified.
#[cfg_attr(verus_keep_ghost,verus_spec(result => ensures
    bitcoin ==> result == Some(true),
    !bitcoin && trusted_pending ==> result == Some(false),
    !bitcoin && !trusted_pending ==> result.is_none(),
))]
pub fn receipt(bitcoin: bool, trusted_pending: bool) -> Option<bool> {
    if bitcoin {
        Some(true)
    } else if trusted_pending {
        Some(false)
    } else {
        None
    }
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
    ok == (canonical_origin && allowed_calendar && valid_length),
))]
pub fn pending(canonical_origin: bool, allowed_calendar: bool, valid_length: bool) -> bool {
    canonical_origin && allowed_calendar && valid_length
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
    ok == (size > 0 && size <= 9007199254740991 && canonical),
))]
pub fn size_ok(size: u64, canonical: bool) -> bool {
    size > 0 && size <= 9007199254740991 && canonical
}

#[cfg_attr(verus_keep_ghost,verus_spec(ok => ensures
    ok == (used <= 10000 && chunk <= 10000 - used),
))]
pub fn fits(used: usize, chunk: usize) -> bool {
    used <= 10000 && chunk <= 10000 - used
}
