use super::management::{glyph, secondary};
use super::*;
use crate::{
    components::{status_icon, SegmentedControl, SegmentedOption, SegmentedSize},
    i18n::t_args,
    theme::FONT_WEIGHT_SEMIBOLD,
};
use yezi_core::services::plugins::{Offer, OfferAction, OfferIcon};

fn icon(item: &Offer) -> YeziIcon {
    match item.icon {
        OfferIcon::Languages => YeziIcon::Languages,
        OfferIcon::List => YeziIcon::List,
        OfferIcon::Package => YeziIcon::Package,
    }
}

pub(super) fn for_package<'a>(s: &'a Snapshot, id: &str, p: &Package) -> Option<&'a Offer> {
    s.discovery.iter().find(|o| {
        o.package.manifest.id == id
            && (o.package.source == p.source
                || o.action == OfferAction::Update
                || o.action == OfferAction::Installed)
    })
}
pub(super) fn installed_icon(s: &Snapshot, id: &str, p: &Package) -> YeziIcon {
    for_package(s, id, p).map(icon).unwrap_or(YeziIcon::Package)
}

fn notes(item: &Offer, l: Locale) -> String {
    let m = &item.package.manifest;
    let mut lines = m.permissions.network.clone();
    for service in &m.permissions.services {
        let mut name = service.service.clone();
        if let Some(initial) = name.get_mut(..1) {
            initial.make_ascii_uppercase();
        }
        lines.push(t_args(l, "plugins.uses_service", &[("service", &name)]))
    }
    match (m.forwarding, m.paid) {
        (true, true) => lines.push(tr(l, "cost_notice")),
        (true, false) => lines.push(tr(l, "forward")),
        (false, true) => lines.push(tr(l, "paid")),
        _ => (),
    }
    lines.join("  ·  ")
}

pub(super) fn preview_button(item: &Offer, l: Locale, cx: &Context<PluginDialog>) -> ActionButton {
    let m = &item.package.manifest;
    let id = m.id.clone();
    let (label, icon) = if item.action == OfferAction::Install {
        ("install", YeziIcon::Download)
    } else {
        ("update", YeziIcon::RefreshCw)
    };
    let remote = item.package.source == Source::Market;
    let digest = item.package.digest.clone();
    let prefix = if remote { "market" } else { "bundled" };
    let text = tr(l, label);
    let name = format!("{text} · {}", localized(l, &m.name, &m.name_en));
    action(
        cx,
        SharedString::from(format!("{prefix}-{id}")),
        text,
        move |this, cx| {
            let action = if remote {
                Action::Download {
                    id: id.clone(),
                    digest: digest.clone(),
                    request: request_id(),
                }
            } else {
                Action::Bundled { name: id.clone() }
            };
            this.submit(action, cx);
        },
    )
    .icon(icon)
    .accessibility_label(name)
    .in_dialog()
}

impl PluginDialog {
    pub(super) fn shelves(
        &self,
        listed: Option<&Snapshot>,
        has_updates: bool,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let mut installed = SegmentedOption::new(Shelf::Installed, tr(l, "installed"));
        let mut updates = SegmentedOption::new(Shelf::Updates, tr(l, "market_updates"));
        if let Some(s) = listed {
            installed = installed.count(s.plugins.len());
            updates = updates.count(market::updates(s));
        }
        let mut options = vec![
            SegmentedOption::new(Shelf::Discover, tr(l, "discover")),
            installed,
        ];
        if has_updates {
            options.push(updates);
        }
        let active = if self.shelf == Shelf::Updates && !has_updates {
            Shelf::Installed
        } else {
            self.shelf
        };
        let tabs = SegmentedControl::new(
            "plugin-shelves",
            active,
            options,
            cx.listener(|this, shelf: &Shelf, _, cx| {
                this.shelf = *shelf;
                this.guide_setup = None;
                this.error = None;
                cx.notify();
            }),
        )
        .size(SegmentedSize::Compact);
        h_flex()
            .w_full()
            .flex_wrap()
            .justify_between()
            .gap_2()
            .child(tabs)
            .child(
                action(cx, "choose", tr(l, "preview"), |this, cx| {
                    this.choose(false, cx)
                })
                .icon(YeziIcon::Plus),
            )
    }

    pub(super) fn offer_card(
        &self,
        s: &Snapshot,
        item: &Offer,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let m = &item.package.manifest;
        let id = m.id.clone();
        let name = localized(l, &m.name, &m.name_en).to_owned();
        let note = notes(item, l);
        let publication = s.market.publications.get(&id);
        let warning = s.market.notices.get(&id);
        let official =
            item.package.source == Source::Bundled || publication.is_some_and(|r| r.official);
        let version = if let Some(current) = s
            .plugins
            .get(&id)
            .filter(|_| item.action == OfferAction::Update)
        {
            format!("v{} → v{}", current.package.manifest.version, m.version)
        } else {
            format!("v{}", m.version)
        };
        let heading = h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                div()
                    .min_w_0()
                    .text_size(theme.typography.lg)
                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                    .child(name.clone()),
            )
            .when(official, |h| {
                h.child(
                    h_flex()
                        .gap_1()
                        .debug_selector(|| "plugin-official".into())
                        .text_color(palette.text_secondary)
                        .child(status_icon(
                            YeziIcon::BadgeCheck,
                            theme.space(14.),
                            Some(palette.text_secondary),
                        ))
                        .child(
                            div()
                                .text_size(theme.typography.sm)
                                .child(tr(l, "official")),
                        ),
                )
            })
            .child(secondary(theme, version).text_size(theme.typography.sm));
        let content = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(heading)
            .child(secondary(
                theme,
                localized(l, &item.summary, &item.summary_en).to_owned(),
            ))
            .when_some(publication, |v, r| {
                v.child(
                    secondary(
                        theme,
                        market::compatibility(
                            Some(&m.publisher),
                            m.api,
                            Some(&r.target),
                            Some(&r.app),
                            l,
                        ),
                    )
                    .text_size(theme.typography.sm),
                )
            });
        let mut row = h_flex()
            .gap_3()
            .w_full()
            .child(
                glyph(icon(item), false, theme)
                    .size(theme.space(44.))
                    .bg(palette.bg_card),
            )
            .child(content);
        row = match item.action {
            OfferAction::Install | OfferAction::Update => row.child(preview_button(item, l, cx)),
            OfferAction::Conflict => row.when(warning.is_none(), |row| {
                row.child(secondary(theme, tr(l, "conflict")))
            }),
            OfferAction::Installed => row.child(
                ActionButton::new(
                    SharedString::from(format!("offer-settings-{id}")),
                    tr(l, "installed"),
                )
                .icon(YeziIcon::Check)
                .trailing_icon(YeziIcon::ChevronRight)
                .ghost()
                .accessibility_label(format!("{} · {name}", tr(l, "manage")))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.edit(id.clone(), window, cx)),
                ),
            ),
        };
        v_flex()
            .w_full()
            .p(theme.space(16.))
            .bg(palette.bg_fill_control)
            .rounded(theme.radii.lg)
            .gap_3()
            .child(row)
            .when_some(publication, |card, r| {
                card.child(
                    secondary(theme, format!("{} · {}", tr(l, "market_review"), r.notes))
                        .text_size(theme.typography.sm),
                )
            })
            .when_some(warning, |card, n| {
                card.child(market::requirements(n, true, l, theme))
            })
            .when(!note.is_empty(), |card| {
                card.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .border_t_1()
                        .border_color(palette.border_subtle)
                        .pt_2()
                        .child(status_icon(
                            YeziIcon::Link2,
                            theme.space(14.),
                            Some(palette.text_secondary),
                        ))
                        .child(
                            secondary(theme, note)
                                .flex_1()
                                .min_w_0()
                                .text_size(theme.typography.sm),
                        )
                        .when(publication.is_none(), |line| {
                            line.child(
                                secondary(theme, format!("{} · API v{}", m.publisher, m.api))
                                    .text_size(theme.typography.sm),
                            )
                        }),
                )
            })
    }
}
