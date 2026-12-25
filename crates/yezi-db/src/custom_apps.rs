//! 本地自维护草稿与本地收录表（`custom_apps`）的 CRUD、校验与转正归档。

use super::{clean, now_secs, Database};
use rusqlite::{params, Result};
use serde::{Deserialize, Serialize};
use yezi_model::catalog_models::CatalogItem;

pub const CUSTOM_APP_STATUS_DRAFT: &str = "draft";
pub const CUSTOM_APP_STATUS_SUBMITTED: &str = "submitted";
/// 本地收录态：已收录进本地（可搜可装，与远端精选同行为；Issue 提交前置门禁）。
pub const CUSTOM_APP_STATUS_COLLECTED: &str = "collected";

/// 自维护草稿条目：DB 行 + 反序列化后的完整 `CatalogItem`。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomAppEntry {
    pub id: String,
    pub item: CatalogItem,
    pub status: String,
    pub pr_url: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub archived: bool,
    /// 只有官方目录已下架的条目可以由用户手动删除归档。
    #[serde(default, skip_deserializing)]
    pub can_delete_archive: bool,
    /// 编辑与删除绑定的记录版本。缺少版本时禁止改写。
    #[serde(default)]
    pub version_token: String,
}

use yezi_model::{normalize_license_token, LicenseGateConfig};

/// 检查 `license` 是否命中允许名单（大小写与空白归一化后比对）。
pub fn is_allowed_license(license: &str, allowed: &[String]) -> bool {
    let norm = normalize_license_token(license);
    allowed.iter().any(|a| normalize_license_token(a) == norm)
}

/// 读取当前持久层生效的开源协议门禁配置。
pub fn resolve_license_gate() -> LicenseGateConfig {
    yezi_model::runtime_policy::get_db_runtime_policy().license_gate
}

/// 官方支持的 10 个标准应用分类
pub const OFFICIAL_CATEGORIES: &[&str] = &[
    "system", "network", "media", "security", "dev", "graphics", "office", "reading", "ops",
    "games",
];

/// 交互式写入意图；旧接口和备份恢复仍使用完整 payload 的 upsert。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftWrite {
    Create,
    Edit(String),
    /// 内部移入携带目标仓库新生成的扫描元数据，不接受 IPC 传入。
    #[serde(skip)]
    MoveIn,
}

/// 草稿与收录校验档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidateMode {
    /// 暂存档：仅校验 `id` 与 `owner/repo` 规范一致。
    DraftLenient,
    /// 提交档：完整校验必填字段、`http(s)` 主页与许可白名单。
    SubmitStrict,
    /// 收录档：同 `SubmitStrict` 的完整校验。
    CollectStrict,
}

/// 共享校验错误。界面按变体定位输入框；存储层保留原有中文错误说明。
#[derive(Debug, thiserror::Error)]
pub enum DraftFieldError {
    #[error("仅支持 GitHub owner/repo，forge 形态 id 暂不收录：'{0}'")]
    ForgeUnsupported(String),
    #[error("仓库坐标 owner/repo 不可为空")]
    OwnerRequired,
    #[error("仓库坐标 owner/repo 不可为空")]
    RepoRequired,
    #[error("仓库坐标 owner/repo 不可包含 '/'")]
    CoordSlash,
    #[error("仓库坐标 owner/repo 不可包含空白字符")]
    CoordWhitespace,
    #[error("无法识别的应用标识: {0}")]
    InvalidId(String),
    #[error("草稿 id 必须为 canonical 小写形态，应为 '{0}'，当前为 '{1}'")]
    NonCanonical(String, String),
    #[error("草稿 id 必须与仓库坐标一致：id='{0}'，owner/repo='{1}'")]
    IdMismatch(String, String),
    #[error("应用名称 name 不可为空")]
    NameRequired,
    #[error("应用描述 description 不可为空")]
    DescriptionRequired,
    #[error("功能分类 category 不可为空")]
    CategoryRequired,
    #[error("功能分类 category '{0}' 不在官方支持列表中，仅支持: {1}")]
    InvalidCategory(String, String),
    #[error("官方主页 homepage 不可为空")]
    HomepageRequired,
    #[error("官方主页 homepage 必须为 http(s) 链接")]
    HomepageScheme,
    #[error("开源协议 license 不可为空")]
    LicenseRequired,
    #[error("仅收录 OSI 认证开源协议（D1），当前 license='{0}' 不符合")]
    LicenseOsi(String),
}

fn validate_identity(item: &CatalogItem) -> Result<(), DraftFieldError> {
    use DraftFieldError::*;
    if item.id.contains(':')
        || yezi_model::RepositoryUrlParser::parse(&item.id)
            .is_some_and(|coord| coord.forge != yezi_model::ForgeType::GitHub)
    {
        return Err(ForgeUnsupported(item.id.clone()));
    }
    if item.owner.trim().is_empty() {
        return Err(OwnerRequired);
    }
    if item.repo.trim().is_empty() {
        return Err(RepoRequired);
    }
    if item.owner.contains('/') || item.repo.contains('/') {
        return Err(CoordSlash);
    }
    if item.owner.contains(char::is_whitespace) || item.repo.contains(char::is_whitespace) {
        return Err(CoordWhitespace);
    }
    let canonical =
        yezi_model::canonical_app_id(&item.id).ok_or_else(|| InvalidId(item.id.clone()))?;
    if canonical != item.id {
        return Err(NonCanonical(canonical, item.id.clone()));
    }
    let expected = yezi_model::canonical_app_id_from_parts(&item.owner, &item.repo);
    if canonical != expected {
        return Err(IdMismatch(canonical, expected));
    }
    Ok(())
}

/// 按持久层首错顺序返回所有字段的阻断原因，便于表单一次显示多处提示。
pub fn draft_field_errors(
    item: &CatalogItem,
    mode: ValidateMode,
    gate: &LicenseGateConfig,
) -> Vec<DraftFieldError> {
    use DraftFieldError::*;
    let mut errors = Vec::new();
    if let Err(error) = validate_identity(item) {
        errors.push(error);
    }
    if mode == ValidateMode::DraftLenient {
        return errors;
    }
    if item.name.trim().is_empty() {
        errors.push(NameRequired);
    }
    if item.description.trim().is_empty() {
        errors.push(DescriptionRequired);
    }
    let category = item.category.trim();
    if category.is_empty() {
        errors.push(CategoryRequired);
    } else if !OFFICIAL_CATEGORIES.contains(&category) {
        errors.push(InvalidCategory(
            category.to_owned(),
            OFFICIAL_CATEGORIES.join(", "),
        ));
    }
    let homepage = item.homepage.as_deref().unwrap_or("").trim();
    if homepage.is_empty() {
        errors.push(HomepageRequired);
    } else if !(homepage.starts_with("http://") || homepage.starts_with("https://")) {
        errors.push(HomepageScheme);
    }
    if item.license.trim().is_empty() {
        errors.push(LicenseRequired);
    } else if gate.enabled && !is_allowed_license(&item.license, &gate.allowed) {
        errors.push(LicenseOsi(item.license.clone()));
    }
    errors
}

/// 校验草稿/收录条目，通过返回 canonical id，失败返回中文原因。
pub fn validate_custom_item(
    item: &CatalogItem,
    mode: ValidateMode,
    gate: &LicenseGateConfig,
) -> Result<String, String> {
    if let Some(error) = draft_field_errors(item, mode, gate).first() {
        return Err(error.to_string());
    }
    if mode != ValidateMode::DraftLenient && !gate.enabled {
        log::warn!(
            target: "catalog",
            "license gate disabled id={} license={}",
            item.id,
            item.license
        );
    }
    Ok(item.id.clone())
}

/// 提交链接校验（纯函数）：非空且为 https 链接。
pub fn validate_pr_url(pr_url: &str) -> Result<String, String> {
    let clean_url = pr_url.trim().to_string();
    if clean_url.is_empty() {
        return Err("提交链接 pr_url 不可为空".to_string());
    }
    if !clean_url.starts_with("https://") {
        return Err("提交链接 pr_url 必须为 https 链接".to_string());
    }
    Ok(clean_url)
}

// Seed data has no URL. An additional source cannot promote or retain a draft.
const OFFICIAL: &str = "(a.source_url IS NULL OR EXISTS (
    SELECT 1 FROM catalog_source_snapshots s WHERE s.url = a.source_url AND s.trusted = 1
))";
fn delisted() -> String {
    format!("NOT EXISTS (SELECT 1 FROM catalog_apps a WHERE a.id = custom_apps.id AND {OFFICIAL})")
}

fn select_entries(filter: &str) -> String {
    format!(
        "SELECT id, payload_json, status, pr_url, created_at, updated_at, archived, version_token,
        archived <> 0 AND {} FROM custom_apps {filter}",
        delisted()
    )
}

fn row_to_entry(row: &rusqlite::Row<'_>) -> Result<CustomAppEntry> {
    let payload: String = row.get(1)?;
    let mut item: CatalogItem = serde_json::from_str(&payload).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let status: String = row.get(2)?;
    // 草稿与备份不具备发布元数据的写入权。
    item.released_at = None;
    let archived_int: i64 = row.get(6)?;
    let created_at: i64 = row.get(4)?;
    if item.added_at.is_none() {
        item.added_at = Some(yezi_model::date_utils::format_epoch_secs_ymd(created_at));
    }
    Ok(CustomAppEntry {
        id: row.get(0)?,
        item,
        status,
        pr_url: row.get(3)?,
        created_at,
        updated_at: row.get(5)?,
        archived: archived_int != 0,
        can_delete_archive: row.get(8)?,
        version_token: row.get(7)?,
    })
}

/// 库内成员判定（测试专用断言谓词）：`status` 为 collected 系或 `submitted`，且未归档。
pub fn is_local_library_entry(entry: &CustomAppEntry) -> bool {
    is_local_library_status(&entry.status) && !entry.archived
}

/// Collected-state check (pure status, no archived): `status==collected`, on-disk `local_collected` also counts.
/// This is the "can submit an Issue / can revert" gate; `submitted` is excluded here (it has its own gates).
pub fn is_collected_status(status: &str) -> bool {
    status == CUSTOM_APP_STATUS_COLLECTED || status == "local_collected"
}

/// 库内成员判定（纯状态）：collected 系或 `submitted`（已提交 Issue 仍在本地库）。
/// 与 `is_collected_status` 的区别：本函数答「是否在库」，后者答「能否提交 Issue/退回」。
pub fn is_local_library_status(status: &str) -> bool {
    is_collected_status(status) || status == CUSTOM_APP_STATUS_SUBMITTED
}

impl Database {
    /// 草稿列表：默认仅未归档（`include_archived=true` 含转正归档行），按更新时间倒序。
    pub fn list_custom_apps(&self, include_archived: bool) -> Result<Vec<CustomAppEntry>> {
        let sql = select_entries(if include_archived {
            "ORDER BY updated_at DESC"
        } else {
            "WHERE archived = 0 ORDER BY updated_at DESC"
        });
        self.query_vec(&sql, [], row_to_entry)
    }

    /// 按 canonical id 取单条草稿（空 id 直接 None，不触库）。
    pub fn get_custom_app(&self, id: &str) -> Result<Option<CustomAppEntry>> {
        let cleaned = clean(id);
        if cleaned.is_empty() {
            return Ok(None);
        }
        self.query_row_opt_cached(
            &select_entries("WHERE id = ?1 LIMIT 1"),
            params![cleaned],
            row_to_entry,
        )
    }

    /// 在同一个写事务内核对身份并落盘。创建不覆盖任何状态的条目；
    /// 表单编辑保留数据库最新的扫描字段，避免旧快照覆盖。
    pub fn write_editor_payload(
        &self,
        mut item: CatalogItem,
        intent: DraftWrite,
    ) -> crate::AppResult<CustomAppEntry> {
        self.scoped_write_with_error(|| {
            match intent {
                DraftWrite::Edit(version_token) => {
                    let Some(existing) = self.get_custom_app(&item.id)? else {
                        return Err(crate::AppError::invalid_input(format!(
                            "草稿不存在: {}",
                            item.id
                        )));
                    };
                    if existing.archived || existing.status != CUSTOM_APP_STATUS_DRAFT {
                        return Err(crate::AppError::invalid_input(format!(
                            "条目已不在草稿中，无法保存: {}",
                            item.id
                        )));
                    }
                    if version_token.is_empty() || version_token != existing.version_token {
                        return Err(crate::AppError::invalid_input("条目已变更，请刷新后重试"));
                    }
                    item.install_dirs = existing.item.install_dirs;
                    item.search_subdirs = existing.item.search_subdirs;
                    item.publishers = existing.item.publishers;
                    item.stars = existing.item.stars;
                    item.forks = existing.item.forks;
                }
                DraftWrite::Create | DraftWrite::MoveIn => {
                    let exists = self
                        .query_scalar_opt::<i64, _>(
                            "SELECT 1 FROM custom_apps WHERE id = ?1",
                            params![item.id],
                        )?
                        .is_some();
                    if exists {
                        return Err(crate::AppError::DraftIdConflict(item.id));
                    }
                    // 联网补全期间清单可能已同步；检查与创建须共用同一写事务。
                    if self.record_exists(
                        &format!("SELECT 1 FROM catalog_apps a WHERE a.id = ?1 AND {OFFICIAL}"),
                        [&item.id],
                    )? {
                        return Err(crate::AppError::DraftAlreadyCataloged(item.id));
                    }
                    if matches!(intent, DraftWrite::Create) {
                        item.install_dirs.clear();
                        item.search_subdirs.clear();
                        item.publishers.clear();
                        item.stars = 0;
                        item.forks = 0;
                    }
                }
            }
            Ok(self.upsert_custom_app_payload(&item)?)
        })
    }

    /// 草稿暂存（upsert）：新建行 `status=draft`；已存在行仅刷新 payload + updated_at，
    /// `status`/`pr_url`/`created_at`/`archived` 保持不动。
    /// 调用方须先过 `validate_custom_item`（暂存走 `DraftLenient`，提交门禁后移到提交时）。
    pub fn upsert_custom_app_payload(&self, item: &CatalogItem) -> Result<CustomAppEntry> {
        let now = now_secs();
        let mut clean_item = item.clone();
        clean_item.added_at = None;
        clean_item.released_at = None;
        let payload = serde_json::to_string(&clean_item)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        self.exec_write(
            r#"
            INSERT INTO custom_apps (id, payload_json, status, pr_url, created_at, updated_at, archived, version_token)
            VALUES (?1, ?2, 'draft', NULL, ?3, ?3, 0, lower(hex(randomblob(16))))
            ON CONFLICT(id) DO UPDATE SET
                payload_json = excluded.payload_json,
                version_token = excluded.version_token,
                updated_at = excluded.updated_at;
            "#,
            params![item.id, payload, now],
        )?;
        self.get_custom_app(&item.id)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)
    }

    /// 用户确认后，删除时再次核对版本和官方目录，防止下架条目重新上架后误删归档。
    pub fn delete_custom_app(&self, id: &str, version_token: &str) -> Result<bool> {
        let rows = self.exec_write(
            &format!("DELETE FROM custom_apps WHERE id = ?1 AND version_token = ?2 AND version_token <> ''
                AND (archived = 0 OR {})", delisted()),
            params![clean(id), version_token],
        )?;
        Ok(rows > 0)
    }

    /// 标记为已提交并写入 `pr_url`，执行完整提交校验，已归档或已提交行拒绝操作。
    pub fn mark_custom_app_submitted(
        &self,
        id: &str,
        pr_url: &str,
    ) -> Result<CustomAppEntry, MarkSubmittedError> {
        self.scoped_write_with_error(|| {
        let clean_url = validate_pr_url(pr_url).map_err(MarkSubmittedError::Invalid)?;
        let cleaned = clean(id);
        if cleaned.is_empty() {
            return Err(MarkSubmittedError::Invalid("应用标识不可为空".to_string()));
        }
        let existing = self
            .get_custom_app(cleaned)
            .map_err(MarkSubmittedError::Db)?;
        let entry = existing
            .ok_or_else(|| MarkSubmittedError::Invalid(format!("草稿不存在: {}", cleaned)))?;
        if entry.archived {
            return Err(MarkSubmittedError::Invalid(format!(
                "草稿已转正归档，无需重复提交: {}",
                cleaned
            )));
        }
        if entry.status == CUSTOM_APP_STATUS_SUBMITTED {
            return Err(MarkSubmittedError::Invalid(format!(
                "已提交行不可重复提交: {}",
                cleaned
            )));
        }
        // Issue 提交前置门禁（与命令层 `ensure_collected_for_pr` 同口径）：仅收录行放行（with on-disk `local_collected` 字面）。
        if !is_collected_status(&entry.status) {
            return Err(MarkSubmittedError::Invalid(
                "须先收录进本地再提交 Issue".to_string(),
            ));
        }
        if let Err(reason) = validate_custom_item(
            &entry.item,
            ValidateMode::SubmitStrict,
            &resolve_license_gate(),
        ) {
            return Err(MarkSubmittedError::Invalid(format!(
                "草稿提交校验未通过：{}",
                reason
            )));
        }
        let now = now_secs();
        self.exec_write(
            "UPDATE custom_apps SET status = 'submitted', pr_url = ?1, updated_at = ?2 WHERE id = ?3",
            params![clean_url, now, cleaned],
        )
        .map_err(MarkSubmittedError::Db)?;
        self.get_custom_app(cleaned)
            .map_err(MarkSubmittedError::Db)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)
            .map_err(MarkSubmittedError::Db)
        })
    }

    /// 标记为本地收录（`status=collected`），执行严格收录校验并保持 `is_verified=false`。
    pub fn mark_custom_app_collected(
        &self,
        id: &str,
    ) -> Result<CustomAppEntry, MarkCollectedError> {
        self.scoped_write_with_error(|| {
        let cleaned = clean(id);
        if cleaned.is_empty() {
            return Err(MarkCollectedError::Invalid("应用标识不可为空".to_string()));
        }
        let existing = self
            .get_custom_app(cleaned)
            .map_err(MarkCollectedError::Db)?;
        let entry = existing
            .ok_or_else(|| MarkCollectedError::Invalid(format!("草稿不存在: {}", cleaned)))?;
        if entry.archived {
            return Err(MarkCollectedError::Invalid(format!(
                "草稿已转正归档，无需重复收录: {}",
                cleaned
            )));
        }
        if entry.status == CUSTOM_APP_STATUS_SUBMITTED {
            return Err(MarkCollectedError::Invalid(format!(
                "已提交行不可重复收录: {}",
                cleaned
            )));
        }
        if let Err(reason) = validate_custom_item(
            &entry.item,
            ValidateMode::CollectStrict,
            &resolve_license_gate(),
        ) {
            return Err(MarkCollectedError::Invalid(format!(
                "本地收录校验未通过：{}",
                reason
            )));
        }
        let mut item = entry.item.clone();
        item.is_verified = false;
        let payload = serde_json::to_string(&item).map_err(|e| {
            MarkCollectedError::Db(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        let now = now_secs();
        self.exec_write(
            "UPDATE custom_apps SET payload_json = ?1, status = 'collected', updated_at = ?2 WHERE id = ?3",
            params![payload, now, cleaned],
        )
        .map_err(MarkCollectedError::Db)?;
        self.get_custom_app(cleaned)
            .map_err(MarkCollectedError::Db)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)
            .map_err(MarkCollectedError::Db)
        })
    }

    /// 退回草稿：`status=collected` → `draft`（未归档限定；已提交/已归档不退回，只读）。
    /// `pr_url` 清空，`is_verified=false` 落盘保持（草稿永不冒充已验证）。
    pub fn revert_collected_to_draft(
        &self,
        id: &str,
    ) -> Result<CustomAppEntry, RevertCollectedError> {
        self.scoped_write_with_error(|| {
        let cleaned = clean(id);
        if cleaned.is_empty() {
            return Err(RevertCollectedError::Invalid(
                "应用标识不可为空".to_string(),
            ));
        }
        let existing = self
            .get_custom_app(cleaned)
            .map_err(RevertCollectedError::Db)?;
        let entry = existing
            .ok_or_else(|| RevertCollectedError::Invalid(format!("草稿不存在: {}", cleaned)))?;
        if entry.archived {
            return Err(RevertCollectedError::Invalid(format!(
                "草稿已转正归档，不可退回草稿: {}",
                cleaned
            )));
        }
        if entry.status == CUSTOM_APP_STATUS_SUBMITTED {
            return Err(RevertCollectedError::Invalid(format!(
                "已提交行不可退回草稿: {}",
                cleaned
            )));
        }
        if !is_collected_status(&entry.status) {
            return Err(RevertCollectedError::Invalid(format!(
                "仅已收录行可退回草稿: {}",
                cleaned
            )));
        }
        let mut item = entry.item.clone();
        item.is_verified = false;
        let payload = serde_json::to_string(&item).map_err(|e| {
            RevertCollectedError::Db(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        let now = now_secs();
        self.exec_write(
            "UPDATE custom_apps SET payload_json = ?1, status = 'draft', pr_url = NULL, updated_at = ?2 WHERE id = ?3",
            params![payload, now, cleaned],
        )
        .map_err(RevertCollectedError::Db)?;
        self.get_custom_app(cleaned)
            .map_err(RevertCollectedError::Db)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)
            .map_err(RevertCollectedError::Db)
        })
    }

    /// 标记为未提交：`submitted` → `collected`（未归档限定），`pr_url` 清空，payload 原样保留。
    /// Issue 需在 GitHub 侧自行关闭（后端零网络）；撤下后可重新走收录/提交链路。
    pub fn withdraw_submitted(&self, id: &str) -> Result<CustomAppEntry, WithdrawSubmittedError> {
        self.scoped_write_with_error(|| {
        let cleaned = clean(id);
        if cleaned.is_empty() {
            return Err(WithdrawSubmittedError::Invalid(
                "应用标识不可为空".to_string(),
            ));
        }
        let existing = self
            .get_custom_app(cleaned)
            .map_err(WithdrawSubmittedError::Db)?;
        let entry = existing
            .ok_or_else(|| WithdrawSubmittedError::Invalid(format!("草稿不存在: {}", cleaned)))?;
        if entry.archived {
            return Err(WithdrawSubmittedError::Invalid(format!(
                "已转正归档行不可标记为未提交: {}",
                cleaned
            )));
        }
        if entry.status != CUSTOM_APP_STATUS_SUBMITTED {
            return Err(WithdrawSubmittedError::Invalid(format!(
                "仅已提交行可标记为未提交: {}",
                cleaned
            )));
        }
        let now = now_secs();
        self.exec_write(
            "UPDATE custom_apps SET status = 'collected', pr_url = NULL, updated_at = ?1 WHERE id = ?2",
            params![now, cleaned],
        )
        .map_err(WithdrawSubmittedError::Db)?;
        self.get_custom_app(cleaned)
            .map_err(WithdrawSubmittedError::Db)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)
            .map_err(WithdrawSubmittedError::Db)
        })
    }

    /// 本地库列表：未归档的 collected 系 + `submitted`（overlay/发现页/搜索唯一口径，
    /// on-disk residual `local_collected` 字面同匹配；归档行权威交给远端，不参与）。
    pub fn list_local_library_apps(&self) -> Result<Vec<CustomAppEntry>> {
        self.query_vec(
            &select_entries("WHERE status IN ('collected', 'local_collected', 'submitted') AND archived = 0 ORDER BY updated_at DESC"),
            [],
            row_to_entry,
        )
    }

    /// 按 id 取本地库行（测试专用）：仅未归档的 collected 系/`submitted` 命中，
    /// on-disk residual `local_collected` 字面同匹配。
    #[cfg(test)]
    pub fn get_collected_custom_item(&self, id: &str) -> Result<Option<CustomAppEntry>> {
        Ok(self
            .get_custom_app(id)?
            .filter(|e| is_local_library_status(&e.status) && !e.archived))
    }

    /// 在调用方已开启的事务内执行转正归档（供 `CatalogService::apply_remote_manifest` 组合事务复用）。
    pub fn retire_custom_apps_in_tx(&self, remote_ids: &[String]) -> Result<Vec<String>> {
        let mut remote_set = std::collections::HashSet::new();
        for raw in remote_ids {
            if let Some(canon) = yezi_model::canonical_app_id(raw) {
                remote_set.insert(canon);
            } else {
                let lower = raw.trim().to_lowercase();
                if !lower.is_empty() {
                    remote_set.insert(lower);
                }
            }
        }
        if remote_set.is_empty() {
            return Ok(Vec::new());
        }
        let staged_ids: Vec<String> = self
            .query_vec("SELECT id FROM custom_apps WHERE archived = 0", [], |row| {
                row.get(0)
            })?
            .into_iter()
            .filter(|id: &String| remote_set.contains(id))
            .collect();
        if staged_ids.is_empty() {
            return Ok(Vec::new());
        }
        let now = now_secs();
        for chunk in staged_ids.chunks(super::BATCH_CHUNK) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "UPDATE custom_apps SET archived = 1, updated_at = ? WHERE id IN ({placeholders})"
            );
            let mut values: Vec<rusqlite::types::Value> = Vec::with_capacity(chunk.len() + 1);
            values.push(now.into());
            values.extend(chunk.iter().cloned().map(rusqlite::types::Value::from));
            self.exec_write_uncached(&sql, rusqlite::params_from_iter(values))?;
        }
        Ok(staged_ids)
    }

    pub fn retire_custom_apps_on_sync(&self, remote_ids: &[String]) -> Result<Vec<String>> {
        self.with_immediate_transaction(|| self.retire_custom_apps_in_tx(remote_ids))
    }

    fn mutate_active_local_library_item(
        &self,
        id: &str,
        mutate: impl FnOnce(&mut CatalogItem) -> bool,
    ) -> Result<bool> {
        let Some(key) = yezi_model::canonical_app_id(id) else {
            return Ok(false);
        };
        let Some(mut entry) = self.get_custom_app(&key)? else {
            return Ok(false);
        };
        if entry.archived || !is_local_library_status(&entry.status) {
            return Ok(false);
        }
        if !mutate(&mut entry.item) {
            return Ok(false);
        }
        entry.item.added_at = None;
        let payload = serde_json::to_string(&entry.item).map_err(|e| {
            rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                e,
            )))
        })?;
        let rows = self.exec_write(
            "UPDATE custom_apps SET payload_json = ?1 WHERE id = ?2",
            params![payload, key],
        )?;
        Ok(rows > 0)
    }

    /// 从应用详情回写更新本地库 `custom_apps`（与 `catalog_apps` 语义对齐：stale 跳过，
    /// 仅更新未归档的库内成员 `collected`/`local_collected`/`submitted`，不动 `draft`/`archived`；
    /// 保持 `added_at` 磁盘剥离与原 `updated_at` 排序稳定）。
    pub fn update_custom_app_from_detail(
        &self,
        detail: &yezi_model::models::AppDetail,
    ) -> Result<bool> {
        if detail.is_stale == Some(true) {
            return Ok(false);
        }
        self.mutate_active_local_library_item(&detail.core.id, |item| {
            item.merge_from_detail(detail)
        })
    }

    /// 平台懒回填持久化（与 `update_catalog_app_platforms` 对齐）：
    /// 仅当未归档的库内成员原有 `platforms` 为空且推导出非空平台时补写 `payload_json`。
    pub fn update_custom_app_platforms(&self, id: &str, platforms: &[String]) -> Result<bool> {
        if platforms.is_empty() {
            return Ok(false);
        }
        self.mutate_active_local_library_item(id, |item| {
            if !item.platforms.is_empty() {
                return false;
            }
            item.platforms = platforms.to_vec();
            true
        })
    }
}

/// `mark_custom_app_submitted` 错误：校验失败与 DB 失败分层（命令层分别转中文串）。
#[derive(Debug)]
pub enum MarkSubmittedError {
    Invalid(String),
    Db(rusqlite::Error),
}

impl From<rusqlite::Error> for MarkSubmittedError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(e)
    }
}

impl std::fmt::Display for MarkSubmittedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(msg) => write!(f, "{}", msg),
            Self::Db(e) => write!(f, "{}", e),
        }
    }
}

impl From<MarkSubmittedError> for crate::AppError {
    fn from(e: MarkSubmittedError) -> Self {
        match e {
            MarkSubmittedError::Invalid(msg) => Self::Message(msg),
            MarkSubmittedError::Db(err) => Self::from(err),
        }
    }
}

/// `mark_custom_app_collected` 错误：校验失败与 DB 失败分层（命令层分别转中文串）。
#[derive(Debug)]
pub enum MarkCollectedError {
    Invalid(String),
    Db(rusqlite::Error),
}

impl From<rusqlite::Error> for MarkCollectedError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(e)
    }
}

impl std::fmt::Display for MarkCollectedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(msg) => write!(f, "{}", msg),
            Self::Db(e) => write!(f, "{}", e),
        }
    }
}

impl From<MarkCollectedError> for crate::AppError {
    fn from(e: MarkCollectedError) -> Self {
        match e {
            MarkCollectedError::Invalid(msg) => Self::Message(msg),
            MarkCollectedError::Db(err) => Self::from(err),
        }
    }
}

/// `revert_collected_to_draft` 错误：校验失败与 DB 失败分层（命令层分别转中文串）。
#[derive(Debug)]
pub enum RevertCollectedError {
    Invalid(String),
    Db(rusqlite::Error),
}

impl From<rusqlite::Error> for RevertCollectedError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(e)
    }
}

impl std::fmt::Display for RevertCollectedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(msg) => write!(f, "{}", msg),
            Self::Db(e) => write!(f, "{}", e),
        }
    }
}

impl From<RevertCollectedError> for crate::AppError {
    fn from(e: RevertCollectedError) -> Self {
        match e {
            RevertCollectedError::Invalid(msg) => Self::Message(msg),
            RevertCollectedError::Db(err) => Self::from(err),
        }
    }
}

/// `withdraw_submitted` 错误：校验失败与 DB 失败分层（命令层分别转中文串）。
#[derive(Debug)]
pub enum WithdrawSubmittedError {
    Invalid(String),
    Db(rusqlite::Error),
}

impl From<rusqlite::Error> for WithdrawSubmittedError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(e)
    }
}

impl std::fmt::Display for WithdrawSubmittedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(msg) => write!(f, "{}", msg),
            Self::Db(e) => write!(f, "{}", e),
        }
    }
}

impl From<WithdrawSubmittedError> for crate::AppError {
    fn from(e: WithdrawSubmittedError) -> Self {
        match e {
            WithdrawSubmittedError::Invalid(msg) => Self::Message(msg),
            WithdrawSubmittedError::Db(err) => Self::from(err),
        }
    }
}

#[cfg(test)]
#[path = "custom_apps_tests.rs"]
mod tests;
