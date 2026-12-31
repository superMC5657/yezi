use super::*;
use crate::{analyze_release, classify_asset_fields, RawAsset, SizeGate, TargetHost};

fn asset(name: &str) -> ReleaseAsset {
    let (kind, os, arch) = classify_asset_fields(name);
    ReleaseAsset {
        upstream_id: None,
        name: name.into(),
        download_url: format!("https://example.invalid/{name}"),
        size_bytes: 25_000_000,
        sha256: None,
        os,
        arch,
        kind,
        recommended: false,
        actions: None,
    }
}

#[test]
fn raw_markers_are_distinct_from_legacy_presentation_fields() {
    let mut assets = [asset("Tool-release.apk")];
    assert_eq!(assets[0].arch, "arm64-v8a");
    for arch in ["arm64-v8a", "universal", "x86_64"] {
        assets[0].arch = arch.into();
        assets[0].recommended = true;
        let result = rank_apks(&assets, "owner/tool", &["arm64-v8a".into()]);
        assert_eq!(result.recommended, None);
        assert_eq!(
            result.candidates,
            [ApkCandidate {
                index: 0,
                abi: None
            }]
        );
    }
    for (name, abi) in [
        ("foo_arm64-v8a.apk", "arm64-v8a"),
        ("Foo.AARCH64.APK", "arm64-v8a"),
        ("foo-armeabi-v7a.apk", "armeabi-v7a"),
        ("Foo.armv7.apk", "armeabi-v7a"),
        ("foo-x86.apk", "x86"),
        ("foo_x86_64.apk", "x86_64"),
        ("foo-x86-64.apk", "x86_64"),
        ("foo_universal.apk", "universal"),
        ("foo-riscv64.apk", "riscv64"),
    ] {
        assert_eq!(apk_abi(name), Ok(Some(abi)), "{name}");
    }
    for name in ["Fooarm64.apk", "notuniversal.apk", "Tool-all.apk"] {
        assert_eq!(apk_abi(name), Ok(None));
    }
}

#[test]
fn follows_device_order_without_implied_guest_support_or_process_fallback() {
    let assets = [
        "LocalSend-1.19.1-android-arm32v7.apk",
        "LocalSend-1.19.1-android-arm64v8.apk",
        "LocalSend-1.19.1-android-x64.apk",
    ]
    .map(asset);
    let rank = |abis: &[&str]| {
        rank_apks(
            &assets,
            "localsend/localsend",
            &abis.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        )
    };
    let arm = rank(&["arm64-v8a"]);
    assert_eq!(arm.recommended, Some(1));
    assert_eq!(arm.candidates.len(), 1);
    assert_eq!(
        arm.excluded,
        [
            (0, ApkExclusion::UnsupportedAbi),
            (2, ApkExclusion::UnsupportedAbi)
        ]
    );
    assert_eq!(rank(&["x86_64", "arm64-v8a"]).recommended, Some(2));
    assert_eq!(rank(&["armeabi-v7a", "x86_64"]).recommended, Some(0));
    assert_eq!(rank(&["arm64-v8a", "armeabi-v7a"]).recommended, Some(1));
    assert!(rank(&["x86"]).candidates.is_empty());
    let unknown = rank(&[]);
    assert!(unknown.candidates.is_empty());
    assert!(unknown
        .excluded
        .iter()
        .all(|(_, reason)| *reason == ApkExclusion::DeviceUnknown));
}

#[test]
fn explicit_universal_fallback_precedes_unmarked_apks() {
    let assets = ["app-arm64.apk", "app.apk", "app-universal.apk"].map(asset);
    for device in [vec!["x86_64".into()], vec![]] {
        let result = rank_apks(&assets, "owner/app", &device);
        assert_eq!(result.recommended, Some(2));
        assert_eq!(
            result
                .candidates
                .iter()
                .map(|c| c.index)
                .collect::<Vec<_>>(),
            [2, 1]
        );
    }
    assert_eq!(
        rank_apks(&assets, "owner/app", &["arm64-v8a".into()]).recommended,
        Some(0)
    );
}

#[test]
fn same_tier_variants_need_an_explicit_choice_even_after_cache_round_trip() {
    let mut assets = [
        "app-play-arm64.apk",
        "app-foss-arm64.apk",
        "app-universal.apk",
        "app.apk",
        "app-x64.apk",
        "app-debug.apk",
    ]
    .map(asset);
    assets[0].recommended = true;
    assets[0].size_bytes *= 2;
    let check = |items: &[ReleaseAsset]| {
        let ranking = rank_apks(items, "owner/app", &["arm64-v8a".into()]);
        assert_eq!(ranking.recommended, None);
        let names: Vec<_> = ranking
            .candidates
            .iter()
            .map(|c| items[c.index].name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "app-foss-arm64.apk",
                "app-play-arm64.apk",
                "app-universal.apk",
                "app.apk"
            ]
        );
        let excluded: Vec<_> = ranking
            .excluded
            .iter()
            .map(|(i, r)| (items[*i].name.as_str(), r.code()))
            .collect();
        assert_eq!(
            excluded,
            [
                ("app-debug.apk", "debug"),
                ("app-x64.apk", "unsupported_abi")
            ]
        );
    };
    check(&assets);
    let mut cached: Vec<ReleaseAsset> =
        serde_json::from_slice(&serde_json::to_vec(&assets).unwrap()).unwrap();
    for _ in 0..cached.len() {
        cached.rotate_left(1);
        check(&cached);
    }
    cached.reverse();
    check(&cached);
}

#[test]
fn rejects_invalid_ambiguous_and_non_standalone_artifacts() {
    use ApkExclusion::*;
    let rejected = [
        ("Tool.aab", Bundle),
        ("Tool.apks", Bundle),
        ("Tool.xapk", Bundle),
        ("Tool.exe", NotApk),
        ("Tool-arm64.apk.sha256", Checksum),
        ("Tool-checksums.txt", Checksum),
        ("Tool-debug.apk", Debug),
        ("Tool-androidTest.apk", Debug),
        ("Tool-unsigned.apk", InvalidAsset),
        ("split_config.arm64_v8a.apk", Split),
        ("base.apk", Split),
        ("base-master.apk", Split),
        ("config.en.apk", Split),
        ("Tool-helper-arm64.apk", Companion),
        ("Tool-companion.apk", Companion),
        ("Tool-CLI.apk", Companion),
        ("Tool-wear.apk", Companion),
        ("Tool-universal-arm64.apk", AmbiguousAbi),
        ("Tool-x86_arm64.apk", AmbiguousAbi),
        ("Tool-64bit.apk", AmbiguousAbi),
        ("Tool-arm.apk", AmbiguousAbi),
        ("sunshine_2026.914.233613_alpine3.24_aarch64.apk", NotApk),
        ("k9s_linux_arm64.apk", NotApk),
        ("../Tool.apk", InvalidAsset),
        ("Tool.apk", InvalidAsset),
        ("Tool.apk", InvalidAsset),
    ];
    let assets = rejected.map(|(name, _)| asset(name));
    let result = rank_apks(&assets, "owner/tool", &["arm64-v8a".into(), "x86".into()]);
    assert_eq!(result.recommended, None);
    assert!(result.candidates.is_empty());
    assert_eq!(result.excluded.len(), rejected.len());
    for (index, reason) in result.excluded {
        assert_eq!(reason, rejected[index].1, "{}", assets[index].name);
    }
    let mut small = asset("Tool.apk");
    small.size_bytes = 0;
    assert_eq!(
        rank_apks(&[small], "owner/tool", &[]).excluded,
        [(0, InvalidAsset)]
    );
}

#[test]
fn feature_splits_require_a_matching_master_in_the_same_release() {
    let abis = ["arm64-v8a".into()];
    let mut files = [
        "feature-arm64_v8a.apk",
        "feature-master.apk",
        "feature-x86_64.apk",
        "feature-xxhdpi.apk",
        "feature-en.apk",
    ]
    .map(asset);
    for _ in 0..files.len() {
        let result = rank_apks(&files, "owner/tool", &abis);
        assert_eq!(result.recommended, None);
        assert!(result.candidates.is_empty());
        assert_eq!(result.excluded.len(), files.len());
        assert!(result
            .excluded
            .iter()
            .all(|(_, r)| *r == ApkExclusion::Split));
        files.rotate_left(1);
    }
    let files = [
        "feature-arm64_v8a.apk",
        "other-master.apk",
        "feature-linux-arm64.deb",
        "feature-master.apk.sig",
    ]
    .map(asset);
    assert_eq!(rank_apks(&files, "owner/tool", &abis).recommended, Some(0));
}

#[test]
fn original_inventory_can_explain_filtered_rows_but_not_select_by_name() {
    use ApkExclusion::*;
    let inventory = ApkInventory::new([
        "feature-master.apk",
        "feature-arm64_v8a.apk",
        "feature-universal.apk",
    ]);
    for (name, reason) in [
        ("README.md", NotApk),
        ("latest.yml", NotApk),
        ("SHA256SUMS", Checksum),
        ("Tool.sig", Checksum),
        ("Tool.apk.asc", Checksum),
        ("Tool.apk.minisig", Checksum),
        ("Tool.apk.gpg", Checksum),
        ("Tool.apk.sha512", Checksum),
        ("Tool.md5sum", Checksum),
        ("Tool-sha256.apk", Checksum),
        ("Tool.apks", Bundle),
        ("Tool.split.arm64-v8a.apk", Split),
        ("feature-arm64_v8a.apk", Split),
        ("Tool-helper.apk", Companion),
    ] {
        assert_eq!(
            inventory.filename_exclusion(name, "owner/tool"),
            Some(reason),
            "{name}"
        );
    }
    assert_eq!(
        inventory.filename_exclusion("Tool-helper.apk", "owner/tool-helper"),
        None
    );
    assert_eq!(
        inventory.filename_exclusion("Tool-arm64.apk", "owner/tool"),
        None
    );
    let rows = [
        asset("feature-arm64_v8a.apk"),
        asset("feature-universal.apk"),
    ];
    let result = inventory.rank_apks(&rows, "owner/tool", &["arm64-v8a".into()]);
    assert_eq!(result.recommended, Some(1));
    assert_eq!(result.excluded, [(0, Split)]);
}

#[test]
fn desktop_recommendations_do_not_promote_or_drop_apks() {
    let assets = [
        "App-arm64.apk",
        "App-x86_64.apk",
        "App.exe",
        "App.dmg",
        "App.AppImage",
    ]
    .map(asset);
    let raw = RawAsset::from_release_assets(&assets);
    for (os, expected) in [
        (DetectedOs::Windows, "App.exe"),
        (DetectedOs::MacOS, "App.dmg"),
        (DetectedOs::Linux, "App.AppImage"),
    ] {
        for arch in [DetectedArch::Aarch64, DetectedArch::X86_64] {
            let host = TargetHost::new(os, arch);
            let result = analyze_release(&raw, &Default::default(), "app", host, SizeGate::Strict);
            let rank = rank_apks(&result.assets, "owner/app", &["arm64-v8a".into()]);
            assert_eq!(
                result.assets[rank.recommended.unwrap()].name,
                "App-arm64.apk"
            );
            let picks: Vec<_> = result
                .assets
                .iter()
                .filter(|a| a.recommended)
                .map(|a| &a.name)
                .collect();
            assert_eq!(picks, [expected]);
            let apks: Vec<_> = result
                .assets
                .into_iter()
                .filter(|a| a.kind == "apk")
                .collect();
            assert_eq!(apks.len(), 2);
            assert!(crate::select_best_asset_for_repo_and_host(&apks, "app", host).is_none());
        }
    }
}
