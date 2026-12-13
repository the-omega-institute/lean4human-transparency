#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    r == (if production == staging {None} else {Some(production)}),
))]
pub fn branch(production: bool, staging: bool) -> Option<bool> {
    if production == staging {
        None
    } else {
        Some(production)
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    r == (if !present && production { Some(true) }
        else if present && identity && fixed { Some(!same) } else { None }),
))]
pub fn write(
    production: bool,
    present: bool,
    identity: bool,
    fixed: bool,
    same: bool,
) -> Option<bool> {
    if !present && production {
        Some(true)
    } else if present && identity && fixed {
        Some(!same)
    } else {
        None
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    r == (actual > 0 && actual as int == old as int + (if changed {1int} else {0int})),
))]
pub fn generation(old: u64, actual: u64, changed: bool) -> bool {
    actual > 0
        && (if changed {
            actual - 1 == old
        } else {
            actual == old
        })
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == (phase && serving && one && image)))]
pub fn ready(phase: bool, serving: bool, one: bool, image: bool) -> bool {
    phase && serving && one && image
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == (count==1 && valid && !duplicate)))]
pub fn endpoint(count: usize, valid: bool, duplicate: bool) -> bool {
    count == 1 && valid && !duplicate
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == (named && https && origin)))]
pub fn source_setting(named: bool, https: bool, origin: bool) -> bool {
    named && https && origin
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == (length == 8 && valid)))]
pub fn fingerprint(length: usize, valid: bool) -> bool {
    length == 8 && valid
}

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
    r == (if allowed && fixed { Some(same) } else { None }),
))]
pub fn settings_match(allowed: bool, fixed: bool, same: bool) -> Option<bool> {
    if allowed && fixed {
        Some(same)
    } else {
        None
    }
}
