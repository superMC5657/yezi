//! 无校验资产确认只对本实例、本次选包生效；确认不是对文件内容的认证。
use super::{download, InstallMode, InstallRequest};
use crate::{AppError, AppResult};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use yezi_model::models::ReleaseAsset;

#[derive(Debug, thiserror::Error)]
#[error("{error}")]
pub struct InstallFailure {
    pub error: AppError,
    /// 仅缺少清单的首次拒绝携带；不得显示、记录或作为显式选包参数。
    pub approval: Option<String>,
}

impl From<AppError> for InstallFailure {
    fn from(error: AppError) -> Self {
        Self {
            error,
            approval: None,
        }
    }
}

pub(super) fn stale_approval() -> AppError {
    AppError::invalid_input("安装请求或资产已变化，或确认已失效，请重新发起安装")
}

struct Pending {
    issued_at: Instant,
    token: String,
    request: InstallRequest,
    identity: [u8; 32],
    destination: [u8; 32],
}

#[derive(Default)]
pub(super) struct Approvals(Mutex<HashMap<String, Pending>>);

pub(super) struct Attempt {
    expected: Option<Pending>,
    pub offered: Option<String>,
}

impl Approvals {
    pub fn invalidate(&self, app_id: &str) {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&yezi_model::canonical_lookup_id(app_id));
    }

    /// 持有应用操作锁时调用。发起新操作也使同一应用之前的确认失效。
    pub fn begin(&self, req: &InstallRequest, token: Option<&str>) -> AppResult<Attempt> {
        let mut pending = self.0.lock().unwrap_or_else(|p| p.into_inner());
        pending.retain(|_, item| item.issued_at.elapsed() < Duration::from_secs(600));
        let previous = pending.remove(&yezi_model::canonical_lookup_id(&req.app_id));
        let expected = match (req.allow_unverified, token, previous) {
            (false, None, _) => None,
            (true, Some(token), Some(item))
                if token == item.token
                    && req.mode == item.request.mode
                    && req.release_target == item.request.release_target
                    && req.quick_install == item.request.quick_install
                    && req.expected_version == item.request.expected_version
                    && req.expected_install_dir == item.request.expected_install_dir
                    && req.asset_name == item.request.asset_name
                    && req.placement == item.request.placement
                    && req.custom_install_dir == item.request.custom_install_dir =>
            {
                Some(item)
            }
            _ => return Err(stale_approval()),
        };
        Ok(Attempt {
            expected,
            offered: None,
        })
    }
}

/// 元数据指纹不跨 IPC。只绑定用户确认的内容：条目、版本、资产（名称、地址、
/// 大小、校验值与格式）、操作与目标目录。安装记录的修订号、预览纪元或文件
/// 凭据会被后台盘点改写，与这次确认无关，不纳入。
pub(super) struct Selection<'a> {
    pub detail_id: &'a str,
    pub version: &'a str,
    pub release: Option<&'a yezi_model::models::ReleaseRecord>,
    pub asset: &'a ReleaseAsset,
    pub mode: InstallMode,
    /// 便携版根目录或共享目录
    pub install_base: Option<&'a str>,
    pub download_dir: Option<&'a Path>,
}

impl Attempt {
    pub fn check(
        &mut self,
        approvals: &Approvals,
        req: &InstallRequest,
        selection: Selection<'_>,
    ) -> AppResult<()> {
        let asset = selection.asset;
        let gate = download::check_unverified_asset_gate(&req.app_id, asset, false);
        if self.expected.is_none() && !matches!(gate, Err(AppError::UnverifiedChecksum { .. })) {
            return gate;
        }
        let identity: [u8; 32] = Sha256::digest(serde_json::to_vec(&(
            selection.version,
            selection.release.map(|r| (&r.repo, &r.id)),
            &asset.upstream_id,
            &asset.name,
            &asset.download_url,
            asset.size_bytes,
            &asset.sha256,
            &asset.kind,
            &asset.arch,
            &asset.os,
        ))?)
        .into();
        let destination: [u8; 32] = Sha256::digest(serde_json::to_vec(&(
            yezi_model::canonical_lookup_id(selection.detail_id),
            selection.mode,
            selection.install_base,
            selection.download_dir,
        ))?)
        .into();
        if let Some(item) = &self.expected {
            if item.identity != identity {
                return Err(AppError::ReleaseChanged);
            }
            if item.destination != destination {
                return Err(stale_approval());
            }
            return download::check_unverified_asset_gate(&req.app_id, asset, true);
        }
        // 即便再次选择完全相同的资产，旧弹窗也不能确认新的尝试。
        let mut bytes = [0_u8; 32];
        getrandom::fill(&mut bytes).map_err(|_| AppError::new("无法生成安装确认标识"))?;
        let token = hex::encode(bytes);
        approvals
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(
                yezi_model::canonical_lookup_id(&req.app_id),
                Pending {
                    issued_at: Instant::now(),
                    token: token.clone(),
                    request: req.clone(),
                    identity,
                    destination,
                },
            );
        self.offered = Some(token);
        gate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset() -> ReleaseAsset {
        ReleaseAsset {
            upstream_id: None,
            name: "a.zip".into(),
            download_url: "https://fixture.invalid/a.zip".into(),
            size_bytes: 42,
            sha256: None,
            os: "windows".into(),
            arch: "x86_64".into(),
            kind: "zip".into(),
            recommended: true,
            actions: None,
        }
    }

    fn selected(asset: &ReleaseAsset) -> Selection<'_> {
        Selection {
            detail_id: "owner/a",
            version: "1.0",
            release: None,
            asset,
            mode: InstallMode::Update,
            install_base: Some("/portable"),
            download_dir: None,
        }
    }

    fn request() -> InstallRequest {
        InstallRequest {
            app_id: "Owner/A".into(),
            mode: InstallMode::Update,
            custom_install_dir: Some("/target".into()),
            ..Default::default()
        }
    }

    fn offer(registry: &Approvals, req: &InstallRequest) -> String {
        let mut first = registry.begin(req, None).unwrap();
        let err = first.check(registry, req, selected(&asset())).unwrap_err();
        assert!(
            matches!(err, AppError::UnverifiedChecksum { asset_name, .. } if asset_name == "a.zip")
        );
        first.offered.unwrap()
    }

    #[test]
    fn exact_approval_preserves_auto_and_explicit_selectors_and_is_single_use() {
        let registry = Approvals::default();
        for selector in [None, Some("a.zip".to_owned())] {
            let mut req = request();
            req.asset_name = selector.clone();
            let token = offer(&registry, &req);
            req.allow_unverified = true;
            let mut confirmed = registry.begin(&req, Some(&token)).unwrap();
            confirmed
                .check(&registry, &req, selected(&asset()))
                .unwrap();
            assert_eq!(req.asset_name, selector);
            assert!(confirmed.offered.is_none());
            assert!(registry.begin(&req, Some(&token)).is_err());
        }
        let verified = ReleaseAsset {
            sha256: Some("a".repeat(64)),
            ..asset()
        };
        let req = request();
        let mut first = registry.begin(&req, None).unwrap();
        first.check(&registry, &req, selected(&verified)).unwrap();
        assert!(first.offered.is_none());
    }

    #[test]
    fn changed_asset_or_config_stops_before_download_even_if_new_asset_has_checksum() {
        let registry = Approvals::default();
        let mut downloads = 0;
        let original = asset();
        let replacements = [
            ReleaseAsset {
                upstream_id: Some("234".into()),
                ..asset()
            },
            ReleaseAsset {
                name: "b.zip".into(),
                ..asset()
            },
            ReleaseAsset {
                download_url: "https://fixture.invalid/replaced".into(),
                ..asset()
            },
            ReleaseAsset {
                size_bytes: 43,
                ..asset()
            },
            ReleaseAsset {
                sha256: Some("b".repeat(64)),
                ..asset()
            },
        ];
        let changed = [
            Selection {
                detail_id: "owner/b",
                ..selected(&original)
            },
            Selection {
                version: "2.0",
                ..selected(&original)
            },
            Selection {
                install_base: Some("/other"),
                ..selected(&original)
            },
            Selection {
                mode: InstallMode::Install,
                ..selected(&original)
            },
        ];
        for selection in replacements.iter().map(selected).chain(changed) {
            let mut req = request();
            let token = offer(&registry, &req);
            req.allow_unverified = true;
            let asset_changed = selection.asset != &original || selection.version != "1.0";
            let mut attempt = registry.begin(&req, Some(&token)).unwrap();
            let err = attempt
                .check(&registry, &req, selection)
                .map(|_| downloads += 1)
                .unwrap_err();
            if asset_changed {
                assert!(matches!(err, AppError::ReleaseChanged));
            } else {
                assert!(matches!(err, AppError::InvalidInput(_)));
            }
            assert!(attempt.offered.is_none());
        }
        assert_eq!(downloads, 0);
    }

    #[test]
    fn stale_cross_item_or_unbound_approval_never_reaches_selection() {
        let registry = Approvals::default();
        let mut retry = request();
        retry.allow_unverified = true;
        for changed in [
            InstallRequest {
                app_id: "owner/b".into(),
                ..retry.clone()
            },
            InstallRequest {
                expected_version: Some("another-release".into()),
                ..retry.clone()
            },
            InstallRequest {
                expected_install_dir: Some("/other".into()),
                ..retry.clone()
            },
            InstallRequest {
                asset_name: Some("a.zip".into()),
                ..retry.clone()
            },
            InstallRequest {
                custom_install_dir: None,
                ..retry.clone()
            },
            InstallRequest {
                placement: yezi_model::models::InstallPlacement::Shared,
                ..retry.clone()
            },
            InstallRequest {
                mode: InstallMode::Install,
                ..retry.clone()
            },
            request(),
        ] {
            let token = offer(&registry, &request());
            assert!(registry.begin(&changed, Some(&token)).is_err());
        }
        let stale = offer(&registry, &request());
        let current = offer(&registry, &request());
        assert_ne!(stale, current);
        assert!(registry.begin(&retry, Some(&stale)).is_err());
        assert!(registry.begin(&retry, None).is_err());
        let expired = offer(&registry, &request());
        registry
            .0
            .lock()
            .unwrap()
            .get_mut("owner/a")
            .unwrap()
            .issued_at -= Duration::from_secs(601);
        assert!(registry.begin(&retry, Some(&expired)).is_err());
    }
}
