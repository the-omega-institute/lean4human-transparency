#[path = "../src/policy.rs"]
mod policy;
#[path = "../src/sources.rs"]
mod sources;
use policy::*;
use serde_json::json;

#[test]
fn deployment_requires_a_full_asset_fingerprint() {
    assert!(fingerprint(8, true));
    assert!(!fingerprint(8, false));
    assert!(!fingerprint(7, true));
    assert!(!fingerprint(9, true));
}

#[test]
fn source_configuration_can_add_or_disable_a_plugin_without_overwriting_other_settings() {
    let existing = json!({"SOURCE_URL":"https://one.example"});
    let extra =
        json!({"SOURCE_URL":"https://one.example","SECOND_SOURCE_URL":"https://two.example"});
    assert!(sources::valid(&existing));
    assert!(sources::valid(&extra));
    assert!(sources::valid(&json!({})));
    for invalid in [
        json!({"LOG_DIR":"https://one.example"}),
        json!({"SOURCE_URL":"http://one.example"}),
        json!({"SOURCE_URL":"https://token@one.example"}),
        json!({"SOURCE_URL":"https://one.example/a"}),
        json!({"SOURCE_URL":"https://one.example?token=secret"}),
        json!({"SOURCE_URL":2}),
        json!({"bad_SOURCE_URL":"https://one.example"}),
        json!(null),
    ] {
        assert!(!sources::valid(&invalid));
    }
    let staging = sources::settings(false).unwrap();
    let production = sources::settings(true).unwrap();
    assert_ne!(staging, production);
}

#[test]
fn deployments_change_only_image_and_source_settings() {
    let current = json!({"env":{"SOURCE_URL":"https://one.example"},"image":"old","port":8080,"volumes":["history"]});
    let mut desired = current.clone();
    assert_eq!(sources::compare(&current, &desired), Some(true));
    desired["env"]["OTHER_SOURCE_URL"] = json!("https://two.example");
    assert_eq!(sources::compare(&current, &desired), Some(false));
    assert_eq!(sources::compare(&desired, &current), Some(false));
    desired["image"] = json!("new");
    assert_eq!(sources::compare(&current, &desired), Some(false));
    desired["volumes"] = json!([]);
    assert_eq!(sources::compare(&current, &desired), None);
    let mut drift = current.clone();
    drift["env"]["LOG_DIR"] = json!("/tmp");
    assert_eq!(sources::compare(&drift, &current), None);
}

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
