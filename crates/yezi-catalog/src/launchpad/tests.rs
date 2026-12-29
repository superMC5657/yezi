use super::*;

const NOW: i64 = 1_800_000_000; // 2027-01-15T08:00:00Z

fn item(id: &str) -> RawLaunchpadItem {
    let (owner, repo) = id.rsplit_once('/').unwrap();
    RawLaunchpadItem {
        id: id.to_string(),
        name: repo.to_string(),
        owner: owner.to_string(),
        repo: repo.to_string(),
        forge: "github".to_string(),
        forge_host: "github.com".to_string(),
        maker_note: "hello".to_string(),
        launched_at: "2027-01-10T00:00:00Z".to_string(),
        discussion_repo: "superMC5657/yezi-launchpad".to_string(),
        discussion_number: 1,
        ..Default::default()
    }
}

fn pin(id: &str, until: &str, order: u32) -> RawLaunchpadPin {
    RawLaunchpadPin {
        id: id.to_string(),
        pin_until: until.to_string(),
        pin_tier: "sponsor".to_string(),
        pin_order: order,
    }
}

fn manifest(items: Vec<RawLaunchpadItem>, pinned: Vec<RawLaunchpadPin>) -> RawLaunchpadManifest {
    RawLaunchpadManifest {
        version: 1,
        generated_at: None,
        discussions_repo: None,
        pinned,
        items,
    }
}

const FUTURE: &str = "2027-02-01T00:00:00Z";
const PAST: &str = "2027-01-01T00:00:00Z";

#[test]
fn cached_gitlab_subgroups_use_the_declared_host_for_entries_and_pins() {
    let id = "gitlab:gitlab/team/tool";
    for (host, owner, expected) in [
        (
            "gitlab.com",
            "GitLab/team",
            "gitlab:gitlab.com/gitlab/team/tool",
        ),
        ("gitlab", "team", id),
    ] {
        let project = RawLaunchpadItem {
            forge: "gitlab".into(),
            forge_host: host.into(),
            owner: owner.into(),
            ..item(id)
        };
        let feed = sanitize_manifest(manifest(vec![project], vec![pin(id, FUTURE, 1)]));
        assert_eq!(feed.items[0].id, expected);
        assert_eq!(feed.pinned[0].id, expected);
    }
}

#[test]
fn gitlab_named_groups_and_instances_keep_pins_in_direct_and_mirror_feeds() {
    for group in ["mygitlab", "gitlab_tools"] {
        let raw = format!("gitlab:{group}/team/tool");
        let public = RawLaunchpadItem {
            forge: "gitlab".into(),
            forge_host: "gitlab.com".into(),
            owner: format!("{group}/team"),
            ..item(&raw)
        };
        let feed = manifest(vec![public], vec![pin(&raw, FUTURE, 1)]);
        validate_manifest_strict(&feed).unwrap();
        let clean = sanitize_manifest(feed);
        let (spot, _) = partition_spotlight_and_recent(&clean, NOW);
        assert_eq!(ids(&spot), [raw]);
        assert_eq!(
            spot[0].summary.core.forge_host.as_deref(),
            Some("gitlab.com")
        );
    }
}

#[test]
fn legacy_single_label_hosts_keep_distinct_nodes_and_pins() {
    for (host, private, public) in [
        (
            "intranet",
            "gitlab:intranet/team/tool",
            "gitlab:gitlab.com/intranet/team/tool",
        ),
        (
            "mygitlab",
            "gitlab:mygitlab./team/tool",
            "gitlab:mygitlab/team/tool",
        ),
        (
            "office",
            "gitlab:office./team/tool",
            "gitlab:office/team/tool",
        ),
    ] {
        let raw = format!("gitlab:{host}/team/tool");
        let local = RawLaunchpadItem {
            forge: "gitlab".into(),
            forge_host: host.into(),
            owner: "team".into(),
            discussion_number: 7,
            ..item(&raw)
        };
        let remote = RawLaunchpadItem {
            forge_host: "gitlab.com".into(),
            owner: format!("{host}/team"),
            discussion_number: 8,
            ..local.clone()
        };
        for (project, expected) in [(local.clone(), private), (remote.clone(), public)] {
            let feed = manifest(vec![project], vec![pin(&raw, FUTURE, 1)]);
            validate_manifest_strict(&feed).unwrap();
            let clean = sanitize_manifest(feed);
            assert_eq!(clean.pinned[0].id, expected);
            assert_eq!(clean.items[0].id, expected);
        }
        let feed = sanitize_manifest(manifest(vec![local, remote], vec![pin(&raw, FUTURE, 1)]));
        assert_eq!(feed.pinned[0].id, raw);
        assert_eq!(feed.items.len(), 2);
        for (item, expected, number) in [(&feed.items[0], private, 7), (&feed.items[1], public, 8)]
        {
            assert_eq!(item.id, expected);
            assert_eq!(item.discussion_number, number);
            let (coord, id) = parse_preflight_coord(expected).unwrap();
            assert_eq!(coord.host, item.forge_host);
            assert_eq!(id, expected);
        }
    }
}

fn ids(entries: &[LaunchpadEntry]) -> Vec<String> {
    entries.iter().map(|e| e.summary.core.id.clone()).collect()
}

#[test]
fn active_pin_goes_to_spotlight_only() {
    let m = manifest(
        vec![item("a/one"), item("b/two"), item("c/three")],
        vec![pin("b/two", FUTURE, 1)],
    );
    let (spot, recent) = partition_spotlight_and_recent(&m, NOW);
    assert_eq!(ids(&spot), vec!["b/two"]);
    assert!(spot[0].is_pinned);
    assert_eq!(spot[0].pin_tier.as_deref(), Some("sponsor"));
    assert_eq!(ids(&recent), vec!["a/one", "c/three"]);
    assert!(recent.iter().all(|e| !e.is_pinned));
}

#[test]
fn expired_pin_falls_back_to_recent() {
    let m = manifest(
        vec![item("a/one"), item("b/two")],
        vec![pin("b/two", PAST, 1)],
    );
    let (spot, recent) = partition_spotlight_and_recent(&m, NOW);
    assert!(spot.is_empty());
    assert_eq!(ids(&recent), vec!["a/one", "b/two"]);
    assert!(recent.iter().all(|e| !e.is_pinned && e.pin_until.is_none()));
}

#[test]
fn pin_until_equal_to_now_counts_as_expired() {
    let until = time::OffsetDateTime::from_unix_timestamp(NOW)
        .unwrap()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();
    let m = manifest(vec![item("a/one")], vec![pin("a/one", &until, 1)]);
    let (spot, recent) = partition_spotlight_and_recent(&m, NOW);
    assert!(spot.is_empty());
    assert_eq!(recent.len(), 1);
}

#[test]
fn more_than_four_active_pins_overflow_into_recent() {
    let items: Vec<_> = ["a/p1", "a/p2", "a/p3", "a/p4", "a/p5"]
        .iter()
        .map(|id| item(id))
        .collect();
    let pinned = vec![
        pin("a/p5", FUTURE, 5),
        pin("a/p1", FUTURE, 1),
        pin("a/p3", FUTURE, 3),
        pin("a/p2", FUTURE, 2),
        pin("a/p4", FUTURE, 4),
    ];
    let (spot, recent) = partition_spotlight_and_recent(&manifest(items, pinned), NOW);
    assert_eq!(spot.len(), SPOTLIGHT_MAX_SLOTS);
    assert_eq!(ids(&spot), vec!["a/p1", "a/p2", "a/p3", "a/p4"]);
    assert_eq!(ids(&recent), vec!["a/p5"]);
    assert!(!recent[0].is_pinned);
}

#[test]
fn invalid_duplicate_and_dangling_entries_are_skipped() {
    let mut bad = item("x/y");
    bad.id = "../etc".to_string();
    let m = manifest(
        vec![item("Acme/Hyper-Term"), item("acme/hyper-term"), bad],
        vec![
            pin("ghost/none", FUTURE, 1),
            pin("acme/hyper-term", "not-a-date", 2),
        ],
    );
    let (spot, recent) = partition_spotlight_and_recent(&m, NOW);
    assert!(spot.is_empty());
    assert_eq!(ids(&recent), vec!["acme/hyper-term"]);
}

#[test]
fn data_icons_are_stripped_in_parse_and_sanitize() {
    let mut it = item("a/one");
    it.icon = "data:image/png;base64,AAAA".to_string();
    it.maker.avatar_url = "data:image/svg+xml,<svg/>".to_string();
    let m = manifest(vec![it.clone()], vec![]);
    let (_, recent) = partition_spotlight_and_recent(&m, NOW);
    assert_eq!(recent[0].summary.core.icon, "");
    assert_eq!(recent[0].maker.avatar_url, "");

    let clean = sanitize_manifest(manifest(vec![it], vec![]));
    assert_eq!(clean.items[0].icon, "");
    assert_eq!(clean.items[0].maker.avatar_url, "");

    assert_eq!(sanitize_icon("https://x/icon.png"), "https://x/icon.png");
    assert_eq!(sanitize_icon("http://x/icon.png"), "");
    assert_eq!(sanitize_icon("javascript:alert(1)"), "");
}

#[test]
fn parse_manifest_rejects_wrong_version_and_bad_json() {
    assert!(parse_manifest("{\"version\":2,\"items\":[]}").is_err());
    assert!(parse_manifest("<html>").is_err());
    assert!(parse_manifest("{\"version\":1}").is_ok());
}

#[test]
fn strict_validation_rejects_bad_ids_and_dangling_pins() {
    let mut bad = item("a/one");
    bad.id = "not an id".to_string();
    assert!(validate_manifest_strict(&manifest(vec![bad], vec![])).is_err());
    assert!(validate_manifest_strict(&manifest(
        vec![item("a/one")],
        vec![pin("b/two", FUTURE, 1)]
    ))
    .is_err());
    assert!(validate_manifest_strict(&manifest(
        vec![item("a/one")],
        vec![pin("a/one", FUTURE, 1)]
    ))
    .is_ok());
}

#[test]
fn entry_projection_normalizes_platforms_and_discussion_url() {
    let mut it = item("a/one");
    it.platforms = vec![
        "Windows".to_string(),
        "linux".to_string(),
        "windows".to_string(),
        "beos".to_string(),
    ];
    it.discussion_url = String::new();
    it.discussion_number = 42;
    it.maker_note = "  line one\n line two ".to_string();
    it.stars_7d_delta = -5;
    let (_, recent) = partition_spotlight_and_recent(&manifest(vec![it], vec![]), NOW);
    let e = &recent[0];
    assert_eq!(e.summary.core.platforms, vec!["windows", "linux"]);
    assert_eq!(
        e.discussion_url,
        "https://github.com/superMC5657/yezi-launchpad/discussions/42"
    );
    assert_eq!(e.maker_note, "line one line two");
    assert_eq!(e.stars_7d_delta, 0);
    assert_eq!(e.summary.core.forge.as_deref(), Some("github"));
}

fn preflight_coord(input: &str) -> (crate::forge::UniversalRepoCoord, String) {
    parse_preflight_coord(input).expect("valid coord")
}

fn preflight_repo(license: Option<&str>) -> crate::forge::ForgeRepoInfo {
    crate::forge::ForgeRepoInfo::from_counts(
        "HyperTerm".to_string(),
        Some("GPU terminal".to_string()),
        Some(42),
        Some(5),
        Some("Rust".to_string()),
        Some("main".to_string()),
        Some("https://hyper.example.dev".to_string()),
    )
    .with_license_and_avatar(
        license.map(str::to_string),
        Some("https://avatars.githubusercontent.com/u/1?v=4".to_string()),
    )
}

fn preflight_asset(name: &str, size_bytes: u64) -> crate::models::ReleaseAsset {
    crate::models::ReleaseAsset {
        upstream_id: None,
        name: name.to_string(),
        download_url: format!("https://example.com/{name}"),
        size_bytes,
        sha256: None,
        os: String::new(),
        arch: String::new(),
        kind: String::new(),
        recommended: false,
        actions: None,
    }
}

fn preflight_release(
    tag: &str,
    assets: Vec<crate::models::ReleaseAsset>,
) -> crate::forge::ForgeReleaseInfo {
    crate::forge::ForgeReleaseInfo {
        tag_name: tag.to_string(),
        name: Some(tag.to_string()),
        body: None,
        published_at: None,
        assets,
    }
}

#[test]
fn preflight_coord_accepts_shorthand_at_prefix_and_forges() {
    let (c1, id1) = preflight_coord("@Acme/Hyper-Term");
    assert_eq!(c1.forge, crate::forge::ForgeType::GitHub);
    assert_eq!(id1, "acme/hyper-term");

    let (c2, id2) = preflight_coord("https://codeberg.org/FreeTube/FreeTube");
    assert_eq!(c2.forge, crate::forge::ForgeType::Codeberg);
    assert_eq!(id2, "codeberg:freetube/freetube");

    assert!(parse_preflight_coord("invalid query").is_none());
    assert!(!invalid_coord_preflight_result("bad").ok);
}

#[test]
fn preflight_accepts_mit_with_valid_assets_and_icon() {
    let (coord, id) = preflight_coord("acme/hyper-term");
    let repo = preflight_repo(Some("MIT"));
    let release = preflight_release(
        "v1.2.0",
        vec![
            preflight_asset("HyperTerm-1.2.0-setup.exe", 18_000_000),
            preflight_asset("HyperTerm-1.2.0.AppImage", 22_000_000),
            preflight_asset("SHA256SUMS", 512),
        ],
    );
    let allowed = crate::config::LicenseGateConfig::default().allowed;
    let res = evaluate_launchpad_preflight(LaunchpadPreflightInput {
        coord: &coord,
        canonical_id: &id,
        already_in_launchpad: false,
        already_in_catalog: false,
        repo_res: Ok(&repo),
        release_res: Ok(&release),
        icon_outcome: PreflightIconOutcome::AutoProbed(Some(
            "https://cdn.simpleicons.org/hyper".to_string(),
        )),
        allowed_licenses: &allowed,
    });
    assert!(res.ok);
    assert_eq!(res.canonical_id, "acme/hyper-term");
    assert_eq!(res.license, "MIT");
    assert_eq!(res.latest_version, "v1.2.0");
    assert_eq!(res.platforms, vec!["windows", "linux"]);
    assert_eq!(res.installable_asset_count, 2);
    assert!(res.has_checksum_manifest);
    assert_eq!(res.resolved_icon_url, "https://cdn.simpleicons.org/hyper");
    assert!(res
        .checks
        .iter()
        .all(|c| c.status == PreflightCheckStatus::Pass));
}

#[test]
fn license_preflight_distinguishes_review_from_approval_and_rejection() {
    let (coord, id) = preflight_coord("acme/tool");
    let gate = crate::config::LicenseGateConfig::default();
    let repo_release = preflight_release("v1", vec![preflight_asset("tool-setup.exe", 5_000_000)]);
    let check = |source: &str, allowed: &[String]| {
        let repo = preflight_repo(Some(source));
        let result = evaluate_launchpad_preflight(LaunchpadPreflightInput {
            coord: &coord,
            canonical_id: &id,
            already_in_launchpad: false,
            already_in_catalog: false,
            repo_res: Ok(&repo),
            release_res: Ok(&repo_release),
            icon_outcome: PreflightIconOutcome::AutoProbed(None),
            allowed_licenses: allowed,
        });
        let item = result
            .checks
            .into_iter()
            .find(|c| c.key == PreflightCheckKey::License)
            .unwrap();
        (result.ok, result.license, item)
    };
    for id in &gate.allowed {
        let (ok, _, item) = check(id, &gate.allowed);
        assert!(ok, "{id}");
        if yezi_model::license::no_claude_id(id).is_some() {
            assert_eq!(item.status, PreflightCheckStatus::Warn);
            assert!(item.detail.contains("人工复核"));
        } else {
            assert_eq!(item.status, PreflightCheckStatus::Pass);
        }
    }
    let (ok, id, item) = check("LicenseRef-MITNC-1.0", &gate.allowed);
    assert!(ok);
    assert_eq!(id, "MITNC-1.0");
    assert_eq!(item.status, PreflightCheckStatus::Warn);
    assert!(!check("MITNC", &["MIT".into()]).0);
    assert!(!check("MIT OR NO-CLAUDE", &gate.allowed).0);
}

#[test]
fn preflight_never_auto_passes_a_missing_or_conflicting_license_file() {
    let (coord, id) = preflight_coord("acme/tool");
    let repo = preflight_repo(Some("MIT"));
    let release = preflight_release("v1", vec![preflight_asset("tool-setup.exe", 5_000_000)]);
    let gate = crate::config::LicenseGateConfig::default();
    use crate::license_probe::{Assessment, Confidence, Failure};
    use PreflightCheckStatus::{Fail, Pass, Warn};
    let result = |id: &str, confidence| {
        Ok(Assessment {
            license: id.into(),
            confidence,
        })
    };
    for (evidence, expected) in [
        (result("MIT", Confidence::Verified), Pass),
        (result("MIT", Confidence::MissingText), Warn),
        (result("MIT", Confidence::Uncertain), Warn),
        (result("MITNC-1.0", Confidence::Uncertain), Warn),
        (
            Err(Failure::Read(crate::forge::LicenseReadError::Unavailable)),
            Fail,
        ),
        (Err(Failure::Closed), Fail),
        (Err(Failure::Conflict), Fail),
    ] {
        let result = super::preflight::evaluate_with_license(
            LaunchpadPreflightInput {
                coord: &coord,
                canonical_id: &id,
                already_in_launchpad: false,
                already_in_catalog: false,
                repo_res: Ok(&repo),
                release_res: Ok(&release),
                icon_outcome: PreflightIconOutcome::AutoProbed(None),
                allowed_licenses: &gate.allowed,
            },
            evidence,
        );
        assert_eq!(result.ok, expected != PreflightCheckStatus::Fail);
        assert_eq!(
            result
                .checks
                .iter()
                .find(|c| c.key == PreflightCheckKey::License)
                .unwrap()
                .status,
            expected
        );
    }
}

#[test]
fn preflight_blocks_noassertion_and_non_osi_licenses() {
    let (coord, id) = preflight_coord("acme/prop");
    let allowed = crate::config::LicenseGateConfig::default().allowed;
    let release = preflight_release("v1.0.0", vec![preflight_asset("app-setup.exe", 5_000_000)]);

    for bad_license in [Some("NOASSERTION"), Some("BUSL-1.1"), None] {
        let repo = preflight_repo(bad_license);
        let res = evaluate_launchpad_preflight(LaunchpadPreflightInput {
            coord: &coord,
            canonical_id: &id,
            already_in_launchpad: false,
            already_in_catalog: false,
            repo_res: Ok(&repo),
            release_res: Ok(&release),
            icon_outcome: PreflightIconOutcome::AutoProbed(None),
            allowed_licenses: &allowed,
        });
        assert!(!res.ok, "expected fail for license {:?}", bad_license);
        let check = res
            .checks
            .iter()
            .find(|c| c.key == PreflightCheckKey::License)
            .unwrap();
        assert_eq!(check.status, PreflightCheckStatus::Fail);
    }
}

#[test]
fn preflight_blocks_missing_or_source_only_releases() {
    let (coord, id) = preflight_coord("acme/no-bin");
    let repo = preflight_repo(Some("Apache-2.0"));
    let allowed = crate::config::LicenseGateConfig::default().allowed;

    let min_bytes = crate::config::get_project_config()
        .limits
        .installer_min_size_bytes();
    let src_only = preflight_release(
        "v0.1.0",
        vec![
            preflight_asset("app-0.1.0-source.tar.gz", 20_000_000),
            preflight_asset("tiny.exe", min_bytes),
        ],
    );
    let res1 = evaluate_launchpad_preflight(LaunchpadPreflightInput {
        coord: &coord,
        canonical_id: &id,
        already_in_launchpad: false,
        already_in_catalog: false,
        repo_res: Ok(&repo),
        release_res: Ok(&src_only),
        icon_outcome: PreflightIconOutcome::AutoProbed(None),
        allowed_licenses: &allowed,
    });
    assert!(!res1.ok);
    assert_eq!(
        res1.checks
            .iter()
            .find(|c| c.key == PreflightCheckKey::Release)
            .unwrap()
            .status,
        PreflightCheckStatus::Fail
    );

    let res2 = evaluate_launchpad_preflight(LaunchpadPreflightInput {
        coord: &coord,
        canonical_id: &id,
        already_in_launchpad: false,
        already_in_catalog: false,
        repo_res: Ok(&repo),
        release_res: Err("HTTP 404"),
        icon_outcome: PreflightIconOutcome::AutoProbed(None),
        allowed_licenses: &allowed,
    });
    assert!(!res2.ok);
    assert_eq!(
        res2.checks
            .iter()
            .find(|c| c.key == PreflightCheckKey::Release)
            .unwrap()
            .status,
        PreflightCheckStatus::Fail
    );
}

#[test]
fn preflight_blocks_invalid_custom_icon_scheme_and_warns_on_duplicates() {
    let (coord, id) = preflight_coord("acme/hyper-term");
    let repo = preflight_repo(Some("MIT"));
    let release = preflight_release("v1.0.0", vec![preflight_asset("app-setup.exe", 5_000_000)]);
    let allowed = crate::config::LicenseGateConfig::default().allowed;

    let bad_icon = evaluate_launchpad_preflight(LaunchpadPreflightInput {
        coord: &coord,
        canonical_id: &id,
        already_in_launchpad: true,
        already_in_catalog: true,
        repo_res: Ok(&repo),
        release_res: Ok(&release),
        icon_outcome: PreflightIconOutcome::CustomInvalidScheme("仅支持 https://".to_string()),
        allowed_licenses: &allowed,
    });
    assert!(!bad_icon.ok);
    assert!(bad_icon.already_in_launchpad);
    assert!(bad_icon.already_in_catalog);
    assert_eq!(
        bad_icon
            .checks
            .iter()
            .find(|c| c.key == PreflightCheckKey::Duplicate)
            .unwrap()
            .status,
        PreflightCheckStatus::Warn
    );
    assert_eq!(
        bad_icon
            .checks
            .iter()
            .find(|c| c.key == PreflightCheckKey::Icon)
            .unwrap()
            .status,
        PreflightCheckStatus::Fail
    );
}

#[test]
fn preflight_allows_gitlab_zero_size_assets_and_rejects_small_stubs() {
    let (coord, id) = preflight_coord("https://gitlab.com/inkscape/inkscape");
    let repo = preflight_repo(Some("GPL-2.0"));
    let allowed = crate::config::LicenseGateConfig::default().allowed;

    let gitlab_release = preflight_release(
        "v1.4.0",
        vec![
            preflight_asset("Inkscape-1.4-x86_64.AppImage", 0),
            preflight_asset("Inkscape-1.4-stub.exe", 512),
        ],
    );
    let ok_res = evaluate_launchpad_preflight(LaunchpadPreflightInput {
        coord: &coord,
        canonical_id: &id,
        already_in_launchpad: false,
        already_in_catalog: false,
        repo_res: Ok(&repo),
        release_res: Ok(&gitlab_release),
        icon_outcome: PreflightIconOutcome::AutoProbed(None),
        allowed_licenses: &allowed,
    });
    assert!(ok_res.ok);
    assert_eq!(ok_res.installable_asset_count, 1);
    assert_eq!(ok_res.platforms, vec!["linux"]);

    let stub_only_release = preflight_release(
        "v1.4.0",
        vec![preflight_asset("Inkscape-1.4-stub.exe", 512)],
    );
    let fail_res = evaluate_launchpad_preflight(LaunchpadPreflightInput {
        coord: &coord,
        canonical_id: &id,
        already_in_launchpad: false,
        already_in_catalog: false,
        repo_res: Ok(&repo),
        release_res: Ok(&stub_only_release),
        icon_outcome: PreflightIconOutcome::AutoProbed(None),
        allowed_licenses: &allowed,
    });
    assert!(!fail_res.ok);
    assert_eq!(fail_res.installable_asset_count, 0);
    assert!(fail_res.platforms.is_empty());
}

#[test]
fn community_invites_survive_snapshot_and_partition_but_stay_out_of_app_summary() {
    let raw = r#"{
        "version":1,"pinned":[{"id":"acme/one","pin_until":"2030-01-01T00:00:00Z"}],
        "items":[
            {"id":"acme/one","qq_group_url":" https://QM.QQ.COM/q/Ab_1-/ ",
             "discord_invite_url":"https://discord.gg/CaSe"},
            {"id":"acme/two","qq_group_url":42,"discord_invite_url":"HTTPS://DISCORD.COM/invite/D-2/"},
            {"id":"acme/three","qq_group_url":"https://qm.qq.com/q/A23","discord_invite_url":["bad"]},
            {"id":"acme/legacy"}
        ]
    }"#;
    let clean = sanitize_manifest(parse_manifest(raw).unwrap());
    let snapshot = serde_json::to_string(&clean).unwrap();
    let (spot, recent) = partition_spotlight_and_recent(&parse_manifest(&snapshot).unwrap(), NOW);
    assert_eq!(
        spot[0].qq_group_url.as_deref(),
        Some("https://qm.qq.com/q/Ab_1-")
    );
    assert_eq!(
        spot[0].discord_invite_url.as_deref(),
        Some("https://discord.gg/CaSe")
    );
    assert_eq!(
        recent[0].discord_invite_url.as_deref(),
        Some("https://discord.com/invite/D-2")
    );
    assert_eq!(recent[0].qq_group_url, None);
    assert_eq!(
        recent[1].qq_group_url.as_deref(),
        Some("https://qm.qq.com/q/A23")
    );
    assert_eq!(recent[1].discord_invite_url, None);
    let entry = serde_json::to_value(&spot[0]).unwrap();
    let legacy = serde_json::to_value(&recent[2]).unwrap();
    for key in ["qq_group_url", "discord_invite_url"] {
        assert!(entry[key].is_string());
        assert!(entry["summary"].get(key).is_none());
        assert!(legacy.get(key).is_none());
    }
}

#[test]
fn invalid_invite_is_dropped_without_rejecting_the_item_or_its_other_link() {
    for bad in [
        "",
        "  ",
        "javascript:alert(1)",
        "file:///tmp/no",
        "http://discord.gg/code",
        "https://discord.gg",
        "https://discord.gg/",
        "https://discord.gg@evil.test/code",
        "https://user@discord.gg/code",
        "https://discord.gg.evil.test/code",
        "https://discord.gg:443/code",
        "https://discord.gg/code?next=https://evil.test",
        "https://discord.gg/code#frag",
        "https://discord.com/channels/code",
        "https://discord.com/invite/../code",
        "https://discord.gg/%2F",
        "https://discord.gg/co de",
        "https://discord.gg/code\n",
        "https://discord.gg/code//",
        "https://discord.gg/中文",
        "https://qm.qq.com/q/",
        "https://qm.qq.com/q/a/b",
        "https://qm.qq.com/other/code",
        "https://qm.qq.com.evil.test/q/code",
        "https://qm.qq.com/q/a?key=b",
        r"https://qm.qq.com\@evil.test/q/code",
        &format!("https://discord.gg/{}", "x".repeat(512)),
    ] {
        let item: RawLaunchpadItem = serde_json::from_value(serde_json::json!({
            "id":"acme/app","qq_group_url":bad,"discord_invite_url":bad
        }))
        .unwrap();
        assert!(
            item.qq_group_url.is_none() && item.discord_invite_url.is_none(),
            "{bad:?}"
        );
    }
    let item: RawLaunchpadItem = serde_json::from_value(serde_json::json!({
        "id":"acme/app","qq_group_url":"https://discord.gg/abc","discord_invite_url":"https://qm.qq.com/q/abc"
    })).unwrap();
    assert!(item.qq_group_url.is_none() && item.discord_invite_url.is_none());
}
