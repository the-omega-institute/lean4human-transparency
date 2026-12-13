#[path = "../src/policy.rs"]
mod policy;
use policy::*;

#[test]
fn retained_volume_requires_identity_and_settings() {
    assert_eq!(write(false, false, false, false, false), None);
    assert_eq!(write(true, false, false, false, false), Some(true));
    assert_eq!(write(true, true, false, true, false), None);
    assert_eq!(write(false, true, true, false, false), None);
    assert_eq!(write(false, true, true, true, false), Some(true));
    assert_eq!(write(false, true, true, true, true), Some(false));
}

#[test]
fn stale_releases_and_nonserving_pods_fail() {
    assert!(generation(2, 3, true));
    assert!(generation(3, 3, false));
    assert!(!generation(3, 5, true));
    assert!(!generation(u64::MAX, 0, true));
    assert!(!ready(true, false, true, true));
    assert!(!ready(true, true, true, false));
    assert!(ready(true, true, true, true));
}

#[test]
fn distinct_valid_branches_and_single_endpoint() {
    assert_eq!(branch(true, false), Some(true));
    assert_eq!(branch(false, true), Some(false));
    assert_eq!(branch(false, false), None);
    assert!(!endpoint(2, true, false));
    assert!(!endpoint(1, true, true));
    assert!(endpoint(1, true, false));
}
