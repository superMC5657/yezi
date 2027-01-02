//! 当前发布的文件清单。包含平台安装包之外的分包和其他系统文件，不判断能否安装。
use super::AppState;
use crate::github::{detail_fetch::file_checksum, models::GitHubReleaseResponse};
use crate::models::{AppDetail, AssetChecksum, ReleaseAsset};
use crate::repositories::detail_service;
use crate::AppResult;
use serde::Serialize;
use std::collections::HashMap;
use yezi_assets::{vocab::OsConfidence, DetectedOs};

/// 下载前已知的摘要来源。`Manifest` 表示同版附有校验清单，下载时再核对。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DigestBasis {
    Published,
    Manifest,
    Absent,
    Conflict,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReleaseFile {
    /// 应用、发布、构建资产身份和摘要的指纹。只用于查找，不含地址，也不能当作 APK 选择使用。
    pub key: Option<String>,
    pub name: String,
    /// 发布方没有给出大小时为 `None`。
    pub size: Option<u64>,
    /// `None` 表示文件名没有标明系统。
    pub platform: Option<&'static str>,
    pub arch: Option<String>,
    pub digest: DigestBasis,
}

#[derive(Debug, Default, Serialize)]
pub struct ReleaseFiles {
    pub page: Option<String>,
    pub files: Vec<ReleaseFile>,
    /// 缓存缺少部分文件的信息，刷新后才能导出。
    pub incomplete: bool,
    /// 托管源已把发布仓转到这个坐标，全部文件都属于它。收录坐标更新前不能在应用内取得，刷新也不会改变。
    pub moved_to: Option<String>,
    /// 已确认发布仓私有。它的文件需要凭据才能取得，而公共下载不带凭据，只能在发布页下载。
    pub private: bool,
}

/// 构建资产的下载来源，仅核心持有。
#[derive(Debug, Clone)]
pub(in crate::services) struct Source {
    pub asset: ReleaseAsset,
    pub repo: String,
    pub version: String,
    /// 登录时读取的独立发布仓，不能证明它是公开的。
    pub unproven: bool,
}

pub(in crate::services) struct Inventory {
    pub view: ReleaseFiles,
    sources: HashMap<String, Source>,
    raw: Option<GitHubReleaseResponse>,
}

impl Inventory {
    pub fn source(&self, key: &str) -> Option<&Source> {
        self.sources.get(key)
    }

    /// 读取同版清单，得到所选构建资产的最终依据。没有原始响应的托管源只有已入库的摘要。
    pub async fn checksum(&self, source: &Source) -> (Option<String>, AssetChecksum) {
        match &self.raw {
            Some(raw) => file_checksum(raw, &source.repo, &source.asset.name).await,
            None => match &source.asset.sha256 {
                Some(sha) => (Some(sha.clone()), AssetChecksum::Available),
                None => (None, AssetChecksum::Absent),
            },
        }
    }
}

fn extension_platform(lower: &str) -> Option<&'static str> {
    let ends = |list: &[&str]| list.iter().any(|ext| lower.ends_with(ext));
    if ends(&[".apk", ".aab", ".apks", ".apkm", ".xapk"]) {
        Some("android")
    } else if ends(&[".ipa"]) {
        Some("ios")
    } else {
        None
    }
}

fn describe(asset: &ReleaseAsset, listed: bool, digest: DigestBasis) -> ReleaseFile {
    let class = yezi_assets::classify_single(&asset.name);
    let os = if listed {
        DetectedOs::parse_exact(&asset.os).unwrap_or(class.os)
    } else if class.os_confidence == OsConfidence::WeakDefault {
        DetectedOs::Unknown
    } else {
        class.os
    };
    let platform = extension_platform(&asset.name.to_ascii_lowercase()).or(match os {
        DetectedOs::Unknown | DetectedOs::NonDesktop => None,
        os => Some(os.as_str()),
    });
    ReleaseFile {
        key: None,
        name: asset.name.clone(),
        size: (asset.size_bytes > 0).then_some(asset.size_bytes),
        platform,
        arch: class.arch_explicit.then(|| class.arch.as_str().to_owned()),
        digest,
    }
}

fn manifest_covers(manifests: &[String], name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    manifests.iter().any(|manifest| {
        // 单文件清单只说明同名构建资产，其余按聚合清单处理。
        match manifest.strip_prefix(name.as_str()) {
            Some(rest) => rest.starts_with(".sha256"),
            None => {
                manifest.contains("checksum")
                    || manifest.contains("sha256sums")
                    || manifest.starts_with("sha256")
            }
        }
    })
}

fn platform_order(platform: Option<&str>) -> usize {
    const ORDER: &[&str] = &["android", "ios", "windows", "macos", "linux"];
    platform
        .and_then(|name| ORDER.iter().position(|item| *item == name))
        .unwrap_or(ORDER.len())
}

/// `is_private` 也标记「登录时读取、不能证明公开」的独立发布仓，供退出时清理。
/// 只有源码仓自己发布时，它才说明发布文件是私有的。
pub(super) fn release_repo_private(detail: &AppDetail) -> bool {
    detail.is_private
        && detail
            .release
            .as_ref()
            .is_none_or(|row| row.repo.eq_ignore_ascii_case(&detail.core.id))
}

pub(in crate::services) fn inventory(
    state: &AppState,
    app_id: &str,
    repo: &str,
    detail: &AppDetail,
) -> AppResult<Option<Inventory>> {
    let record = detail.release.as_ref();
    let version = detail.core.latest_version.trim();
    if detail.core.id != app_id
        || version.is_empty()
        || record.is_some_and(|row| !row.repo.eq_ignore_ascii_case(repo))
    {
        return Ok(None);
    }
    let raw = detail_service::release_inventory(state, detail)?;
    let listed: HashMap<_, _> = detail
        .releases
        .iter()
        .map(|asset| (asset.name.as_str(), asset))
        .collect();
    let mut assets: Vec<(ReleaseAsset, bool, DigestBasis)> = Vec::new();
    let mut incomplete = record.is_some() && raw.is_none();
    if let Some(raw) = &raw {
        let manifests: Vec<_> = raw
            .assets
            .iter()
            .map(|asset| asset.name.to_ascii_lowercase())
            .filter(|name| yezi_assets::is_checksum_manifest_asset(name))
            .collect();
        let conflicts = record.and_then(|row| row.apk_checksums.as_ref());
        for item in &raw.assets {
            if !yezi_assets::is_product_display_asset(&item.name) {
                continue;
            }
            let sha256 = item
                .digest
                .as_deref()
                .and_then(|value| value.strip_prefix("sha256:"))
                .filter(|value| yezi_model::digest::is_sha256_hex(value))
                .map(str::to_ascii_lowercase);
            let shown = listed.get(item.name.as_str());
            let basis = if conflicts.and_then(|map| map.get(&item.name))
                == Some(&AssetChecksum::Conflict)
            {
                DigestBasis::Conflict
            } else if sha256.is_some() || shown.is_some_and(|asset| asset.sha256.is_some()) {
                DigestBasis::Published
            } else if manifest_covers(&manifests, &item.name) {
                DigestBasis::Manifest
            } else {
                DigestBasis::Absent
            };
            assets.push((
                ReleaseAsset {
                    upstream_id: item.id.map(|id| id.to_string()),
                    name: item.name.clone(),
                    download_url: item.browser_download_url.clone(),
                    size_bytes: item.size,
                    sha256,
                    os: shown.map(|asset| asset.os.clone()).unwrap_or_default(),
                    arch: String::new(),
                    kind: String::new(),
                    recommended: false,
                    actions: None,
                },
                shown.is_some(),
                basis,
            ));
        }
    } else {
        for asset in &detail.releases {
            let basis = if asset.sha256.is_some() {
                DigestBasis::Published
            } else {
                DigestBasis::Absent
            };
            assets.push((asset.clone(), true, basis));
        }
        // 只有名字的构建资产也列出，用户能看到缓存缺了哪些文件。
        for name in record.into_iter().flat_map(|row| row.asset_ids.keys()) {
            if !listed.contains_key(name.as_str()) && yezi_assets::is_product_display_asset(name) {
                let asset = ReleaseAsset {
                    upstream_id: None,
                    name: name.clone(),
                    download_url: String::new(),
                    size_bytes: 0,
                    sha256: None,
                    os: String::new(),
                    arch: String::new(),
                    kind: String::new(),
                    recommended: false,
                    actions: None,
                };
                assets.push((asset, false, DigestBasis::Absent));
            }
        }
    }

    let moved_to = record
        .filter(|_| raw.is_some() && !assets.is_empty())
        .and_then(|row| row.page.as_deref()?.strip_prefix("https://github.com/"))
        .and_then(|path| path.split_once("/releases/"))
        .map(|(target, _)| target)
        .filter(|target| {
            !target.eq_ignore_ascii_case(repo)
                && assets.iter().all(|(asset, ..)| {
                    yezi_model::digest::matches_release_url(
                        &asset.download_url,
                        &asset.name,
                        target,
                        version,
                    )
                })
        })
        .map(str::to_owned);
    let private = release_repo_private(detail);
    let mut sources = HashMap::new();
    let mut files = Vec::with_capacity(assets.len());
    for (asset, shown, basis) in assets {
        let mut file = describe(&asset, shown, basis);
        // 私有仓库的文件没有键，因此也不能成为导出请求。
        if private {
            files.push(file);
            continue;
        }
        let trusted = match record {
            Some(_) => {
                raw.is_some()
                    && yezi_model::digest::matches_release_url(
                        &asset.download_url,
                        &asset.name,
                        repo,
                        version,
                    )
            }
            None => {
                asset.download_url.starts_with("https://")
                    && yezi_model::homepage::validate_external_http_url(&asset.download_url).is_ok()
                    && !asset.name.contains(['/', '\\'])
            }
        };
        if trusted {
            let release_id = record.and_then(|row| row.id.clone());
            let identity = serde_json::to_vec(&(
                "release-file",
                app_id,
                repo.to_ascii_lowercase(),
                &release_id,
                version,
                &asset.upstream_id,
                &asset.name,
                &asset.download_url,
                asset.size_bytes,
                &asset.sha256,
            ))
            .expect("serializable file identity");
            let key = yezi_model::sha256_digest_hex(&identity);
            sources.insert(
                key.clone(),
                Source {
                    asset,
                    repo: repo.to_owned(),
                    version: version.to_owned(),
                    unproven: detail.is_private,
                },
            );
            file.key = Some(key);
        } else {
            incomplete = true;
        }
        files.push(file);
    }
    files.sort_by(|a, b| {
        (platform_order(a.platform), &a.name).cmp(&(platform_order(b.platform), &b.name))
    });
    Ok(Some(Inventory {
        view: ReleaseFiles {
            page: record.and_then(|row| row.page.clone()),
            files,
            incomplete,
            moved_to,
            private,
        },
        sources,
        raw,
    }))
}
