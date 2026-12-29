use yezi_model::{
    canonical_app_id,
    coord::repo_id_from_api_endpoint,
    deeplink::{DeepLinkAction, DeepLinkParser},
    RepositoryUrlParser,
};

#[test]
fn launchpad_projects_round_trip_without_confusing_subgroups_and_hosts() {
    let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(
        "../../../tests/fixtures/launchpad-projects.json"
    ))
    .unwrap();
    for case in cases {
        let url = case["url"].as_str().unwrap();
        let expected = case["id"].as_str();
        assert_eq!(canonical_app_id(url).as_deref(), expected, "{url}");
        let Some(id) = expected else { continue };
        let coord = RepositoryUrlParser::parse(id).unwrap();
        assert_eq!(coord.host, case["host"]);
        assert_eq!(coord.owner, case["owner"]);
        assert_eq!(coord.repo, case["repo"]);
        assert_eq!(coord.to_app_id(), id);
        assert_eq!(
            RepositoryUrlParser::parse(&coord.project_url()),
            Some(coord.clone())
        );
        assert_eq!(
            DeepLinkParser::parse(&format!("yezi://launchpad/{id}")),
            Some(DeepLinkAction::LaunchpadApp { app_id: id.into() })
        );
        if id.starts_with("gitlab:") {
            let project = urlencoding::encode(&coord.owner);
            let endpoint = format!(
                "https://{}/api/v4/projects/{}%2F{}/releases",
                coord.host, project, coord.repo
            );
            assert_eq!(repo_id_from_api_endpoint(&endpoint).as_deref(), Some(id));
        }
    }
}
