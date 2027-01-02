//! Android 的完整 Release 同时保留已发布、缺失、冲突和无法读取的依据。
//! 单个清单失败只影响该清单涉及的 APK，不让缺失的证据变成未校验下载。
use super::{
    checksum_download_headers, fetch_single_checksum_manifest, infer_per_asset_checksum_target,
    visit_checksums, TargetHost, CHECKSUM_FETCH_TIMEOUT, MAX_AGGREGATE_CHECKSUM_FETCHES,
    MAX_CHECKSUM_BYTES, MAX_PER_ASSET_CHECKSUM_FETCHES,
};
use crate::{
    github::models::{GitHubAssetResponse, GitHubReleaseResponse},
    models::AssetChecksum,
};
use std::collections::{BTreeMap, HashMap};
use yezi_net::client_registry::{configured, PoolKind};

#[derive(Default)]
struct Evidence {
    digest: Option<String>,
    conflict: bool,
    unavailable: bool,
}

impl Evidence {
    fn observe(&mut self, digest: String) {
        if self.digest.as_ref().is_some_and(|old| old != &digest) {
            self.conflict = true;
        } else {
            self.digest = Some(digest);
        }
    }

    fn verdict(&self) -> AssetChecksum {
        if self.conflict {
            AssetChecksum::Conflict
        } else if self.unavailable {
            AssetChecksum::Unavailable
        } else if self.digest.is_some() {
            AssetChecksum::Available
        } else {
            AssetChecksum::Absent
        }
    }
}

async fn manifest(asset: &GitHubAssetResponse, repo: &str, tag: &str) -> Option<String> {
    let url = &asset.browser_download_url;
    if asset.size == 0 || asset.size > MAX_CHECKSUM_BYTES as u64 {
        return None;
    }
    let kind = if yezi_model::digest::matches_release_url(url, &asset.name, repo, tag) {
        PoolKind::SecureDownload
    } else {
        // 仅隔离测试构建使用本地 HTTP 固定响应。
        #[cfg(feature = "test-isolated-config")]
        if url.starts_with("http://127.0.0.1:")
            && reqwest::Url::parse(url).ok()?.host_str()? == "127.0.0.1"
        {
            PoolKind::Download
        } else {
            return None;
        }
        #[cfg(not(feature = "test-isolated-config"))]
        return None;
    };
    let client = configured(kind, &[]).ok()?;
    let text = fetch_single_checksum_manifest(
        url,
        &client,
        &checksum_download_headers(),
        CHECKSUM_FETCH_TIMEOUT.min(crate::github::http::api_timeout()),
    )
    .await
    .ok()?;
    if text.len() as u64 != asset.size {
        return None;
    }
    if asset.digest.is_some()
        && !yezi_model::verify_sha256_str(
            super::super::published_sha256(asset)?,
            &yezi_model::sha256_digest_hex(text.as_bytes()),
        )
    {
        return None;
    }
    Some(text)
}

pub(in crate::github::detail_fetch) async fn fetch_apk_checksums(
    release: &GitHubReleaseResponse,
    repo: &str,
    host: TargetHost,
) -> (HashMap<String, String>, BTreeMap<String, AssetChecksum>) {
    fetch_checksums(release, repo, host, |name| {
        name.to_ascii_lowercase().ends_with(".apk")
    })
    .await
}

/// 单个构建资产的官方摘要依据，规则与 APK 相同。校验清单按资产自身的系统筛选。
pub async fn file_checksum(
    release: &GitHubReleaseResponse,
    repo: &str,
    name: &str,
) -> (Option<String>, AssetChecksum) {
    let os = yezi_assets::classify_single(name).os;
    let host = TargetHost::new(
        if os == yezi_assets::DetectedOs::NonDesktop {
            yezi_assets::DetectedOs::Unknown
        } else {
            os
        },
        yezi_assets::DetectedArch::Universal,
    );
    let (mut hashes, verdicts) = fetch_checksums(release, repo, host, |file| file == name).await;
    let verdict = verdicts
        .get(name)
        .copied()
        .unwrap_or(AssetChecksum::Unavailable);
    (hashes.remove(name), verdict)
}

async fn fetch_checksums(
    release: &GitHubReleaseResponse,
    repo: &str,
    host: TargetHost,
    wanted: impl Fn(&str) -> bool,
) -> (HashMap<String, String>, BTreeMap<String, AssetChecksum>) {
    let mut evidence = BTreeMap::<&str, Evidence>::new();
    let mut candidates = Vec::new();
    for asset in &release.assets {
        let lower = asset.name.to_ascii_lowercase();
        if wanted(&asset.name) {
            let facts = evidence.entry(&asset.name).or_default();
            if let Some(sha) = super::super::published_sha256(asset) {
                facts.observe(sha.to_ascii_lowercase());
            } else if asset.digest.is_some() {
                facts.unavailable = true;
            }
        } else if yezi_assets::is_checksum_manifest_asset(&lower) {
            candidates.push(asset);
        }
    }

    // 即使 GitHub 调整附件顺序，也按同一顺序分配清单请求预算。
    candidates.sort_unstable_by_key(|a| (&a.name, &a.browser_download_url));
    let mut aggregate = MAX_AGGREGATE_CHECKSUM_FETCHES;
    let mut sidecars = MAX_PER_ASSET_CHECKSUM_FETCHES;
    let mut jobs = Vec::new();
    for asset in candidates {
        // 仅当同版确有同名资产时才是单文件清单。项目名加 .sha256
        // 也可能列出多个文件，此时要检查清单内每条声明。
        let target = infer_per_asset_checksum_target(&asset.name)
            .filter(|name| release.assets.iter().any(|a| &a.name == name));
        let budget = if let Some(name) = &target {
            let Some(facts) = evidence.get_mut(name.as_str()) else {
                continue;
            };
            if sidecars == 0 {
                facts.unavailable = true;
                continue;
            }
            &mut sidecars
        } else {
            if evidence.is_empty()
                || !yezi_assets::checksum_asset_platform_eligible_for_host(
                    &asset.name.to_ascii_lowercase(),
                    host,
                )
                .0
            {
                continue;
            }
            if aggregate == 0 {
                for facts in evidence.values_mut() {
                    facts.unavailable = true;
                }
                continue;
            }
            &mut aggregate
        };
        *budget -= 1;
        let tag = &release.tag_name;
        jobs.push(async move { (target, manifest(asset, repo, tag).await) });
    }
    for (target, body) in futures_util::future::join_all(jobs).await {
        let mut matched = false;
        let valid = body.is_some_and(|text| {
            visit_checksums(&text, target.as_deref(), |name, hash| {
                if let Some(facts) = evidence.get_mut(name.as_str()) {
                    facts.observe(hash);
                    matched |= target.as_ref() == Some(&name);
                }
            })
        });
        if let Some(target) = target {
            if !valid || !matched {
                if let Some(facts) = evidence.get_mut(target.as_str()) {
                    facts.unavailable = true;
                }
            }
        } else if !valid {
            for facts in evidence.values_mut() {
                facts.unavailable = true;
            }
        }
    }
    let mut hashes = HashMap::new();
    let mut verdicts = BTreeMap::new();
    for (name, facts) in evidence {
        let verdict = facts.verdict();
        if let Some(hash) = facts.digest.filter(|_| verdict == AssetChecksum::Available) {
            hashes.insert(name.to_owned(), hash);
        }
        verdicts.insert(name.to_owned(), verdict);
    }
    (hashes, verdicts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AssetChecksum::*;
    use serde_json::json;
    use yezi_assets::{DetectedArch, DetectedOs};
    use yezi_net::test_support::{serve, Reply};

    fn host() -> TargetHost {
        TargetHost::new(DetectedOs::Android, DetectedArch::X86_64)
    }

    #[tokio::test]
    async fn independent_aggregate_sidecar_and_api_evidence_must_agree() {
        let good = "a".repeat(64);
        let other = "b".repeat(64);
        let table = format!(
            "{good}  ok.apk\n{good}  repeated.apk\n{other}  repeated.apk\n{good}  side.apk\n{good}  api.apk\n"
        );
        let size = table.len();
        let project = format!("{other}  project.apk\n");
        let project_size = project.len();
        let server = serve(move |request| {
            if request.starts_with("GET /SHA256SUMS ") {
                Reply::ok(table.clone())
            } else if request.starts_with("GET /v1.sha256 ") {
                Reply::ok(project.clone())
            } else if request.starts_with("GET /side.apk.sha256 ") {
                Reply::ok("b".repeat(64))
            } else if request.starts_with("GET /ok.apk.sha256 ") {
                Reply::ok("A".repeat(64))
            } else {
                Reply::status("404 Not Found")
            }
        })
        .await;
        let published = format!("sha256:{good}");
        let mut assets = Vec::new();
        for (name, digest) in [
            ("ok.apk", Some(published.as_str())),
            ("repeated.apk", None),
            ("side.apk", None),
            ("project.apk", Some(published.as_str())),
            ("api.apk", Some(&format!("sha256:{other}"))),
            ("broken.apk", Some("sha256:invalid")),
            ("missing.apk", None),
            ("unreadable.apk", Some(published.as_str())),
        ] {
            assets.push(json!({"name":name, "size": 5000000, "digest":digest,
                "browser_download_url":format!("https://github.com/o/r/releases/download/v1/{name}")}));
        }
        for (name, size) in [
            ("SHA256SUMS", size),
            ("v1.sha256", project_size),
            ("side.apk.sha256", 64),
            ("ok.apk.sha256", 64),
            ("unreadable.apk.sha256", 64),
        ] {
            assets.push(json!({"name": name, "size": size, "browser_download_url":format!("{}/{name}",server.base)}));
        }
        let release = serde_json::from_value(json!({"tag_name":"v1", "assets":assets})).unwrap();
        let (hashes, evidence) = fetch_apk_checksums(&release, "o/r", host()).await;
        assert_eq!(server.hits(), 5);
        assert!(server
            .requests()
            .iter()
            .all(|r| !r.to_lowercase().contains("authorization:")));
        assert_eq!(hashes, HashMap::from([("ok.apk".to_string(), good)]));
        assert_eq!(evidence["missing.apk"], Absent);
        assert_eq!(evidence["ok.apk"], Available);
        for name in ["side.apk", "api.apk", "repeated.apk", "project.apk"] {
            assert_eq!(evidence[name], Conflict);
        }
        for name in ["unreadable.apk", "broken.apk"] {
            assert_eq!(evidence[name], Unavailable);
        }
    }

    #[tokio::test]
    async fn a_file_reads_only_the_manifests_that_can_describe_it() {
        let good = "a".repeat(64);
        let line = format!("{good}  Tool-Setup.exe\n");
        let size = line.len();
        let server = serve(move |request| {
            if request.starts_with("GET /SHA256SUMS ") {
                Reply::ok(line.clone())
            } else {
                Reply::status("404 Not Found")
            }
        })
        .await;
        let release = serde_json::from_value(json!({"tag_name":"v1", "assets":[
            {"name":"Tool-Setup.exe","size":5000000,
             "browser_download_url":"https://github.com/o/r/releases/download/v1/Tool-Setup.exe"},
            {"name":"Tool.apk","size":5000000,
             "browser_download_url":"https://github.com/o/r/releases/download/v1/Tool.apk"},
            {"name":"Tool.apk.sha256","size":64,
             "browser_download_url":format!("{}/Tool.apk.sha256", server.base)},
            {"name":"SHA256SUMS","size":size,
             "browser_download_url":format!("{}/SHA256SUMS", server.base)},
        ]}))
        .unwrap();
        assert_eq!(
            file_checksum(&release, "o/r", "Tool-Setup.exe").await,
            (Some(good), Available)
        );
        assert_eq!(server.hits(), 1);
        assert_eq!(
            file_checksum(&release, "o/r", "missing.zip").await,
            (None, Unavailable)
        );
    }

    #[tokio::test]
    async fn bad_manifest_or_foreign_repository_never_degrades_to_absent() {
        let server = serve(|_| Reply::ok("broken  app.apk")).await;
        for (url, size, sha) in [
            (server.base.as_str(), 15, None),
            (server.base.as_str(), 64, None),
            (
                server.base.as_str(),
                15,
                Some(format!("sha256:{}", "a".repeat(64))),
            ),
            (
                "https://github.com/other/r/releases/download/v1/checksums.txt",
                64,
                None,
            ),
        ] {
            let release = serde_json::from_value(json!({"tag_name":"v1","assets":[
                {"name":"app.apk","size":5000000,"browser_download_url":"https://github.com/o/r/releases/download/v1/app.apk"},
                {"name":"checksums.txt","size":size,"digest":sha,"browser_download_url":url}
            ]})).unwrap();
            let (hashes, evidence) = fetch_apk_checksums(&release, "o/r", host()).await;
            assert!(hashes.is_empty());
            assert_eq!(evidence["app.apk"], Unavailable);
        }
        assert_eq!(server.hits(), 3);
    }

    #[test]
    fn persisted_release_distinguishes_missing_evidence_from_absent_digest() {
        let raw = json!({"repo":"o/r","id":"7","status":"available"});
        let mut old: crate::models::ReleaseRecord = serde_json::from_value(raw).unwrap();
        assert!(old.apk_checksums.is_none());
        old.apk_checksums = Some(BTreeMap::from([
            ("a.apk".into(), Absent),
            ("b.apk".into(), Conflict),
        ]));
        let wire = serde_json::to_value(&old).unwrap();
        assert_eq!(
            wire["apk_checksums"],
            json!({"a.apk":"absent","b.apk":"conflict"})
        );
        let restored: crate::models::ReleaseRecord = serde_json::from_value(wire).unwrap();
        assert_eq!(old.apk_checksums, restored.apk_checksums);
    }
}
