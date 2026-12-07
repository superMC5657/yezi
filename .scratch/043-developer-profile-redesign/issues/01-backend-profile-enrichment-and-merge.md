# 01: 后端开发者仓库元数据扩充、目录补并与离线降级修复

**What to build:** 扩充 `DeveloperProfile` 与 `DeveloperRepoItem` 数据契约，将 GitHub 单页拉取上限从 `30` 提升至 `100`；从 `CatalogService` 合并目录（含远端精选与本地库 `source=local`）直接投影图标、平台、双语简介、协议与认证标记，并将被分页截断漏掉的本地已收录应用补并进结果；修复离线/限流降级时伪造 `followers: 100` 与固定 `bio` 的问题，并同步 TypeScript 类型定义。

**Status:** resolved

**Blocked by:** 无

## 验收清单

- [x] **GitHub 拉取上限与响应模型（`src-tauri/src/github/mod.rs`、`src-tauri/src/github/models.rs`）**：
  - 将 `DEVELOPER_REPOS_PAGE_SIZE` 从 `30` 调整为 `100`（单次 API 请求即可覆盖绝大多数独立开发者仓库，仍复用既有 ETag 304 缓存）。
  - `GitHubRepoResponse` 补充 `#[serde(default)] pub archived: Option<bool>` 字段。
- [x] **Rust IPC 模型向后兼容扩展（`src-tauri/src/models.rs`）**：
  - `DeveloperProfile` 新增 `#[serde(default)] pub is_offline_fallback: bool`。
  - `DeveloperRepoItem` 新增字段（均带 `#[serde(default)]` 及可选/空容器 `skip_serializing_if`）：
    - `pub is_fork: bool`
    - `pub is_archived: bool`
    - `pub pushed_at: Option<String>`
    - `pub license: Option<String>`
    - `pub icon: Option<String>`
    - `pub icon_bg: Option<String>`
    - `pub description_en: Option<String>`
    - `pub platforms: Vec<String>`
    - `pub is_verified: bool`
    - `pub source: Option<String>`
- [x] **目录投影、补并去重与离线降级修复（`src-tauri/src/github/developer_profile.rs`）**：
  - `collect_by_owner(dev)` 投影完整目录元数据：`icon`、`icon_bg`、`description`、`description_en`、`platforms`、`license`（非空时）、`is_verified`（区分 `MergedOrigin::Remote { verified, .. }` 与 `MergedOrigin::Local`）、`source`（`MergedOrigin::Local` 为 `Some("local")`）。
  - 远端 `repo_items` 映射时，若命中合并目录（`MergedOrigin`），优先/回填上述商店元数据，并同步写入 `is_fork`（`r.fork.unwrap_or(false)`）、`is_archived`（`r.archived.unwrap_or(false)`）、`pushed_at`（`r.pushed_at.or(r.updated_at)`）、`license`（目录协议或 `r.license` 精简标识）。
  - 远端映射完成后，将 `collect_by_owner(dev)` 中未出现在远端结果里的已收录仓库补并进 `repos`（按 `canonical_app_id` 去重）。
  - `repos_truncated` 在线态按 `effective_public_repos > remote_fetched_count` 判定（避免补并本地条目干扰远端截断提示），离线降级时置为 `false`。
  - 当 `parsed_user` 为 `None`（离线或限流降级）时，设 `is_offline_fallback = true`、`followers = 0`、`bio = None`，移除硬编码的 `followers = 100` 与虚构简介。
- [x] **TypeScript 类型同步（`src/types/index.ts`）**：
  - 导出 `DeveloperRepoItem` 接口，并与后端 `DeveloperProfile` / `DeveloperRepoItem` 新增字段保持 1:1 类型对齐。
- [x] **单元测试**：
  - 更新 `src-tauri/src/github/developer_profile.rs` 内既有单测中的 `/repos?sort=updated&per_page=100` 路径断言。
  - 新增单测覆盖：(a) 远端仓命中目录时投影图标/平台/认证与 `source="local"`；(b) 被远端列表遗漏的已收录仓可自动补并且不重复；(c) `is_fork` / `is_archived` / `pushed_at` / `license` 正确透传；(d) 离线降级不伪造 `followers=100` 或 `bio` 且 `is_offline_fallback=true`。
  - 运行 `cargo test --manifest-path src-tauri/Cargo.toml developer_profile` 与 `pnpm exec tsc --noEmit` 全部通过。

## Comments
- 2026-12-04：由 `developer-profile-redesign` Spec 拆出，为新版开发者主页提供免额外请求的高密度商店元数据和准确状态语义。
- 2026-12-04：已实施后端模型扩展、`per_page=100`、目录投影与补并去重、离线降级修复及 TS 类型同步；`cargo test --manifest-path src-tauri/Cargo.toml developer_profile` 7/7 通过。
