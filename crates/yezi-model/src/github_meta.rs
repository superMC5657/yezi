//! GitHub 端点常量/构造器、默认图标背景色与私有仓库判断辅助函数（纯函数，零网络依赖）。

/// GitHub API 基址（生产默认；测试经 `api_base` 覆写指向本地 mock，键仍用此基址保持与
/// `api_etag_cache` 表中既有 `https://api.github.com/...` 键一致）。
pub const GITHUB_API_BASE: &str = "https://api.github.com";

/// 应用缺省底色渐变（图标占位/未收录兜底的唯一来源）：
/// 与 `yezi-gpui` 的 `theme::DEFAULT_ICON_BG` 及前端 `src/styles/tokens.ts` 同值；
/// 新代码一律引用本常量，禁止手写字面渐变。
pub const DEFAULT_ICON_BG: &str = "linear-gradient(135deg, #475569, #334155)";

/// GitHub `/repos/{owner}/{repo}` 端点（`api_etag_cache` 键）。`owner`/`repo` 段一律
/// percent-encoding，所有调用点共用以保证缓存键与请求 URL 同形。
pub fn github_repo_endpoint(owner: &str, repo: &str) -> String {
    format!(
        "{}/repos/{}/{}",
        GITHUB_API_BASE,
        urlencoding::encode(owner),
        urlencoding::encode(repo)
    )
}

/// GitHub `/repos/{owner}/{repo}/releases/latest` 端点（编码口径同 [`github_repo_endpoint`]）。
pub fn github_latest_release_endpoint(owner: &str, repo: &str) -> String {
    format!("{}/releases/latest", github_repo_endpoint(owner, repo))
}

/// GitHub `/repos/{owner}/{repo}/readme` 端点（编码口径同 [`github_repo_endpoint`]）。
pub fn github_readme_endpoint(owner: &str, repo: &str) -> String {
    format!("{}/readme", github_repo_endpoint(owner, repo))
}

/// 仓库 JSON 私有标记：`private == true` 或 `visibility == "private"`。
pub fn is_private_flag(private: bool, visibility: Option<&str>) -> bool {
    private || visibility.is_some_and(|v| v.trim().eq_ignore_ascii_case("private"))
}

/// 从 GitHub 仓库 JSON 文本读取私有标记；无法解析返回 `None`。
pub fn repo_json_is_private(payload_json: &str) -> Option<bool> {
    let v: serde_json::Value = serde_json::from_str(payload_json).ok()?;
    let obj = v.as_object()?;
    let private = obj
        .get("private")
        .and_then(|p| p.as_bool())
        .unwrap_or(false);
    let visibility = obj.get("visibility").and_then(|p| p.as_str());
    Some(is_private_flag(private, visibility))
}

/// 校验 GitHub 用户名格式：1–39 个 ASCII 字母/数字/连字符，首尾非 `-`，不含 `--`。
pub fn is_valid_github_username(raw: &str) -> bool {
    if raw.is_empty() || raw.len() > 39 {
        return false;
    }
    if raw.starts_with('-') || raw.ends_with('-') || raw.contains("--") {
        return false;
    }
    raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// 去除首尾空白并校验 GitHub 开发者账号。
pub fn validate_github_username(raw: &str) -> Result<&str, String> {
    let dev = raw.trim();
    if dev.is_empty() {
        return Err("开发者账号不能为空".to_string());
    }
    if !is_valid_github_username(dev) {
        return Err("无效的开发者账号名称".to_string());
    }
    Ok(dev)
}
