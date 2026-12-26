//! 仅从平台 API 读取根目录的普通文件，不使用响应里的下载地址或链接目标。
use super::http::{api_headers, AuthScheme, GITHUB_ACCEPT_VALUE, JSON_ACCEPT_VALUE};
use crate::{
    client_registry::PoolKind,
    executor::{HttpExecutor, HttpRequestSpec},
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use reqwest::{header::CONTENT_RANGE, StatusCode};
use serde::Deserialize;
use std::time::Duration;
use urlencoding::encode;
use LicenseReadError::{Invalid, Unavailable};

const LIMIT: usize = 65536;
const FALLBACK: &[&str] = &[
    "LICENSE",
    "LICENSE.md",
    "LICENSE.txt",
    "COPYING",
    "LICENCE",
    "license",
    "license.md",
    "license.txt",
    "copying",
    "licence",
];

#[derive(Clone, Copy)]
pub enum LicenseScope<'a> {
    Primary,
    Root { branch: &'a str },
}

#[derive(Debug, Default)]
pub struct LicenseFiles {
    pub texts: Vec<String>,
    pub primary_id: Option<String>,
    pub incomplete: bool,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum LicenseReadError {
    #[error("许可文件读取失败，请稍后重试")]
    Unavailable,
    #[error("许可文件不完整、版本不一致或格式无效，请核对仓库 LICENSE")]
    Invalid,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Api {
    GitHub,
    GitLab,
    Gitea,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    mode: Option<serde_json::Value>,
    sha: Option<String>,
    id: Option<String>,
}

struct Candidate {
    name: String,
    sha: Option<String>,
}

#[derive(Default)]
struct Directory {
    files: Vec<Candidate>,
    listed: bool,
    incomplete: bool,
}

impl Directory {
    fn push(&mut self, entry: Entry, api: Api) -> Result<(), LicenseReadError> {
        let name = entry.name;
        let lower = name.to_ascii_lowercase();
        if ![
            "license",
            "licence",
            "copying",
            "mitnc",
            "noclaude",
            "no-claude",
            "no_claude",
            "no.claude",
            "no claude",
        ]
        .iter()
        .any(|s| lower.starts_with(s))
        {
            return Ok(());
        }
        if name.len() > 255
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_. -".contains(&b))
            || !matches!(entry.kind.as_deref(), None | Some("file" | "blob"))
            || entry.mode.is_some_and(|v| {
                !matches!(v.as_str(), Some("100644" | "100755"))
                    && !matches!(v.as_u64(), Some(100644 | 100755))
            })
        {
            self.incomplete = true;
            return Ok(());
        }
        let (stem, ext) = lower.split_once('.').unwrap_or((&lower, ""));
        if !matches!(stem, "license" | "licence" | "copying")
            || !matches!(ext, "" | "txt" | "md" | "rst")
            || lower.ends_with('.')
        {
            self.incomplete = true;
        }
        if self.files.len() >= 12 || self.files.iter().any(|f| f.name == name) {
            return Err(Invalid);
        }
        self.files.push(Candidate {
            name,
            sha: if api == Api::GitLab {
                entry.id
            } else {
                entry.sha
            },
        });
        Ok(())
    }
}

#[derive(Deserialize)]
struct GithubFile {
    path: Option<String>,
    name: Option<String>,
    sha: Option<String>,
    content: String,
    encoding: Option<String>,
    size: Option<usize>,
    #[serde(default)]
    truncated: bool,
    license: Option<yezi_model::catalog_models::GitHubLicense>,
}

impl GithubFile {
    fn text(&self) -> Result<String, LicenseReadError> {
        if self.truncated || self.encoding.as_deref().is_some_and(|e| e != "base64") {
            return Err(Invalid);
        }
        let encoded: String = self.content.split_ascii_whitespace().collect();
        let bytes = STANDARD.decode(encoded).map_err(|_| Invalid)?;
        if bytes.len() > LIMIT || self.size.is_some_and(|size| size != bytes.len()) {
            return Err(Invalid);
        }
        String::from_utf8(bytes).map_err(|_| Invalid)
    }
}

struct Reader<'a> {
    api: Api,
    project: String,
    host: &'a str,
    token: Option<&'a str>,
}

impl Reader<'_> {
    async fn get(
        &self,
        path: &str,
        limit: usize,
        raw: bool,
    ) -> Result<Option<Vec<u8>>, LicenseReadError> {
        let github = self.api == Api::GitHub;
        let headers = api_headers(
            if github {
                GITHUB_ACCEPT_VALUE
            } else if raw {
                "text/plain"
            } else {
                JSON_ACCEPT_VALUE
            },
            self.token,
            if self.api == Api::Gitea {
                AuthScheme::Token
            } else {
                AuthScheme::Bearer
            },
        );
        let spec = HttpRequestSpec {
            pool: PoolKind::ForgeApiNoRedirect,
            max_body_bytes: limit,
            observe_host_quota: Some(self.host),
            check_401_ctx: github.then_some("op=license-probe"),
            ..HttpRequestSpec::api_get()
        };
        let response = HttpExecutor::get(spec, &format!("{}{path}", self.project), &headers)
            .await
            .result
            .map_err(|e| match e {
                crate::executor::HttpError::TooLarge => Invalid,
                _ => Unavailable,
            })?;
        match response.status() {
            StatusCode::NOT_FOUND => Ok(None),
            StatusCode::OK
                if !response.truncated && !response.headers().contains_key(CONTENT_RANGE) =>
            {
                Ok(Some(response.body))
            }
            StatusCode::OK | StatusCode::PARTIAL_CONTENT => Err(Invalid),
            _ => Err(Unavailable),
        }
    }

    async fn github_file(&self, path: &str) -> Result<Option<GithubFile>, LicenseReadError> {
        self.get(path, 2 * LIMIT, false)
            .await?
            .map(|b| serde_json::from_slice(&b).map_err(|_| Invalid))
            .transpose()
    }

    async fn directory(&self, branch: &str) -> Result<Directory, LicenseReadError> {
        let mut dir = Directory::default();
        for page in 1..=5 {
            let path = if self.api == Api::GitLab {
                format!("/repository/tree?ref={branch}&per_page=100&page={page}")
            } else {
                "/contents".into()
            };
            let Some(body) = self.get(&path, 8 * 1024 * 1024, false).await? else {
                if page != 1 {
                    return Err(Unavailable);
                }
                dir.files = FALLBACK
                    .iter()
                    .map(|s| Candidate {
                        name: (*s).into(),
                        sha: None,
                    })
                    .collect();
                dir.incomplete = true;
                return Ok(dir);
            };
            dir.listed = true;
            let entries: Vec<Entry> = serde_json::from_slice(&body).map_err(|_| Invalid)?;
            let count = entries.len();
            for entry in entries {
                dir.push(entry, self.api)?;
            }
            if self.api != Api::GitLab || count < 100 {
                dir.incomplete |= count >= 1000;
                return Ok(dir);
            }
        }
        dir.incomplete = true;
        Ok(dir)
    }

    async fn file(
        &self,
        entry: &Candidate,
        branch: &str,
    ) -> Result<Option<String>, LicenseReadError> {
        let name = encode(&entry.name);
        let path = match self.api {
            Api::GitHub => {
                let Some(file) = self.github_file(&format!("/contents/{name}")).await? else {
                    return Ok(None);
                };
                if entry.sha.is_some() && entry.sha != file.sha {
                    return Err(Invalid);
                }
                return file.text().map(Some);
            }
            Api::GitLab => format!("/repository/files/{name}/raw?ref={branch}"),
            Api::Gitea => format!("/raw/{name}"),
        };
        let Some(bytes) = self.get(&path, LIMIT, true).await? else {
            return Ok(None);
        };
        if let Some(expected) = &entry.sha {
            // Git 对象 ID 包含 blob 头和原始字节（含 BOM）。
            let mut blob = format!("blob {}\0", bytes.len()).into_bytes();
            blob.extend_from_slice(&bytes);
            let actual = match expected.len() {
                40 => sha1_smol::Sha1::from(blob).digest().to_string(),
                64 => crate::sha256_digest_hex(&blob),
                _ => return Err(Invalid),
            };
            if !actual.eq_ignore_ascii_case(expected) {
                return Err(Invalid);
            }
        }
        String::from_utf8(bytes).map(Some).map_err(|_| Invalid)
    }

    async fn collect(&self, scope: LicenseScope<'_>) -> Result<LicenseFiles, LicenseReadError> {
        let mut result = LicenseFiles::default();
        let mut primary_name = None;
        let mut primary_sha = None;
        if self.api == Api::GitHub {
            if let Some(primary) = self.github_file("/license").await? {
                result.texts.push(primary.text()?);
                result.primary_id = primary.license.and_then(|l| l.spdx_id);
                primary_name = primary.path.or(primary.name);
                primary_sha = primary.sha;
            }
        }
        let LicenseScope::Root { branch } = scope else {
            return Ok(result);
        };
        let branch = encode(if branch.is_empty() { "HEAD" } else { branch });
        let dir = self.directory(&branch).await?;
        result.incomplete = dir.incomplete
            || (!result.texts.is_empty()
                && !dir
                    .files
                    .iter()
                    .any(|f| Some(&f.name) == primary_name.as_ref()));
        for entry in dir.files {
            let primary = Some(&entry.name) == primary_name.as_ref();
            if primary && entry.sha.is_some() && primary_sha.is_some() {
                if entry.sha != primary_sha {
                    return Err(Invalid);
                }
                continue;
            }
            let text = self.file(&entry, &branch).await?;
            if primary && text.as_ref() != result.texts.first() {
                return Err(Invalid);
            }
            match text {
                Some(text) if !result.texts.contains(&text) => result.texts.push(text),
                None if dir.listed => return Err(Unavailable),
                _ => {}
            }
        }
        Ok(result)
    }
}

pub(super) async fn read(
    api: Api,
    project: String,
    host: &str,
    token: Option<&str>,
    scope: LicenseScope<'_>,
) -> Result<LicenseFiles, LicenseReadError> {
    let reader = Reader {
        api,
        project,
        host,
        token,
    };
    tokio::time::timeout(Duration::from_secs(15), reader.collect(scope))
        .await
        .map_err(|_| Unavailable)?
}

#[cfg(test)]
mod tests;
