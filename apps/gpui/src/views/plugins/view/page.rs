//! The plugin page: three tabs over one snapshot, and the row that both lists and dialogs share.
use super::management::secondary;
use super::*;
use crate::{
    components::{
        app_card::CardFocus as _, controls::icon_tile, status_icon, EmptyState, PageHeader,
        RevealOnFocus as _, SegmentedControl, SegmentedOption, SegmentedSize, StatusTag,
    },
    i18n::t_args,
    theme::{FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD},
};
use gpui::{AnyElement, Hsla, Stateful};
use yezi_core::services::plugins::{MarketNotice, MarketState, Offer, OfferAction, OfferIcon};

/// Everything the snapshot knows about one ID. Which tab it belongs to comes from `shelves`.
pub(super) struct Entry<'a> {
    pub plugin: Option<&'a Installed>,
    pub offer: Option<&'a Offer>,
    pub notice: Option<&'a MarketNotice>,
    /// The version on this computer, or the one on offer when it is not installed.
    pub package: Option<&'a Package>,
    pub builtin: bool,
}

pub(super) fn entry<'a>(s: &'a Snapshot, id: &str) -> Entry<'a> {
    let offer = s.discovery.iter().find(|o| o.package.manifest.id == id);
    let plugin = s.plugins.get(id);
    Entry {
        plugin,
        offer,
        notice: s.market.notices.get(id),
        package: plugin.map(|p| &p.package).or(offer.map(|o| &o.package)),
        builtin: s.shelves.builtin.iter().any(|v| v == id),
    }
}

impl<'a> Entry<'a> {
    pub fn name(&self, id: &'a str, l: Locale) -> &'a str {
        self.package
            .map(|p| localized(l, &p.manifest.name, &p.manifest.name_en))
            .or(self.notice.map(|n| localized(l, &n.name, &n.name_en)))
            .unwrap_or(id)
    }

    pub fn summary(&self, l: Locale) -> &'a str {
        self.offer
            .map(|o| localized(l, &o.summary, &o.summary_en))
            .filter(|text| !text.is_empty())
            .or(self
                .package
                .map(|p| localized(l, &p.manifest.purpose, &p.manifest.purpose_en)))
            .unwrap_or_default()
    }

    pub fn icon(&self) -> YeziIcon {
        match self.offer.map(|o| o.icon) {
            Some(OfferIcon::Languages) => YeziIcon::Languages,
            Some(OfferIcon::List) => YeziIcon::List,
            Some(OfferIcon::Plug) => YeziIcon::Plug,
            Some(OfferIcon::Bird) => YeziIcon::Bird,
            Some(OfferIcon::Package) | None => YeziIcon::Package,
        }
    }

    pub fn tone(&self) -> Option<u8> {
        self.plugin
            .and_then(|p| p.tone)
            .or(self.offer.map(|o| o.tone))
    }

    pub fn enabled(&self) -> bool {
        self.plugin.is_some_and(|p| p.enabled)
    }

    /// The installed and the offered version, when the offer replaces what is installed.
    fn upgrade(&self) -> Option<String> {
        let offer = self.offer.filter(|o| o.action == OfferAction::Update)?;
        Some(format!(
            "v{} → v{}",
            self.plugin?.package.manifest.version, offer.package.manifest.version
        ))
    }
}

pub(super) fn separator(l: Locale) -> &'static str {
    if l == Locale::EnUs {
        ", "
    } else {
        "、"
    }
}

/// Where the commands of a plugin appear, without repeats.
pub(super) fn places(package: &Package, l: Locale) -> Vec<String> {
    let mut places = Vec::new();
    for c in &package.manifest.commands {
        let place = tr(l, command_page(c));
        if !places.contains(&place) {
            places.push(place);
        }
    }
    places
}

pub(super) fn tone_color(tone: Option<u8>, theme: &YeziTheme) -> Hsla {
    tone.and_then(|tone| theme.palette.plugin_tones.get(usize::from(tone)))
        .copied()
        .unwrap_or(theme.palette.text_tertiary)
}

/// Colour identifies the plugin, so its name must always be next to the icon. A plugin that is
/// off loses its colour.
pub(super) fn tile(entry: &Entry, large: bool, off: bool, theme: &YeziTheme) -> gpui::Div {
    let side = if large { 52. } else { 38. };
    let color = tone_color(entry.tone().filter(|_| !off), theme);
    h_flex()
        .flex_shrink_0()
        .justify_center()
        .size(theme.space(side))
        .rounded(theme.space(side * 0.26))
        .bg(color)
        .when(off, |tile| tile.opacity(0.55))
        .child(status_icon(
            entry.icon(),
            theme.space(side * 0.52),
            Some(gpui::white()),
        ))
}

/// The small version next to a name in running text.
pub(super) fn mini_tile(entry: &Entry, theme: &YeziTheme) -> AnyElement {
    let color = tone_color(entry.tone(), theme);
    icon_tile(entry.icon(), color, theme.space(18.), theme.space(12.))
}

pub(super) fn official(l: Locale, theme: &YeziTheme) -> gpui::Div {
    let color = theme.palette.text_secondary;
    h_flex()
        .debug_selector(|| "plugin-official".into())
        .flex_shrink_0()
        .gap_1()
        .text_size(theme.typography.sm)
        .font_weight(FONT_WEIGHT_MEDIUM)
        .text_color(color)
        .child(status_icon(
            YeziIcon::BadgeCheck,
            theme.space(14.),
            Some(color),
        ))
        .child(tr(l, "official"))
}

pub(super) fn warning(theme: &YeziTheme, text: String) -> gpui::Div {
    secondary(theme, text).text_color(theme.palette.status_warning)
}

pub(super) fn section(title: String, hint: Option<String>, theme: &YeziTheme) -> gpui::Div {
    let palette = &theme.palette;
    v_flex().w_full().min_w_0().gap(theme.space(10.)).child(
        h_flex()
            .items_baseline()
            .flex_wrap()
            .gap_2()
            .child(
                div()
                    .text_size(theme.typography.md)
                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                    .child(title),
            )
            .when_some(hint, |row, hint| {
                row.child(
                    div()
                        .text_size(theme.typography.sm)
                        .text_color(palette.text_tertiary)
                        .child(hint),
                )
            }),
    )
}

fn trust_footer(l: Locale, theme: &YeziTheme) -> gpui::Div {
    h_flex()
        .gap_2()
        .text_size(theme.typography.sm)
        .text_color(theme.palette.text_tertiary)
        .child(status_icon(YeziIcon::ShieldAlert, theme.space(14.), None))
        .child(div().flex_1().min_w_0().child(tr(l, "trust_footer")))
}

pub(super) fn nothing_found(l: Locale, theme: &YeziTheme) -> gpui::Div {
    secondary(theme, tr(l, "market_empty"))
        .w_full()
        .py(theme.space(40.))
        .text_center()
}

impl PluginPanel {
    pub(super) fn page_body(
        &mut self,
        s: &Snapshot,
        l: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        self.follow_detail(s, window, cx);
        let theme = YeziTheme::global(cx);
        let mut body = v_flex().w_full();
        let mut content = v_flex().w_full().gap(theme.space(16.));
        let detail = self.detail().map(str::to_owned);
        if detail.is_none() {
            let tools = (s.development && cfg!(debug_assertions)).then(|| {
                action(cx, "plugin-tools", tr(l, "tools"), |this, _| {
                    this.page = Page::Tools;
                })
                .ghost()
                .icon(YeziIcon::Code2)
                .disabled(self.busy)
            });
            body = body.child(PageHeader::new(tr(l, "title")).map(|header| match tools {
                Some(button) => header.actions(button),
                None => header,
            }));
        }
        if s.bundle_error {
            content = content.child(warning(theme, tr(l, "bundle_error")));
        }
        if s.storage_error {
            content = content.child(warning(theme, tr(l, "storage_error")));
        }
        if let Some((error, market)) = self.problem("") {
            content = content.child(confirmation::problem(error, market, l, theme));
        }
        if !s.market.downloads.is_empty() {
            content = content.child(self.transfers(s, l, cx));
        }
        body.child(match detail {
            Some(id) => content.child(self.overview(&id, s, l, cx)),
            None if matches!(self.page, Page::Tools) => content.child(self.tools_page(s, l, cx)),
            None => self.shelf_page(content, s, l, cx),
        })
    }

    fn tools_page(&self, s: &Snapshot, l: Locale, cx: &Context<Self>) -> gpui::Div {
        v_flex()
            .w_full()
            .items_start()
            .gap_3()
            .child(
                action(cx, "back", tr(l, "back"), |this, _| this.page = Page::List)
                    .ghost()
                    .icon(YeziIcon::ArrowLeft),
            )
            .child(self.tools(s, l, cx))
    }

    fn shelf_page(
        &self,
        content: gpui::Div,
        s: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let Some(library) = &self.library else {
            return content;
        };
        let content = content.child(self.toolbar(library, s, l, cx));
        let query = library.search.read(cx).value();
        let mut found = s.clone();
        let failed = library.shelf != Shelf::Builtin && found.search(&query).is_err();
        let shown = |ids: &[String], all: &[String]| -> Vec<String> {
            ids.iter().filter(|id| all.contains(id)).cloned().collect()
        };
        let failure = || warning(theme, tr(l, "market_search_error"));
        match library.shelf {
            Shelf::Builtin => {
                let (ai, features): (Vec<_>, Vec<_>) =
                    s.shelves.builtin.iter().cloned().partition(|id| {
                        entry(s, id)
                            .package
                            .is_some_and(|p| p.manifest.provides_chat())
                    });
                content
                    .child(secondary(theme, tr(l, "builtin_hint")))
                    .when(!features.is_empty(), |v| {
                        v.child(
                            section(tr(l, "group_features"), None, theme)
                                .child(self.rows(&features, s, l, cx)),
                        )
                    })
                    .when(!ai.is_empty(), |v| {
                        v.child(
                            section(tr(l, "group_ai"), Some(tr(l, "group_ai_hint")), theme)
                                .child(self.rows(&ai, s, l, cx)),
                        )
                    })
                    .child(self.runtime_panel(s, l, cx))
            }
            Shelf::Discover => {
                let open = s.market.state != MarketState::Unconfigured;
                let content = content.when(open, |v| v.child(self.market_status(s, l, cx)));
                if s.shelves.discover.is_empty() {
                    let title = if open {
                        "market_empty"
                    } else {
                        "market_closed"
                    };
                    return content.child(
                        EmptyState::new()
                            .icon(YeziIcon::Puzzle)
                            .title(tr(l, title))
                            .when(!open, |v| v.description(tr(l, "market_closed_hint")))
                            .action(self.install_button(false, l, cx)),
                    );
                }
                content
                    .child(if failed {
                        failure()
                    } else {
                        self.discovery(&found, library.filter, l, cx)
                    })
                    .child(trust_footer(l, theme))
            }
            Shelf::Installed => {
                if s.shelves.installed.is_empty() {
                    let next = if s.market.state == MarketState::Unconfigured {
                        self.install_button(true, l, cx)
                    } else {
                        ActionButton::new("go-discover", tr(l, "go_discover"))
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.show_shelf(Shelf::Discover, window, cx)
                            }))
                    };
                    return content
                        .child(
                            EmptyState::new()
                                .icon(YeziIcon::Puzzle)
                                .title(tr(l, "empty"))
                                .description(tr(l, "empty_hint"))
                                .action(next),
                        )
                        .child(self.runtime_panel(s, l, cx));
                }
                let ids = shown(&found.shelves.installed, &s.shelves.installed);
                content
                    .child(if failed {
                        failure()
                    } else if ids.is_empty() {
                        nothing_found(l, theme)
                    } else {
                        self.rows(&ids, s, l, cx)
                    })
                    .child(trust_footer(l, theme))
                    .child(self.runtime_panel(s, l, cx))
            }
        }
    }

    fn toolbar(&self, library: &Library, s: &Snapshot, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let dot = |ids: &[String]| {
            ids.iter()
                .any(|id| s.updates.contains(id))
                .then(|| SharedString::from(tr(l, "has_updates")))
        };
        let shelf = library.shelf;
        let tabs = SegmentedControl::new(
            "plugin-shelves",
            shelf,
            vec![
                SegmentedOption::new(Shelf::Builtin, tr(l, "builtin")).dot(dot(&s.shelves.builtin)),
                SegmentedOption::new(Shelf::Discover, tr(l, "discover")),
                SegmentedOption::new(Shelf::Installed, tr(l, "installed"))
                    .count(s.shelves.installed.len())
                    .dot(dot(&s.shelves.installed)),
            ],
            cx.listener(|this, shelf: &Shelf, window, cx| this.show_shelf(*shelf, window, cx)),
        )
        .size(SegmentedSize::Compact);
        let searchable = match shelf {
            Shelf::Builtin => false,
            Shelf::Discover => !s.shelves.discover.is_empty(),
            Shelf::Installed => !s.shelves.installed.is_empty(),
        };
        h_flex()
            .w_full()
            .flex_wrap()
            .justify_between()
            .gap_2()
            .child(tabs)
            .when(searchable, |row| {
                row.child(
                    h_flex()
                        .gap_2()
                        .child(self.search_bar(YeziTheme::global(cx)))
                        .child(self.install_button(false, l, cx)),
                )
            })
    }

    fn install_button(&self, primary: bool, l: Locale, cx: &Context<Self>) -> ActionButton {
        action(cx, "choose", tr(l, "preview"), |this, cx| {
            this.choose(false, cx)
        })
        .icon(YeziIcon::Plus)
        .disabled(self.busy)
        .map(|button| if primary { button.primary() } else { button })
    }

    fn rows(&self, ids: &[String], s: &Snapshot, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        v_flex()
            .w_full()
            .p(theme.space(4.))
            .rounded(theme.radii.xl)
            .bg(theme.palette.bg_card)
            .children(ids.iter().map(|id| self.row(id, s, l, cx)))
    }

    /// Whether focus returns to this plugin after its detail page closes.
    pub(super) fn opened_from(&self, id: &str) -> bool {
        self.origin.as_ref().is_some_and(|(at, _)| at == id)
    }

    fn row(&self, id: &str, s: &Snapshot, l: Locale, cx: &Context<Self>) -> Stateful<gpui::Div> {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let entry = entry(s, id);
        let name = entry.name(id, l).to_owned();
        let status = self.status(id, &entry, s, l, theme);
        let line = entry.upgrade().or_else(|| {
            if entry.builtin {
                return Some(entry.summary(l).to_owned());
            }
            let package = entry.package?;
            let places = places(package, l);
            let last = if places.is_empty() {
                source(l, package)
            } else {
                places.join(separator(l))
            };
            let version = format!("v{}", package.manifest.version);
            let parts = [package.manifest.publisher.clone(), version, last];
            Some(
                parts
                    .into_iter()
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · "),
            )
        });
        let target = id.to_owned();
        let selector = format!("plugin-open-{id}");
        let open = h_flex()
            .id("open")
            .debug_selector(move || selector)
            .flex_1()
            .min_w_0()
            .min_h(theme.space(54.))
            .pl(theme.space(12.))
            .py(theme.space(8.))
            .gap(theme.space(12.))
            .rounded(theme.radii.lg)
            .child(tile(&entry, false, !entry.enabled(), theme))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(theme.typography.md)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .child(name.clone()),
                    )
                    .when_some(line.filter(|_| status.is_none()), |v, line| {
                        v.child(
                            div()
                                .truncate()
                                .text_size(theme.typography.sm)
                                .text_color(palette.text_secondary)
                                .child(line),
                        )
                    }),
            )
            .when(entry.package.is_some(), |open| {
                open.cursor_pointer()
                    .card_focus(
                        palette.focus_ring,
                        t_args(l, "plugins.open_detail", &[("name", &name)]),
                    )
                    .when(self.opened_from(id), |v| v.track_focus(&self.command_focus))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_detail(target.clone(), window, cx)
                    }))
            })
            .reveal_on_focus();
        let default = entry
            .plugin
            .is_some_and(|p| p.settings.get("ai.default").is_some_and(|v| v == "true"));
        let connect = s.connect.clone().filter(|_| {
            entry.plugin.is_some_and(|p| {
                p.enabled && p.provider_missing && p.needs_configuration.is_empty()
            })
        });
        let settings = id.to_owned();
        let hover = palette.bg_card_hover;
        h_flex()
            .id(SharedString::from(format!("plugin-row-{id}")))
            .w_full()
            .gap(theme.space(12.))
            .pr(theme.space(12.))
            .rounded(theme.radii.lg)
            .hover(move |row| row.bg(hover))
            .child(open)
            .when_some(status, |row, status| {
                row.child(
                    div()
                        .min_w_0()
                        .text_size(theme.typography.sm)
                        .text_color(palette.text_secondary)
                        .child(status),
                )
            })
            .when(default, |row| {
                row.child(StatusTag::new(tr(l, "default_tag")))
            })
            .when_some(connect, |row, provider| {
                row.child(self.connect_button(id, provider, l, cx))
            })
            .children(self.update_button(id, &entry, s, l, cx))
            .when(entry.plugin.is_some_and(|p| !p.purge_pending), |row| {
                let key = format!("plugin-settings-{id}");
                row.child(
                    ActionButton::icon_only(
                        SharedString::from(key),
                        YeziIcon::Settings2,
                        format!("{} · {name}", tr(l, "settings")),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_detail(settings.clone(), window, cx)
                    })),
                )
            })
            .children(self.switch(id, &entry, s, l, cx))
    }

    pub(super) fn connect_button(
        &self,
        id: &str,
        provider: String,
        l: Locale,
        cx: &Context<Self>,
    ) -> ActionButton {
        ActionButton::new(
            SharedString::from(format!("plugin-connect-{id}")),
            tr(l, "connect"),
        )
        .on_click(
            cx.listener(move |this, _, window, cx| this.open_detail(provider.clone(), window, cx)),
        )
    }

    /// What stands in the way of using the plugin, or a finished download.
    pub(super) fn status(
        &self,
        id: &str,
        entry: &Entry,
        s: &Snapshot,
        l: Locale,
        theme: &YeziTheme,
    ) -> Option<AnyElement> {
        let warn = |text: String| {
            warning(theme, text)
                .text_size(theme.typography.sm)
                .into_any_element()
        };
        if let Some((error, market)) = self.problem(id) {
            return Some(confirmation::problem(error, market, l, theme).into_any_element());
        }
        if let Some(restriction) = s.market.installed.get(id) {
            return Some(market::restriction(restriction.reason, l, theme).into_any_element());
        }
        if let Some(p) = entry.plugin {
            if let Some(reason) = &p.paused {
                return Some(
                    warning(theme, management::pause_message(l, reason))
                        .debug_selector(|| "plugin-paused".into())
                        .text_size(theme.typography.sm)
                        .into_any_element(),
                );
            }
            if p.enabled && !p.needs_configuration.is_empty() {
                return Some(warn(tr(l, "needs_setup")));
            }
            if p.enabled && p.provider_missing {
                return Some(warn(tr(l, "provider_missing")));
            }
        }
        if let Some(offer) = entry.offer {
            if self.ready(id, &offer.package.digest, s).is_some() {
                return Some(tr(l, "download_ready").into_any_element());
            }
        }
        if let Some(notice) = entry.notice.filter(|_| entry.plugin.is_none()) {
            return Some(market::restriction(notice.reason, l, theme).into_any_element());
        }
        entry
            .offer
            .is_some_and(|o| o.action == OfferAction::Conflict)
            .then(|| warn(tr(l, "conflict")))
    }

    pub(super) fn update_button(
        &self,
        id: &str,
        entry: &Entry,
        s: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> Option<ActionButton> {
        entry.plugin?;
        let offer = entry.offer.filter(|o| o.action == OfferAction::Update)?;
        Some(self.offer_button(id, offer, s, l, cx))
    }

    /// Downloads a market version, or reads the package that came with the app.
    pub(super) fn offer_button(
        &self,
        id: &str,
        offer: &Offer,
        s: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> ActionButton {
        let m = &offer.package.manifest;
        let label = tr(
            l,
            if offer.action == OfferAction::Update {
                "update"
            } else {
                "install"
            },
        );
        let remote = offer.package.source == Source::Market;
        let prefix = if remote { "market" } else { "bundled" };
        let (target, digest) = (id.to_owned(), offer.package.digest.clone());
        action(
            cx,
            SharedString::from(format!("{prefix}-{id}")),
            label.clone(),
            move |this, cx| {
                if remote {
                    this.download(target.clone(), digest.clone(), cx);
                } else {
                    this.submit(
                        Action::Bundled {
                            name: target.clone(),
                        },
                        cx,
                    );
                }
            },
        )
        .accessibility_label(format!("{label} · {}", localized(l, &m.name, &m.name_en)))
        .disabled(self.busy || self.transferring(id, s))
    }

    /// The switch, or what has to happen before the plugin can be switched on again.
    pub(super) fn switch(
        &self,
        id: &str,
        entry: &Entry,
        s: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        entry.package?;
        let target = id.to_owned();
        if entry.plugin.is_some_and(|p| p.purge_pending) {
            return Some(
                action(cx, "retry-purge", tr(l, "retry_purge"), move |this, cx| {
                    this.submit(
                        Action::Remove {
                            id: target.clone(),
                            purge: true,
                        },
                        cx,
                    )
                })
                .disabled(self.busy)
                .into_any_element(),
            );
        }
        if s.market.installed.get(id).is_some_and(|r| r.blocked) {
            return None;
        }
        if entry.plugin.is_some_and(|p| p.paused.is_some()) {
            return Some(
                action(cx, "resume", tr(l, "resume"), move |this, cx| {
                    this.submit(
                        Action::Enable {
                            id: target.clone(),
                            enabled: true,
                        },
                        cx,
                    )
                })
                .disabled(self.busy)
                .into_any_element(),
            );
        }
        let offered = entry.builtin
            && entry
                .offer
                .is_some_and(|o| o.action == OfferAction::Install);
        if entry.plugin.is_none() && !offered {
            return None;
        }
        Some(
            settings_switch(
                "plugin-switch",
                entry.name(id, l).to_owned(),
                entry.enabled(),
                self.busy,
                YeziTheme::global(cx),
                cx.listener(move |this, enabled: &bool, _, cx| {
                    this.submit(
                        Action::Enable {
                            id: target.clone(),
                            enabled: *enabled,
                        },
                        cx,
                    )
                }),
            )
            .into_any_element(),
        )
    }
}
