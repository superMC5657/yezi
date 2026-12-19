//! Cross-shell assertions over the same data consumed by the Tauri parity checks.
use crate::{date_utils, homepage, installed_view, launchpad_models as lp, share};
use serde_json::Value;

fn golden() -> Value {
    serde_json::from_str(include_str!("../tests/fixtures/domain27_shared.json")).unwrap()
}

fn value_str(value: &Value) -> &str {
    value.as_str().unwrap()
}

#[test]
fn canonical_homepages_and_offset_sorting_match_shared_golden() {
    let fixture = golden();
    for link in fixture["urls"].as_array().unwrap() {
        let s = |key: &str| value_str(&link[key]);
        assert_eq!(
            homepage::external_homepage(Some(s("input")), Some(s("host")), s("owner"), s("repo"))
                .is_some(),
            link["canonicalVisible"].as_bool().unwrap(),
            "{}",
            s("case"),
        );
    }
    for row in fixture["timestamps"].as_array().unwrap() {
        assert_eq!(
            date_utils::parse_iso_timestamp_ms(value_str(&row[0])),
            row[1].as_i64(),
            "{}",
            row[0]
        );
    }
    let launch = &fixture["launchpad"];
    let entries: Vec<lp::LaunchpadEntry> =
        serde_json::from_value(launch["entries"].clone()).unwrap();
    for mode in [
        lp::LaunchpadSortMode::Latest,
        lp::LaunchpadSortMode::Discussions,
        lp::LaunchpadSortMode::Recommended,
    ] {
        let ranked = lp::sort_launchpad_entries(&entries, mode, launch["nowMs"].as_f64().unwrap());
        let ids = ranked
            .iter()
            .map(|entry| entry.summary.core.id.as_str())
            .collect::<Vec<_>>();
        let expected: Vec<_> = launch["orders"][mode.as_str()]
            .as_array()
            .unwrap()
            .iter()
            .map(value_str)
            .collect();
        assert_eq!(ids, expected, "{}", mode.as_str());
    }
}

#[test]
fn shared_installed_rules_formats_and_share_artifacts() {
    let fixture = golden();
    let installed = &fixture["installed"];
    let apps: Vec<_> = serde_json::from_value(installed["rows"].clone()).unwrap();
    let rules: Vec<crate::models::UpdateRule> =
        serde_json::from_value(installed["rules"].clone()).unwrap();
    let updates: Vec<crate::models::UpdateItem> =
        serde_json::from_value(installed["updates"].clone()).unwrap();
    let rules = rules
        .into_iter()
        .map(|row| (row.app_id.clone(), row))
        .collect();
    let updates = updates
        .into_iter()
        .map(|row| (row.app_id.clone(), row))
        .collect();
    let found = installed_view::select_updatable_installed(&apps, &rules, &updates);
    assert_eq!(
        found
            .iter()
            .map(|row| row.app_id.as_str())
            .collect::<Vec<_>>(),
        installed["updatable"]
            .as_array()
            .unwrap()
            .iter()
            .map(value_str)
            .collect::<Vec<_>>()
    );
    let stats = installed_view::compute_installed_stats(&apps, &rules, &updates);
    for (name, count) in [
        ("allCount", stats.all_count),
        ("updatableCount", stats.updatable_count),
        ("frozenCount", stats.frozen_count),
        ("hiddenCount", stats.hidden_count),
    ] {
        assert_eq!(count as u64, installed["stats"][name].as_u64().unwrap());
    }
    for pair in fixture["formats"].as_array().unwrap() {
        assert_eq!(
            installed_view::format_bytes(pair[0].as_u64().unwrap()),
            value_str(&pair[1])
        );
    }
    for pair in fixture["fallbacks"].as_array().unwrap() {
        assert_eq!(
            installed_view::infer_installed_fallback_platforms(
                value_str(&pair[0]),
                value_str(&pair[1])
            ),
            [value_str(&pair[2])]
        );
    }
    for pair in fixture["labels"].as_array().unwrap() {
        assert_eq!(
            installed_view::format_install_method_label(value_str(&pair[0])),
            value_str(&pair[1])
        );
    }
    for row in fixture["badges"].as_array().unwrap() {
        let input = |key: &str| value_str(&row["input"][key]);
        let expect = |key: &str| value_str(&row["expect"][key]);
        let art = share::build_share_badge_artifacts(
            input("id"),
            input("name"),
            if input("kind") == "catalog" {
                share::ShareBadgeKind::Catalog
            } else {
                share::ShareBadgeKind::Launchpad
            },
            if input("style") == "light" {
                share::ShareBadgeStyle::Light
            } else {
                share::ShareBadgeStyle::Dark
            },
            if input("linkTarget") == "landing" {
                share::ShareBadgeLinkTarget::Landing
            } else {
                share::ShareBadgeLinkTarget::DeepLink
            },
            Some(input("landingUrl")),
            "https://fallback.example.org",
        );
        assert_eq!(art.deep_link_url, expect("deep"));
        assert_eq!(art.shields_badge_url, expect("badge"));
        assert!(art.html_snippet.contains(expect("htmlAlt")));
        assert!(art.markdown_snippet.ends_with(expect("mdLinked")));
    }
    let input = &fixture["collection"]["input"];
    let apps: Vec<_> = serde_json::from_value(input["apps"].clone()).unwrap();
    let s = |k: &str| value_str(&input[k]);
    assert_eq!(
        share::build_collection_markdown(
            s("title"),
            s("note"),
            &apps,
            s("deepLinkUrl"),
            false,
            s("fallbackHeading")
        ),
        value_str(&fixture["collection"]["expected"])
    );
}
