use yezi_model::launchpad_models::discussion_binding;

#[test]
fn published_discussion_coordinates_match_the_shared_examples() {
    let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(
        "../../../tests/fixtures/launchpad-discussions.json"
    ))
    .unwrap();
    for row in cases {
        assert_eq!(
            discussion_binding(
                row["repo"].as_str().unwrap(),
                row["number"].as_u64().unwrap(),
                row["url"].as_str().unwrap()
            ),
            row["bound"],
            "{row}"
        );
    }
}
