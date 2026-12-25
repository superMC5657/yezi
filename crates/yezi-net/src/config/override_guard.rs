use super::license_gate::validate_embedded_license_gate;
use super::schema::{ProjectConfig, RECENT_VIEW_DISPLAY_MAX};

pub(super) fn is_path_locked(locked: &[String], path: &str) -> bool {
    let target = path.trim();
    if target.is_empty() {
        return false;
    }
    locked.iter().any(|raw| {
        let entry = raw.trim();
        !entry.is_empty()
            && (entry == "*" || entry == target || target.starts_with(&format!("{entry}.")))
    })
}

pub(super) fn get_json_path<'a>(
    root: &'a serde_json::Value,
    path: &str,
) -> Option<&'a serde_json::Value> {
    let mut cur = root;
    for seg in path.split('.') {
        cur = cur.as_object()?.get(seg)?;
    }
    Some(cur)
}

fn set_json_path(root: &mut serde_json::Value, path: &str, val: serde_json::Value) -> bool {
    let mut parts = path.split('.').peekable();
    let mut cur = root;
    while let Some(seg) = parts.next() {
        let Some(obj) = cur.as_object_mut() else {
            return false;
        };
        if parts.peek().is_none() {
            obj.insert(seg.to_string(), val);
            return true;
        }
        let Some(next) = obj.get_mut(seg) else {
            return false;
        };
        cur = next;
    }
    false
}

/// 递归将 `src` 中已在 `dst` 存在的键合并覆写到 `dst`（缺省键保留 `dst` 基线，未知键忽略）。
fn deep_merge_known_json(dst: &mut serde_json::Value, src: &serde_json::Value) {
    if let (Some(dst_map), Some(src_map)) = (dst.as_object_mut(), src.as_object()) {
        for (k, v) in src_map {
            if let Some(dst_child) = dst_map.get_mut(k) {
                deep_merge_known_json(dst_child, v);
            }
        }
    } else {
        *dst = src.clone();
    }
}

pub(super) struct ParsedExternalConfig {
    pub config: ProjectConfig,
    pub warnings: Vec<String>,
}

/// 解析外部 `yezi.toml` 并按编译期 `[compile_locks].locked` 清单将指定段/字段强制覆写为编译期嵌入值；
/// 外部未显式声明的段/字段沿用 `compiled` 基线，`[compile_locks]` 段自身恒锁，外部不一致直接忽略并记告警。
pub(super) fn parse_and_lock_external_config(
    content: &str,
    compiled: &ProjectConfig,
) -> Result<ParsedExternalConfig, String> {
    let ext_table: toml::Table = toml::from_str(content).map_err(|e| e.to_string())?;
    let mut ext_val = serde_json::to_value(ext_table).map_err(|e| e.to_string())?;
    let compiled_val = serde_json::to_value(compiled).map_err(|e| e.to_string())?;
    let mut warnings = Vec::new();

    if let Some(ext_locks) = ext_val
        .as_object_mut()
        .and_then(|obj| obj.remove("compile_locks"))
    {
        if let Some(compiled_locks) = compiled_val.get("compile_locks") {
            let mut merged_locks = compiled_locks.clone();
            deep_merge_known_json(&mut merged_locks, &ext_locks);
            if &merged_locks != compiled_locks {
                warnings.push("compile_locks runtime override ignored".to_string());
            }
        }
    }

    let mut merged = compiled_val.clone();
    deep_merge_known_json(&mut merged, &ext_val);

    if compiled
        .compile_locks
        .locked
        .iter()
        .any(|p| p.trim() == "*")
    {
        if merged != compiled_val {
            warnings.push("compile_locks wildcard '*' ignored external overrides".to_string());
        }
        return Ok(ParsedExternalConfig {
            config: compiled.clone(),
            warnings,
        });
    }

    for raw in &compiled.compile_locks.locked {
        let path = raw.trim();
        if path.is_empty() || path == "compile_locks" || path.starts_with("compile_locks.") {
            continue;
        }
        let Some(compiled_node) = get_json_path(&compiled_val, path) else {
            warnings.push(format!("compile_locks unknown path='{}'", path));
            continue;
        };
        let differs = get_json_path(&merged, path)
            .map(|ext_node| ext_node != compiled_node)
            .unwrap_or(true);
        if differs {
            warnings.push(format!("{} runtime override ignored", path));
            let _ = set_json_path(&mut merged, path, compiled_node.clone());
        }
    }

    if let Some(ch_val) = get_json_path(&merged, "app.channel") {
        let valid = ch_val.as_str().and_then(yezi_model::ReleaseChannel::parse);
        match valid {
            Some(ch) => {
                let _ = set_json_path(
                    &mut merged,
                    "app.channel",
                    serde_json::Value::String(ch.as_str().to_string()),
                );
            }
            None => {
                let raw_display = ch_val
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| ch_val.to_string());
                warnings.push(format!(
                    "app.channel invalid override ignored value='{}'",
                    raw_display
                ));
                let _ = set_json_path(
                    &mut merged,
                    "app.channel",
                    serde_json::Value::String(compiled.app.channel.as_str().to_string()),
                );
            }
        }
    }

    // 负数等无法反序列化为 usize 的输入也只回退这一项。
    if let Some(limit) = merged.pointer_mut("/limits/recent_view_display_limit") {
        if limit
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .is_none()
        {
            warnings.push(format!(
                "limits.recent_view_display_limit invalid override ignored value='{limit}'"
            ));
            *limit = compiled.limits.recent_view_display_limit.into();
        }
    }
    let config = serde_json::from_value::<ProjectConfig>(merged).map_err(|e| e.to_string())?;
    Ok(ParsedExternalConfig { config, warnings })
}

/// 按编译期锁定清单合并外部配置，再对可覆写项执行防呆校验。
pub(super) fn load_external_config(
    content: &str,
    compiled: &ProjectConfig,
) -> Result<(ProjectConfig, Vec<String>), String> {
    let ParsedExternalConfig {
        config,
        mut warnings,
    } = parse_and_lock_external_config(content, compiled)?;
    let effective = sanitize_external_overrides(config, compiled, &mut warnings);
    Ok((effective, warnings))
}

pub(super) fn legacy_mirror_override(content: &str, compiled: &ProjectConfig) -> Option<String> {
    if is_path_locked(&compiled.compile_locks.locked, "network.default_mirror_url") {
        return None;
    }
    let doc = content.parse::<toml::Table>().ok()?;
    let prefix = doc
        .get("network")?
        .get("default_mirror_url")?
        .as_str()?
        .trim()
        .trim_end_matches('/');
    is_valid_https_url(prefix, true).then(|| prefix.to_owned())
}

fn is_valid_https_url(raw: &str, require_domain_host: bool) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\\') || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let Ok(url) = reqwest::Url::parse(trimmed) else {
        return false;
    };
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    if !url.host_str().is_some_and(|h| !h.is_empty()) {
        return false;
    }
    if require_domain_host && crate::mirror::validate_custom_proxy(trimmed).is_err() {
        return false;
    }
    true
}

fn is_valid_repo_coord(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let mut parts = trimmed.split('/');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(owner), Some(repo), None) => !owner.is_empty() && !repo.is_empty(),
        _ => false,
    }
}

fn sanitize_https_field(
    field: &mut String,
    compiled: &str,
    name: &str,
    require_domain_host: bool,
    strip_trailing_slash: bool,
    warnings: &mut Vec<String>,
) {
    let candidate = field.trim();
    let normalized = if strip_trailing_slash {
        candidate.trim_end_matches('/')
    } else {
        candidate
    };
    if is_valid_https_url(normalized, require_domain_host) {
        *field = normalized.to_string();
    } else {
        warnings.push(format!(
            "{} invalid override ignored value='{}'",
            name,
            crate::log_support::sanitize_url(field)
        ));
        *field = compiled.to_string();
    }
}

fn sanitize_repo_field(field: &mut String, compiled: &str, name: &str, warnings: &mut Vec<String>) {
    if is_valid_repo_coord(field) {
        *field = field.trim().to_string();
    } else {
        warnings.push(format!(
            "{} invalid override ignored value='{}'",
            name, field
        ));
        *field = compiled.to_string();
    }
}

fn sanitize_nonzero<T: Copy + Default + PartialEq>(
    field: &mut T,
    compiled: T,
    name: &str,
    warnings: &mut Vec<String>,
) {
    if *field == T::default() {
        warnings.push(format!("{}=0 invalid override ignored", name));
        *field = compiled;
    }
}

/// 外部可覆写项防呆校验（fail-closed）：非法值回退编译期基线并记录脱敏后的启动告警。
pub(super) fn sanitize_external_overrides(
    mut external: ProjectConfig,
    compiled: &ProjectConfig,
    warnings: &mut Vec<String>,
) -> ProjectConfig {
    let id_trimmed = external.app.identifier.trim();
    if id_trimmed.is_empty()
        || id_trimmed.contains('/')
        || id_trimmed.contains('\\')
        || id_trimmed.chars().any(char::is_whitespace)
    {
        warnings.push(format!(
            "app.identifier invalid override ignored value='{}'",
            external.app.identifier
        ));
        external.app.identifier = compiled.app.identifier.clone();
    } else {
        external.app.identifier = id_trimmed.to_string();
    }

    sanitize_nonzero(
        &mut external.logging.keep_days,
        compiled.logging.keep_days,
        "logging.keep_days",
        warnings,
    );
    sanitize_nonzero(
        &mut external.logging.max_total_mb,
        compiled.logging.max_total_mb,
        "logging.max_total_mb",
        warnings,
    );
    sanitize_nonzero(
        &mut external.logging.max_single_file_mb,
        compiled.logging.max_single_file_mb,
        "logging.max_single_file_mb",
        warnings,
    );
    sanitize_nonzero(
        &mut external.logging.rotation_keep_count,
        compiled.logging.rotation_keep_count,
        "logging.rotation_keep_count",
        warnings,
    );

    let recent_limit = external.limits.recent_view_display_limit;
    if !(1..=RECENT_VIEW_DISPLAY_MAX).contains(&recent_limit) {
        warnings.push(format!(
            "limits.recent_view_display_limit invalid override ignored value='{recent_limit}'"
        ));
        external.limits.recent_view_display_limit = compiled.limits.recent_view_display_limit;
    }

    sanitize_https_field(
        &mut external.trends.doforce_url,
        &compiled.trends.doforce_url,
        "trends.doforce_url",
        true,
        false,
        warnings,
    );
    sanitize_https_field(
        &mut external.site.web_base_url,
        &compiled.site.web_base_url,
        "site.web_base_url",
        false,
        true,
        warnings,
    );
    sanitize_repo_field(
        &mut external.site.app_repo,
        &compiled.site.app_repo,
        "site.app_repo",
        warnings,
    );
    sanitize_https_field(
        &mut external.launchpad.default_source_url,
        &compiled.launchpad.default_source_url,
        "launchpad.default_source_url",
        false,
        false,
        warnings,
    );
    sanitize_repo_field(
        &mut external.launchpad.discussions_repo,
        &compiled.launchpad.discussions_repo,
        "launchpad.discussions_repo",
        warnings,
    );
    sanitize_https_field(
        &mut external.launchpad.submit_issue_url,
        &compiled.launchpad.submit_issue_url,
        "launchpad.submit_issue_url",
        false,
        false,
        warnings,
    );
    sanitize_https_field(
        &mut external.launchpad.submit_web_url,
        &compiled.launchpad.submit_web_url,
        "launchpad.submit_web_url",
        false,
        false,
        warnings,
    );
    sanitize_https_field(
        &mut external.catalog.submit_issue_url,
        &compiled.catalog.submit_issue_url,
        "catalog.submit_issue_url",
        false,
        false,
        warnings,
    );

    if let Err(reason) = validate_embedded_license_gate(&external.license_gate) {
        warnings.push(format!(
            "license_gate invalid override ignored reason='{}'",
            reason
        ));
        external.license_gate = compiled.license_gate.clone();
    }

    if crate::minisign_util::decode_public_key(&external.updater.pubkey).is_err() {
        warnings.push("updater.pubkey invalid override ignored".to_string());
        external.updater.pubkey = compiled.updater.pubkey.clone();
    } else {
        external.updater.pubkey = external.updater.pubkey.trim().to_string();
    }

    sanitize_https_endpoints(
        &mut external.updater.endpoints_stable,
        &compiled.updater.endpoints_stable,
        "updater.endpoints_stable",
        warnings,
    );
    sanitize_https_endpoints(
        &mut external.updater.endpoints_preview,
        &compiled.updater.endpoints_preview,
        "updater.endpoints_preview",
        warnings,
    );

    external
}

fn sanitize_https_endpoints(
    field: &mut Vec<String>,
    compiled: &[String],
    name: &str,
    warnings: &mut Vec<String>,
) {
    let cleaned: Vec<String> = field
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| is_valid_https_url(s, false))
        .collect();
    if cleaned.is_empty() || cleaned.len() != field.len() {
        warnings.push(format!("{name} invalid override ignored"));
        *field = compiled.to_vec();
    } else {
        *field = cleaned;
    }
}
