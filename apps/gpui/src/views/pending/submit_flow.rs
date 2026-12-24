//! GitHub Issue 预填提交流程（预填 URL 超过 `PREFILL_URL_LENGTH_LIMIT` 时先复制 Issue 正文再打开）。

use crate::i18n::{t_args, Locale};
use crate::theme::NoticeTone;

pub const PREFILL_URL_LENGTH_LIMIT: usize = 8000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubmitPrefillAction {
    OpenUrl {
        url: String,
    },
    CopyPayloadFallback {
        payload_len: usize,
        url: String,
        payload: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubmitPrefillFeedback {
    /// 需要告诉用户的情况；直接打开了预填页时没有。
    pub notice: Option<(NoticeTone, String)>,
    pub opened_url: bool,
    pub copied_text: Option<String>,
}

/// 纯函数判定预填 URL 长度分支：
/// - `url.len() <= 8000`：直接打开 GitHub Issue 预填页；
/// - `url.len() > 8000`：需先复制 Issue body 载荷，再尝试打开预填页或退化仅提示复制。
pub fn plan_submit_prefill(pr_url: &str, payload: Option<&str>) -> SubmitPrefillAction {
    if pr_url.len() <= PREFILL_URL_LENGTH_LIMIT {
        SubmitPrefillAction::OpenUrl {
            url: pr_url.to_string(),
        }
    } else {
        let body = payload.unwrap_or("").to_string();
        SubmitPrefillAction::CopyPayloadFallback {
            payload_len: pr_url.len(),
            url: pr_url.to_string(),
            payload: body,
        }
    }
}

/// 执行纯协调流程（便于单元测试直接验证 `<= 8000`、`> 8000` 与打开失败降级复制 URL）。
pub fn run_submit_prefill_with_effects(
    locale: Locale,
    pr_url: &str,
    payload: Option<&str>,
    mut copy_to_clipboard: impl FnMut(&str) -> Result<(), String>,
    mut open_external_url: impl FnMut(&str) -> Result<(), String>,
) -> SubmitPrefillFeedback {
    match plan_submit_prefill(pr_url, payload) {
        SubmitPrefillAction::OpenUrl { url } => match open_external_url(&url) {
            Ok(()) => SubmitPrefillFeedback {
                notice: None,
                opened_url: true,
                copied_text: None,
            },
            Err(err) => {
                if copy_to_clipboard(&url).is_ok() {
                    SubmitPrefillFeedback {
                        notice: Some((
                            NoticeTone::Warning,
                            t_args(
                                locale,
                                "pending.pr.open_failed_copied",
                                &[("message", err.as_str())],
                            ),
                        )),
                        opened_url: false,
                        copied_text: Some(url),
                    }
                } else {
                    SubmitPrefillFeedback {
                        notice: Some((
                            NoticeTone::Error,
                            t_args(
                                locale,
                                "pending.pr.open_failed",
                                &[("message", err.as_str())],
                            ),
                        )),
                        opened_url: false,
                        copied_text: None,
                    }
                }
            }
        },
        SubmitPrefillAction::CopyPayloadFallback {
            payload_len,
            url,
            payload,
        } => {
            let len_str = payload_len.to_string();
            if !payload.is_empty() && copy_to_clipboard(&payload).is_ok() {
                let opened = open_external_url(&url).is_ok();
                SubmitPrefillFeedback {
                    notice: Some((
                        NoticeTone::Info,
                        t_args(
                            locale,
                            "pending.pr.payload_copied",
                            &[("length", len_str.as_str())],
                        ),
                    )),
                    opened_url: opened,
                    copied_text: Some(payload),
                }
            } else {
                let _ = copy_to_clipboard(&url);
                SubmitPrefillFeedback {
                    notice: Some((
                        NoticeTone::Warning,
                        t_args(
                            locale,
                            "pending.pr.url_too_long",
                            &[("length", len_str.as_str())],
                        ),
                    )),
                    opened_url: false,
                    copied_text: Some(url),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_within_limit_opens_directly_without_copy() {
        let short_url = format!(
            "https://github.com/superMC5657/yezi-catalog/issues/new?{}",
            "a".repeat(120)
        );
        let mut opened = None;
        let mut copied = None;
        let res = run_submit_prefill_with_effects(
            Locale::ZhCn,
            &short_url,
            Some("payload"),
            |txt| {
                copied = Some(txt.to_string());
                Ok(())
            },
            |u| {
                opened = Some(u.to_string());
                Ok(())
            },
        );
        assert!(res.opened_url && res.notice.is_none());
        assert_eq!(opened.as_deref(), Some(short_url.as_str()));
        assert_eq!(copied, None);
    }

    #[test]
    fn url_exceeding_8000_chars_copies_payload_fallback() {
        let long_url = format!(
            "https://github.com/org/repo/issues/new?body={}",
            "x".repeat(8050)
        );
        let mut copied = None;
        let res = run_submit_prefill_with_effects(
            Locale::ZhCn,
            &long_url,
            Some("full_pr_markdown_payload"),
            |txt| {
                copied = Some(txt.to_string());
                Ok(())
            },
            |_| Ok(()),
        );
        assert_eq!(copied.as_deref(), Some("full_pr_markdown_payload"));
        assert_eq!(res.notice.unwrap().0, NoticeTone::Info);
    }

    #[test]
    fn open_failure_falls_back_to_copying_url() {
        let url = "https://github.com/org/repo/issues/new";
        let mut copied = None;
        let res = run_submit_prefill_with_effects(
            Locale::EnUs,
            url,
            None,
            |txt| {
                copied = Some(txt.to_string());
                Ok(())
            },
            |_| Err("no browser".to_string()),
        );
        assert!(!res.opened_url);
        assert_eq!(copied.as_deref(), Some(url));
        assert_eq!(res.notice.unwrap().0, NoticeTone::Warning);
    }
}
