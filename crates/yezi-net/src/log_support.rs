//! 业务日志脱敏与格式化辅助（host 脱敏、首行截断、basename 提取与 HTTP 错误脱敏）。

/// 取 URL 的 host（小写）；解析失败返回 `unknown`。
pub fn host_of(url: &str) -> String {
    let s = url.trim();
    let after = match s.find("://") {
        Some(i) => &s[i + 3..],
        None => s,
    };
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let mut hostport = &after[..end];
    if let Some(at) = hostport.rfind('@') {
        hostport = &hostport[at + 1..];
    }
    let host: &str = if hostport.starts_with('[') {
        match hostport.find(']') {
            Some(e) => &hostport[..=e],
            None => hostport,
        }
    } else {
        match hostport.find(':') {
            Some(i) => &hostport[..i],
            None => hostport,
        }
    };
    let h = host.trim().trim_matches('.').to_lowercase();
    if h.is_empty() {
        "unknown".to_string()
    } else {
        h
    }
}

/// 脱敏 URL 中的敏感 query 参数键（仅匹配键名，保留路径与非敏感查询参数）。
pub fn sanitize_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let (base, query_part) = match trimmed.find('?') {
        Some(pos) => (&trimmed[..pos], Some(&trimmed[pos + 1..])),
        None => (trimmed, None),
    };

    let Some(query) = query_part else {
        return base.to_string();
    };

    if query.trim().is_empty() {
        return format!("{}?", base);
    }

    let is_sensitive_key = |key: &str| -> bool {
        let k = key.trim().to_ascii_lowercase();
        if k.is_empty() {
            return false;
        }
        // 精确键（六键 + 常见单键）：`vscode` 等子串宿主永不命中。
        match k.as_str() {
            "code" | "device_code" | "user_code" | "api_key" | "api-key" | "apikey" | "token"
            | "secret" | "sig" | "signature" | "key" | "auth" | "credential" | "pass"
            | "password" => return true,
            _ => {}
        }
        // 长键子串：足够长，无碰撞风险。
        if k.contains("token")
            || k.contains("secret")
            || k.contains("credential")
            || k.contains("password")
            || k.contains("signature")
            || k.contains("apikey")
            || k.contains("api_key")
            || k.contains("api-key")
            || k.contains("device_code")
            || k.contains("user_code")
        {
            return true;
        }
        // 服务端签名头透传进 query 时：`x-amz-` / `x-goog-` / `x-ms-` 前缀。
        if k.starts_with("x-amz-") || k.starts_with("x-goog-") || k.starts_with("x-ms-") {
            return true;
        }
        // 短键用分隔符分词匹配：`design` / `monkey` / `author` / `bypass` 不触发，
        // 而 `auth-token` / `client_key` / `my_sig` 照常脱敏。
        for part in k.split(['_', '-', '.', ':', '[', ']']) {
            if matches!(part, "sig" | "key" | "auth" | "pass") {
                return true;
            }
        }
        false
    };

    // 手工扫描：按 `&` / `;` 切分并原样保留分隔符（均为 ASCII，索引恒为字符边界）。
    let mut out = String::with_capacity(trimmed.len());
    out.push_str(base);
    out.push('?');
    let mut emitted = false;
    let mut staged_sep: Option<char> = None;
    let mut start = 0;
    loop {
        let rest = &query[start..];
        let (seg, sep, next) = match rest.find(['&', ';']) {
            Some(r) => (&rest[..r], rest.as_bytes()[r] as char, start + r + 1),
            None => (rest, '\0', query.len() + 1),
        };
        if !seg.is_empty() {
            if emitted {
                out.push(staged_sep.unwrap_or('&'));
            }
            if let Some((k, _v)) = seg.split_once('=') {
                if is_sensitive_key(k) {
                    out.push_str(k);
                    out.push_str("=***");
                } else {
                    out.push_str(seg);
                }
            } else if is_sensitive_key(seg) {
                out.push_str(seg);
                out.push_str("=***");
            } else {
                out.push_str(seg);
            }
            emitted = true;
            staged_sep = None;
        }
        if next > query.len() {
            break;
        }
        if sep != '\0' && staged_sep.is_none() {
            staged_sep = Some(sep);
        }
        start = next;
    }
    out
}

/// 取首行并按 chars 截断至 160（字符边界安全）。
pub fn short_reason(msg: &str) -> String {
    let first = msg.lines().next().unwrap_or("").trim();
    if first.chars().count() <= 160 {
        first.to_string()
    } else {
        first.chars().take(160).collect()
    }
}

/// Public diagnostics are separate from the authenticated approval channel.
/// Preserve vendor text, not transport-only fields and terminal formatting.
pub fn installer_diagnostic(raw: &str) -> String {
    let text = crate::z_log::redact(raw);
    let mut clean = String::new();
    for line in text.lines() {
        let end = ["install-asset:", "install-approval:"]
            .iter()
            .filter_map(|marker| line.find(marker))
            .min()
            .unwrap_or(line.len());
        let mut chars = line[..end].trim().chars();
        let mut row = String::new();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' && chars.as_str().starts_with('[') {
                chars.next();
                for code in chars.by_ref() {
                    if ('@'..='~').contains(&code) {
                        break;
                    }
                }
            } else if !ch.is_control()
                && !matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            {
                row.push(ch);
            }
        }
        if !row.trim().is_empty() {
            if !clean.is_empty() {
                clean.push('\n');
            }
            clean.push_str(row.trim());
        }
    }
    clean.chars().take(4096).collect()
}

/// 只取 basename（支持 `/` 与 `\`）；为空时回退 `package.bin`。
pub fn file_base(p: &str) -> String {
    let normalized = p.replace('\\', "/");
    let base = normalized.rsplit('/').next().unwrap_or("").trim();
    if base.is_empty() {
        return "package.bin".to_string();
    }
    base.chars().take(80).collect()
}

/// reqwest 错误脱敏：剥离完整 URL（含签名 query）后取首行。
/// 返回已脱敏短原因，调用方另用 `host_of` 记 host。
pub fn http_err_reason(e: &reqwest::Error) -> String {
    let raw = e.to_string();
    let cleaned = match e.url() {
        Some(u) => {
            let us = u.as_str();
            let host = host_of(us);
            raw.replacen(us, &format!("<{}>", host), 1)
        }
        None => raw,
    };
    // 纵深：若 Display 仍内嵌其他 http(s) URL，截掉其 query 部分。
    // 游标向后扫：已脱敏（`<?>` 结尾）或无 query 的 URL 原样跳过，避免空转。
    let mut out = cleaned;
    for prefix in ["https://", "http://"] {
        let mut search_from = 0;
        while let Some(rel) = out[search_from..].find(prefix) {
            let pos = search_from + rel;
            let rest = &out[pos..];
            let url_end = rest
                .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ')')
                .map(|i| pos + i)
                .unwrap_or(out.len());
            let url_slice = &out[pos..url_end];
            if url_slice.ends_with("?>") || !url_slice.contains('?') {
                search_from = url_end;
                continue;
            }
            let q = url_slice.find('?').unwrap();
            let replacement = format!("{}<?>", &url_slice[..q]);
            out.replace_range(pos..url_end, &replacement);
            search_from = pos + replacement.len();
        }
    }
    short_reason(&out)
}

/// 轻量 HTTP 请求诊断摘要：底层请求采集后回传上层宽事件，不在底层直接刷屏打点。
#[derive(Debug, Clone, Default)]
pub struct HttpDiag {
    pub status: Option<u16>,
    pub elapsed_ms: u128,
    pub retries: u8,
    pub bytes: usize,
    pub err_reason: Option<String>,
    pub rate_summary: Option<String>,
    /// 服务端因配额拒绝了请求。
    pub rate_limited: bool,
}

impl HttpDiag {
    pub fn step_label(&self, name: &str) -> String {
        let code = match self.status {
            Some(s) => s.to_string(),
            None => "err".to_string(),
        };
        if self.retries > 0 {
            format!("{}:{}({}ms,r{})", name, code, self.elapsed_ms, self.retries)
        } else {
            format!("{}:{}({}ms)", name, code, self.elapsed_ms)
        }
    }
}

/// 提取 `x-ratelimit-remaining/limit` 简短摘要（如 `"56/60"`）。
pub fn rate_limit_summary(headers: &reqwest::header::HeaderMap) -> Option<String> {
    let (remaining, limit, _) = crate::extract_rate_limit_headers(headers)?;
    Some(format!("{}/{}", remaining, limit))
}

/// 宽事件键值格式化：简单标识符原样输出，空串、空白、引号或换行内容清洗后用单引号包裹。
pub fn format_kv_value(val: &str) -> String {
    let single_line = val.lines().next().unwrap_or("").trim().replace('\r', "");
    if single_line.is_empty() {
        return "''".to_string();
    }
    let needs_quote = single_line
        .chars()
        .any(|c| c.is_whitespace() || c == '\'' || c == '"' || c == '=' || c == ';');
    if !needs_quote {
        return single_line;
    }
    let escaped = single_line.replace('\'', "\"");
    format!("'{}'", escaped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_host_of_strips_signed_query() {
        let url =
            "https://objects.githubusercontent.com/abc/file.msi?X-Amz-Signature=deadbeef&token=123";
        assert_eq!(host_of(url), "objects.githubusercontent.com");
        assert_eq!(host_of("not a url :::"), "not a url");
        assert_eq!(host_of(""), "unknown");
    }

    #[test]
    fn test_short_reason_first_line_chars_safe() {
        let s = "第一行错误\n第二行body不应出现";
        assert_eq!(short_reason(s), "第一行错误");
        let long_cn: String = "汉".repeat(200);
        assert_eq!(short_reason(&long_cn).chars().count(), 160);
    }

    #[test]
    fn test_file_base_never_full_path() {
        assert_eq!(file_base("C:\\Temp\\a\\setup.exe"), "setup.exe");
        assert_eq!(file_base("/tmp/dl/pkg.msi"), "pkg.msi");
        assert_eq!(file_base(""), "package.bin");
    }

    #[test]
    fn test_sanitize_url() {
        assert_eq!(
            sanitize_url("https://api.github.com/repos/7zip/7zip/releases/latest"),
            "https://api.github.com/repos/7zip/7zip/releases/latest"
        );
        assert_eq!(
            sanitize_url("https://api.github.com/search/repositories?q=rust&sort=stars&order=desc"),
            "https://api.github.com/search/repositories?q=rust&sort=stars&order=desc"
        );
        assert_eq!(
            sanitize_url("https://objects.githubusercontent.com/file.msi?X-Amz-Signature=deadbeef&token=123&normal=abc"),
            "https://objects.githubusercontent.com/file.msi?X-Amz-Signature=***&token=***&normal=abc"
        );
        assert_eq!(
            sanitize_url(
                "https://gh-proxy.com/https://github.com/owner/repo/releases/download/v1.0/app.exe"
            ),
            "https://gh-proxy.com/https://github.com/owner/repo/releases/download/v1.0/app.exe"
        );
        assert_eq!(sanitize_url(""), "");
    }

    #[test]
    fn test_sanitize_url_keeps_search_params() {
        // 搜索类非敏感参数原样保留；签名/令牌按 query-key 脱敏；gh-proxy 前缀原样保留。
        assert_eq!(
            sanitize_url(
                "https://api.github.com/search/repositories?q=vscode&sort=stars&per_page=20"
            ),
            "https://api.github.com/search/repositories?q=vscode&sort=stars&per_page=20"
        );
        assert_eq!(
            sanitize_url("https://objects.githubusercontent.com/file.msi?X-Amz-Signature=deadbeef&normal=abc"),
            "https://objects.githubusercontent.com/file.msi?X-Amz-Signature=***&normal=abc"
        );
        assert_eq!(
            sanitize_url(
                "https://gh-proxy.com/https://github.com/owner/repo/releases/download/v1.0/app.exe"
            ),
            "https://gh-proxy.com/https://github.com/owner/repo/releases/download/v1.0/app.exe"
        );
    }

    #[test]
    fn test_sanitize_url_vscode_path_vs_code_param() {
        // 路径段 `vscode` 永不触发；真正的 `code` 查询键必须脱敏；值含敏感词不触发。
        assert_eq!(
            sanitize_url("https://api.github.com/repos/microsoft/vscode/releases/latest"),
            "https://api.github.com/repos/microsoft/vscode/releases/latest"
        );
        assert_eq!(
            sanitize_url(
                "https://github.com/microsoft/vscode/releases/download/v1.0/VSCode.exe?code=secret"
            ),
            "https://github.com/microsoft/vscode/releases/download/v1.0/VSCode.exe?code=***"
        );
        assert_eq!(
            sanitize_url("https://example.com/vscode/update?code=secret&q=vscode&sort=stars"),
            "https://example.com/vscode/update?code=***&q=vscode&sort=stars"
        );
        assert_eq!(
            sanitize_url("https://example.com/dl?token=topsecret&sig=abc123&q=mytoken"),
            "https://example.com/dl?token=***&sig=***&q=mytoken"
        );
        // 键边界：`;` 同为 query 分隔符，分隔形态原样保留。
        assert_eq!(
            sanitize_url("https://example.com/f?q=a;code=secret"),
            "https://example.com/f?q=a;code=secret".replace("code=secret", "code=***")
        );
    }
}
