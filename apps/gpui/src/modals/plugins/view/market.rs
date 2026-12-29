use super::management::secondary;
use super::*;
use crate::components::status_icon;
use crate::utils::time::format_local_datetime;
use gpui_component::input::{Input as SearchInput, InputEvent};
use yezi_core::services::plugins::{MarketNotice, MarketState, OfferAction};

pub(super) fn visible(s: &Snapshot) -> bool {
    !s.discovery.is_empty() || s.market.state != MarketState::Unconfigured
}

pub(super) fn reason(error: Error) -> &'static str {
    match error {
        Error::Identity => "conflict",
        Error::UnsupportedApi => "missing_api",
        Error::UnsupportedCapability => "missing_capability",
        Error::Unsupported => "market_unsupported",
        Error::Incompatible => "market_incompatible",
        Error::Unreviewed => "market_unreviewed",
        Error::Expired => "market_read_only",
        Error::Download => "market_unavailable",
        Error::Signature => "market_signature",
        Error::History => "market_history",
        Error::Delisted => "market_delisted",
        Error::Revoked => "market_revoked",
        _ => "market_invalid",
    }
}
pub(super) fn operation_error(error: Error) -> &'static str {
    match error {
        Error::Download | Error::Timeout => "market_download_error",
        Error::Integrity | Error::InvalidPackage | Error::Limit => "market_failure",
        Error::Expired | Error::Stale | Error::Cancelled | Error::Busy | Error::Delisted => {
            error_key(error)
        }
        _ => reason(error),
    }
}

pub(super) fn restriction(error: Error, l: Locale, theme: &YeziTheme) -> gpui::Div {
    secondary(theme, tr(l, reason(error)))
        .text_size(theme.typography.sm)
        .debug_selector(|| "market-restricted".into())
        .when(error != Error::Delisted, |v| {
            v.text_color(theme.palette.status_warning)
        })
}

pub(super) fn updates(s: &Snapshot) -> usize {
    s.discovery
        .iter()
        .filter(|o| o.action == OfferAction::Update)
        .count()
}

impl PluginDialog {
    pub(super) fn init_market_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = Locale::current(cx);
        let field =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr(locale, "market_search")));
        cx.subscribe_in(&field, window, |_, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        self.market_search = Some(field);
    }

    pub(super) fn search_bar(&self, theme: &YeziTheme) -> gpui::Div {
        div()
            .debug_selector(|| "market-search".into())
            .w_full()
            .min_w_0()
            .when_some(self.market_search.as_ref(), |v, input| {
                v.child(
                    SearchInput::new(input)
                        .prefix(status_icon(
                            YeziIcon::Search,
                            theme.space(15.),
                            Some(theme.palette.text_secondary),
                        ))
                        .cleanable(true),
                )
            })
    }

    pub(super) fn market_status(&self, s: &Snapshot, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let data = &s.market;
        let theme = YeziTheme::global(cx);
        let (label, icon) = match data.state {
            MarketState::Verified => ("market_verified", YeziIcon::ShieldCheck),
            MarketState::Expired => ("market_expired", YeziIcon::Clock),
            MarketState::Cached => ("market_cached", YeziIcon::Clock),
            MarketState::Offline => ("market_offline", YeziIcon::AlertCircle),
            MarketState::History => ("market_history", YeziIcon::ShieldAlert),
            _ => ("market_idle", YeziIcon::ShieldCheck),
        };
        let mut text = tr(
            l,
            if data.refreshing {
                "market_refreshing"
            } else {
                label
            },
        );
        if let Some(at) = data.verified_at {
            text.push_str(&format!(" · {}", format_local_datetime(at as i64)));
        }
        if matches!(
            data.state,
            MarketState::Offline | MarketState::Cached | MarketState::Expired
        ) {
            text.push_str(&format!("  {}", tr(l, "market_offline_note")));
            if data.verified_at.is_some() {
                text.push(' ');
                text.push_str(&tr(l, "market_readonly"));
            }
            if let Some(err) = data
                .error
                .filter(|err| !matches!(err, Error::Download | Error::Timeout))
            {
                text.push(' ');
                text.push_str(&tr(
                    l,
                    if err == Error::Signature {
                        "market_signature"
                    } else {
                        "market_refresh_failed"
                    },
                ));
            }
        }
        h_flex()
            .debug_selector(|| "market-status".into())
            .gap_2()
            .w_full()
            .child(status_icon(
                icon,
                theme.space(14.),
                Some(theme.palette.text_secondary),
            ))
            .child(
                secondary(theme, text)
                    .min_w_0()
                    .flex_1()
                    .text_size(theme.typography.sm),
            )
            .when(data.state != MarketState::History, |row| {
                row.child(
                    action(cx, "market-refresh", tr(l, "market_refresh"), |d, cx| {
                        d.submit(Action::RefreshMarket, cx)
                    })
                    .icon(YeziIcon::RefreshCw)
                    .ghost()
                    .disabled(data.refreshing || self.busy),
                )
            })
    }

    pub(super) fn transfers(&self, s: &Snapshot, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        v_flex()
            .w_full()
            .gap_2()
            .children(s.market.downloads.iter().map(|(id, d)| {
                let request = d.request.clone();
                let fraction = d.received.min(d.total) as f32 / d.total.max(1) as f32;
                h_flex()
                    .w_full()
                    .gap_3()
                    .debug_selector(|| "market-progress".into())
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(secondary(
                                theme,
                                format!("{} · {id}", tr(l, "market_download")),
                            ))
                            .child(
                                div()
                                    .h(theme.space(4.))
                                    .w_full()
                                    .rounded_full()
                                    .bg(theme.palette.bg_fill_control)
                                    .child(
                                        div()
                                            .h_full()
                                            .rounded_full()
                                            .bg(theme.palette.text_primary)
                                            .w(gpui::relative(fraction)),
                                    ),
                            ),
                    )
                    .child(secondary(theme, format!("{}%", (fraction * 100.) as usize)))
                    .child(action(
                        cx,
                        SharedString::from(format!("market-cancel-{request}")),
                        tr(l, "market_cancel"),
                        move |d, cx| {
                            if d.request.as_ref() == Some(&request) {
                                d.cancel_operation(cx);
                            } else if let Some(global) = YeziGlobal::try_global(cx) {
                                let service = global.core.plugins.clone();
                                let request = request.clone();
                                global.tokio.spawn(async move {
                                    let _ = service.dispatch(Action::Cancel { request }).await;
                                });
                            }
                        },
                    ))
            }))
    }
}

pub(super) fn compatibility(
    publisher: Option<&str>,
    api: u32,
    target: Option<&str>,
    app: Option<&str>,
    l: Locale,
) -> String {
    let mut labels = Vec::new();
    if let Some(name) = publisher {
        labels.push(name.to_owned());
    }
    if let Some(target) = target {
        labels.push(
            if target == "windows-x86_64" {
                "Windows x64"
            } else {
                target
            }
            .to_owned(),
        );
    }
    labels.push(format!("API v{api}"));
    if let Some(range) = app {
        labels.push(crate::i18n::t_args(
            l,
            "plugins.market_client",
            &[("range", range)],
        ));
    }
    labels.join(" · ")
}

pub(super) fn requirements(
    n: &MarketNotice,
    alternate: bool,
    l: Locale,
    theme: &YeziTheme,
) -> gpui::Div {
    let row = h_flex()
        .flex_wrap()
        .gap_1()
        .when(alternate, |v| {
            v.child(secondary(theme, format!("v{}", n.version)).text_size(theme.typography.sm))
        })
        .child(restriction(n.reason, l, theme));
    let body = v_flex().gap_1().child(row);
    if alternate
        && !matches!(
            n.reason,
            Error::Unsupported
                | Error::UnsupportedApi
                | Error::UnsupportedCapability
                | Error::Unreviewed
                | Error::Incompatible
        )
    {
        return body;
    }
    let meta = compatibility(
        (!alternate).then_some(n.publisher.as_str()),
        n.api,
        n.target.as_deref(),
        n.app.as_deref(),
        l,
    );
    body.when(alternate, |v| {
        v.debug_selector(|| "market-alternate-requirements".into())
    })
    .child(secondary(theme, meta).text_size(theme.typography.sm))
    .when(!n.requires.is_empty(), |v| {
        v.child(secondary(theme, n.requires.join(" · ")).text_size(theme.typography.sm))
    })
}

pub(super) fn unavailable(n: &MarketNotice, l: Locale, theme: &YeziTheme) -> gpui::Div {
    h_flex()
        .debug_selector(|| "market-blocked".into())
        .w_full()
        .items_start()
        .p(theme.space(16.))
        .bg(theme.palette.bg_fill_control)
        .rounded(theme.radii.lg)
        .gap_3()
        .child(
            management::glyph(YeziIcon::Package, false, theme)
                .size(theme.space(44.))
                .bg(theme.palette.bg_card),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .font_weight(crate::theme::FONT_WEIGHT_SEMIBOLD)
                        .text_size(theme.typography.lg)
                        .child(format!(
                            "{} · v{}",
                            localized(l, &n.name, &n.name_en),
                            n.version
                        )),
                )
                .child(requirements(n, false, l, theme)),
        )
}
