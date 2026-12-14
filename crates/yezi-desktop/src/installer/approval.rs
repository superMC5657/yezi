//! 无校验资产确认只对本实例、本次选包生效；确认不是对文件内容的认证。
use super::{download, plan::InstalledLayout, InstallMode, InstallRequest};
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
    layout: InstalledLayout,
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
                    && req.asset_name == item.request.asset_name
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

/// 元数据指纹不跨 IPC；同名替换、版本、目标目录或原布局变化均需重新确认。
pub(super) struct Selection<'a> {
    pub detail_id: &'a str,
    pub version: &'a str,
    pub asset: &'a ReleaseAsset,
    pub mode: InstallMode,
    pub layout: &'a InstalledLayout,
    pub portable_dir: Option<&'a str>,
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
            yezi_model::canonical_lookup_id(selection.detail_id),
            selection.version,
            &asset.name,
            &asset.download_url,
            asset.size_bytes,
            &asset.sha256,
            &asset.kind,
            &asset.arch,
            &asset.os,
            selection.mode,
            selection.portable_dir,
            selection.download_dir,
        ))?)
        .into();
        if let Some(item) = &self.expected {
            if item.identity != identity || item.layout != *selection.layout {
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
                    layout: selection.layout.clone(),
                },
            );
        self.offered = Some(token);
        gate
    }
}
