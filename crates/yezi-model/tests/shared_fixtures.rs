use yezi_model::{deeplink::build_collection_deeplink, scan_dirs};

#[test]
fn build_collection_deeplink_matches_share_wire_fixture() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/collection-share.json"
    ))
    .unwrap();
    let ids = fixture["appIds"].as_array().unwrap();
    let built = build_collection_deeplink(
        fixture["title"].as_str().unwrap(),
        fixture["note"].as_str(),
        ids.iter().map(|id| id.as_str().unwrap()),
    );
    assert_eq!(serde_json::to_value(built).unwrap(), fixture["result"]);
}

#[test]
fn pure_scan_dirs_validation_rejects_unsafe_paths() {
    let invalid: Vec<String> = serde_json::from_str(include_str!(
        "../../../tests/fixtures/unsafe-scan-dirs.json"
    ))
    .unwrap();
    for bad in invalid {
        assert!(
            scan_dirs::validate_and_normalize_pure(std::slice::from_ref(&bad)).is_err(),
            "{bad:?} must be rejected"
        );
        let json = serde_json::to_string(&[&bad]).unwrap();
        assert!(
            scan_dirs::parse_and_validate_json(&json).is_err(),
            "{bad:?}"
        );
    }
}
