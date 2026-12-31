use super::{mapping, AppState};
use crate::models::{AppDetail, ReleaseAsset, SharedReleaseTarget};
use crate::AppResult;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use yezi_assets::android::{apk_abi, ApkExclusion, ApkInventory};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct AndroidDevice {
    pub system_version: String,
    pub abis: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ApkFile {
    pub key: String,
    pub name: String,
    pub abi: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ExcludedFile {
    pub name: String,
    pub abi: Option<&'static str>,
    pub reason: &'static str,
}

impl ExcludedFile {
    fn new(name: &str, reason: ApkExclusion) -> Self {
        Self {
            name: name.to_owned(),
            abi: apk_abi(name).ok().flatten(),
            reason: reason.code(),
        }
    }
}

#[derive(Debug, Default, Serialize)]
pub struct ApkChoices {
    /// 同一份发布、设备和包名依据的标识，完整空清单也有标识。
    pub revision: Option<String>,
    pub system_version: Option<String>,
    pub abis: Vec<String>,
    pub candidates: Vec<ApkFile>,
    pub excluded: Vec<ExcludedFile>,
    pub recommended: Option<String>,
    pub package_name: Option<String>,
    pub package_source: Option<mapping::PackageSource>,
    pub incomplete: bool,
    /// 仅核心持有凭据，WebView 只保留本次选择的内容指纹。
    #[serde(skip)]
    target: Option<SharedReleaseTarget>,
}

impl ApkChoices {
    /// 仅在重新读取的当前候选中解析。指纹本身不授予下载或安装权限。
    pub fn selection(&self, key: &str) -> Option<(&str, &SharedReleaseTarget)> {
        let file = self.candidates.iter().find(|file| file.key == key)?;
        Some((&file.name, self.target.as_ref()?))
    }
}

// 同一发布仓可能重复使用文件名。核对原始地址中的发布仓、tag 和文件名，
// 不从 URL 猜测缺失的发布信息，也不从文件名拼下载地址。
fn matches_source(asset: &ReleaseAsset, repo: &str, tag: &str) -> bool {
    let Some(path) = asset.download_url.strip_prefix("https://github.com/") else {
        return false;
    };
    let Some((owner_repo, rest)) = path.split_once("/releases/download/") else {
        return false;
    };
    let Some((raw_tag, file)) = rest.rsplit_once('/') else {
        return false;
    };
    owner_repo.eq_ignore_ascii_case(repo)
        && !rest.contains(['?', '#'])
        && urlencoding::decode(raw_tag).is_ok_and(|value| value == tag)
        && urlencoding::decode(file).is_ok_and(|value| value == asset.name)
}

pub(super) fn project(
    state: &AppState,
    app_id: &str,
    repo: &str,
    detail: &AppDetail,
    device: AndroidDevice,
) -> AppResult<ApkChoices> {
    let mut result = ApkChoices {
        incomplete: true,
        system_version: (!device.system_version.is_empty()).then_some(device.system_version),
        abis: device.abis,
        ..Default::default()
    };
    if detail.core.id != app_id || detail.is_stale == Some(true) || !detail.has_confirmed_release()
    {
        return Ok(result);
    }
    let record = detail.release.as_ref().expect("confirmed release");
    let assets = &detail.releases;
    let tag = &detail.core.latest_version;
    let ids = &record.asset_ids;
    let mut upstream = HashSet::new();
    if record.asset_count.is_some_and(|count| count != ids.len())
        || (ids.is_empty() && record.asset_count.is_none())
        || !record.repo.eq_ignore_ascii_case(repo)
        || ids
            .values()
            .any(|id| id.trim().is_empty() || !upstream.insert(id))
    {
        return Ok(result);
    }

    // 桌面展示层会过滤校验清单、分包等。原始索引可解释排除项，
    // 但不能凭一个名字重建缺失或摘要有冲突的 APK。
    let names: HashSet<_> = assets.iter().map(|asset| &asset.name).collect();
    if names.len() != assets.len() || names.iter().any(|name| !ids.contains_key(*name)) {
        return Ok(result);
    }
    let inventory = ApkInventory::new(ids.keys().map(String::as_str));
    for name in ids.keys().filter(|name| !names.contains(name)) {
        let Some(reason) = inventory.filename_exclusion(name, app_id) else {
            return Ok(result);
        };
        result.excluded.push(ExcludedFile::new(name, reason));
    }
    let ranking = inventory.rank_apks(assets, app_id, &result.abis);
    for (index, reason) in ranking.excluded {
        result
            .excluded
            .push(ExcludedFile::new(&assets[index].name, reason));
    }
    result.excluded.sort_by(|a, b| a.name.cmp(&b.name));

    let Some(mut target) = super::super::release_target(app_id, record, tag, assets) else {
        return Ok(result);
    };
    target.default_asset = None;
    let mut numeric_ids = HashSet::new();
    for candidate in &ranking.candidates {
        let asset = &assets[candidate.index];
        let Some(id) = asset.upstream_id.as_deref() else {
            return Ok(result);
        };
        // REST 的 node_id 与数字 id 可以不同；只有同为数字时才能直接比较。
        let indexed = &ids[&asset.name];
        if !numeric_ids.insert(id)
            || (indexed.bytes().all(|b| b.is_ascii_digit()) && indexed != id)
            || !matches_source(asset, repo, tag)
            || !target
                .assets
                .as_ref()
                .is_some_and(|tokens| tokens.contains_key(&asset.name))
        {
            return Ok(result);
        }
        if let Some(sha) = &asset.sha256 {
            if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Ok(result);
            }
            target
                .digests
                .insert(asset.name.clone(), sha.to_ascii_lowercase());
        }
    }
    let mapping = mapping::resolve(state, app_id, repo)?;
    target.candidates = Some(ids.clone());
    let context = yezi_model::sha256_digest_hex(
        &serde_json::to_vec(&(&target, &result.system_version, &result.abis, &mapping))
            .expect("serializable release evidence"),
    );
    for candidate in ranking.candidates {
        let name = assets[candidate.index].name.clone();
        let key = yezi_model::sha256_digest_hex(format!("{context}:{name}").as_bytes());
        if ranking.recommended == Some(candidate.index) {
            result.recommended = Some(key.clone());
        }
        result.candidates.push(ApkFile {
            key,
            name,
            abi: candidate.abi,
        });
    }
    if let Some(package) = mapping {
        result.package_name = Some(package.name);
        result.package_source = Some(package.source);
    }
    result.revision = Some(context);
    if !result.candidates.is_empty() {
        result.target = Some(target.into());
    }
    result.incomplete = false;
    Ok(result)
}
