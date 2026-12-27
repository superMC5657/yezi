//! Replay public Release metadata offline. No URLs or executable payloads are needed.
use super::*;
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::{fs, path::Path};

#[derive(Deserialize)]
struct Corpus {
    releases: Vec<Sample>,
    feedback: Vec<Sample>,
}

#[derive(Deserialize)]
struct Sample {
    app: String,
    tag: Option<String>,
    status: Option<String>,
    #[serde(default)]
    assets: Vec<(String, u64)>,
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

fn replay(check_order: bool) -> String {
    let data = fs::read(root().join("tests/fixtures/release-corpus.json")).unwrap();
    let corpus: Corpus = serde_json::from_slice(&data).unwrap();
    assert!(!corpus.releases.is_empty());
    let mut lines = String::new();
    let mut keys = HashSet::new();
    let host = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
    for sample in corpus.releases.into_iter().chain(corpus.feedback) {
        assert!(keys.insert((sample.app.clone(), sample.tag.clone())));
        let (_, repo) = sample.app.split_once('/').unwrap();
        if sample.tag.is_none() {
            assert_eq!(sample.status.as_deref(), Some("no_stable_release"));
            assert!(sample.assets.is_empty());
        }
        let mut raw: Vec<_> = sample
            .assets
            .iter()
            .map(|(name, size)| RawAsset {
                upstream_id: None,
                name,
                size_bytes: *size,
                download_url: "",
            })
            .collect();
        let analyze = |raw: &[RawAsset<'_>]| {
            analyze_release(raw, &HashMap::new(), repo, host, SizeGate::Strict)
        };
        let result = analyze(&raw);
        let fields = |assets: &[yezi_model::models::ReleaseAsset]| {
            assets
                .iter()
                .map(|a| (a.name.clone(), format!("{}/{}/{}", a.os, a.arch, a.kind)))
                .collect::<BTreeMap<_, _>>()
        };
        let classified = fields(&result.assets);
        let mut reverse_order = result.assets.clone();
        let mut cached = Vec::new();
        if check_order {
            raw.reverse();
            let reversed = analyze(&raw);
            assert_eq!(classified, fields(&reversed.assets), "{}", sample.app);
            reverse_order.reverse();
            // Round-trip through the same serde representation as releases_json.
            cached = serde_json::from_slice(&serde_json::to_vec(&reverse_order).unwrap()).unwrap();
            heal_release_assets_with_gate(&mut cached, repo, host, SizeGate::Strict);
            assert_eq!(classified, fields(&cached), "cache {}", sample.app);
            assert_eq!(
                result.platforms,
                platforms_from_assets_with_gate(&cached, SizeGate::Strict),
                "{}",
                sample.app
            );
            assert_eq!(
                result.platforms,
                platforms_from_raw_assets(&raw, SizeGate::Strict),
                "{}",
                sample.app
            );
        }
        let mut picks = BTreeMap::new();
        for os in [DetectedOs::Windows, DetectedOs::MacOS, DetectedOs::Linux] {
            for arch in [DetectedArch::X86_64, DetectedArch::Aarch64] {
                // Do not let the CI machine's libc or emulation support affect this snapshot.
                let pick =
                    rank::select_for_runtime(&result.assets, repo, TargetHost::new(os, arch), None);
                if check_order {
                    for (source, candidates) in [("reverse", &reverse_order), ("cache", &cached)] {
                        let selected = rank::select_for_runtime(
                            candidates,
                            repo,
                            TargetHost::new(os, arch),
                            None,
                        );
                        assert_eq!(
                            pick.map(|a| &a.name),
                            selected.map(|a| &a.name),
                            "{source} {} {os:?}/{arch:?}",
                            sample.app
                        );
                    }
                }
                if let Some(asset) = pick {
                    assert_ne!(asset.kind, "other");
                    picks.insert(format!("{}/{}", os.as_str(), arch.as_str()), &asset.name);
                }
            }
        }
        lines.push_str(
            &serde_json::to_string(&(sample.app, sample.tag, classified, picks)).unwrap(),
        );
        lines.push('\n');
    }
    lines
}

#[test]
fn release_corpus_matches_reviewed_decisions() {
    let expected =
        fs::read_to_string(root().join("tests/fixtures/release-decisions.jsonl")).unwrap();
    let actual = replay(true);
    assert_eq!(actual.lines().count(), expected.lines().count());
    for (got, want) in actual.lines().zip(expected.lines()) {
        assert_eq!(got, want, "Run write_release_decisions and review the diff");
    }
}

#[test]
#[ignore = "writes a candidate snapshot under target/ for review"]
fn write_release_decisions() {
    let dir = root().join("target");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("release-decisions.jsonl"), replay(false)).unwrap();
}
