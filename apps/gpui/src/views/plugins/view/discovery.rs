//! Market plugins as cards. The core decides which IDs are here; this only filters by purpose.
use super::management::secondary;
use super::page::{entry, nothing_found, official, tile, warning};
use super::*;
use crate::{
    components::{
        app_card::CardFocus as _, status_icon, CardGrid, RevealOnFocus as _, SegmentedControl,
        SegmentedOption, SegmentedSize, StatusTag,
    },
    i18n::t_args,
    theme::FONT_WEIGHT_SEMIBOLD,
};
use library::Filter;
use yezi_core::{config::CardSize, services::plugins::OfferAction};

const FILTERS: [(Filter, &str); 5] = [
    (Filter::All, "filter_all"),
    (Filter::Readme, "readme"),
    (Filter::Changelog, "changelog"),
    (Filter::Compare, "filter_compare"),
    (Filter::Ai, "group_ai"),
];

fn uses(s: &Snapshot, id: &str, filter: Filter) -> bool {
    let place = match filter {
        Filter::All => return true,
        Filter::Readme => "readme",
        Filter::Changelog => "changelog",
        Filter::Compare => "app_detail",
        Filter::Ai => "",
    };
    entry(s, id).offer.is_some_and(|o| {
        let m = &o.package.manifest;
        if filter == Filter::Ai {
            m.provides_chat()
        } else {
            m.commands.iter().any(|c| command_page(c) == place)
        }
    })
}

impl PluginPanel {
    /// `s` is the searched snapshot, which keeps every ID on the tab the core gave it.
    pub(super) fn discovery(
        &self,
        s: &Snapshot,
        filter: Filter,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let matching = |filter| {
            s.shelves
                .discover
                .iter()
                .filter(move |id| uses(s, id, filter))
        };
        let filters = SegmentedControl::new(
            "plugin-filters",
            filter,
            FILTERS
                .iter()
                .map(|(value, key)| {
                    SegmentedOption::new(*value, tr(l, key)).count(matching(*value).count())
                })
                .collect(),
            cx.listener(|this, filter: &Filter, _, cx| {
                if let Some(library) = &mut this.library {
                    library.filter = *filter;
                }
                cx.notify();
            }),
        )
        .size(SegmentedSize::Compact);
        let cards: Vec<_> = matching(filter)
            .filter_map(|id| self.card(id, s, l, cx))
            .collect();
        v_flex()
            .w_full()
            .gap(theme.space(16.))
            .child(
                h_flex()
                    .id("plugin-filter-scroll")
                    .w_full()
                    .overflow_x_scroll()
                    .child(filters),
            )
            .child(if cards.is_empty() {
                nothing_found(l, theme).into_any_element()
            } else {
                CardGrid::new("plugin-discovery", cards, CardSize::Wide).into_any_element()
            })
    }

    fn card(
        &self,
        id: &str,
        s: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let entry = entry(s, id);
        let name = entry.name(id, l).to_owned();
        let small = |text: String| secondary(theme, text).text_size(theme.typography.sm);
        let title = div()
            .min_w_0()
            .truncate()
            .text_size(theme.typography.md)
            .font_weight(FONT_WEIGHT_SEMIBOLD)
            .child(name.clone());
        let card = h_flex()
            .id(SharedString::from(format!("plugin-card-{id}")))
            .debug_selector({
                let selector = format!("plugin-card-{id}");
                move || selector
            })
            .w_full()
            .h_full()
            .items_start()
            .gap(theme.space(12.))
            .px(theme.space(16.))
            .py(theme.space(14.))
            .rounded(theme.radii.xl)
            .bg(palette.bg_card)
            .child(tile(&entry, false, entry.offer.is_none(), theme));
        let Some(offer) = entry.offer else {
            let notice = entry.notice?;
            let byline = [notice.publisher.clone(), format!("v{}", notice.version)];
            return Some(
                card.child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .debug_selector(|| "market-blocked".into())
                        .child(title)
                        .child(small(join(byline)))
                        .child(market::requirements(notice, false, l, theme)),
                )
                .into_any_element(),
            );
        };
        let m = &offer.package.manifest;
        let version = match entry.plugin {
            Some(p) if offer.action == OfferAction::Update => {
                format!("v{} → v{}", p.package.manifest.version, m.version)
            }
            _ => format!("v{}", m.version),
        };
        let mut tags = page::places(&offer.package, l);
        for (shown, key) in [
            (m.provides_chat(), "group_ai"),
            (m.uses_chat(), "needs_ai"),
            (m.paid, "paid"),
        ] {
            if shown {
                tags.push(tr(l, key));
            }
        }
        let control = match offer.action {
            OfferAction::Install | OfferAction::Update => {
                Some(self.offer_button(id, offer, s, l, cx).into_any_element())
            }
            OfferAction::Installed => Some(
                h_flex()
                    .debug_selector({
                        let selector = format!("plugin-installed-{id}");
                        move || selector
                    })
                    .flex_shrink_0()
                    .gap_1()
                    .h(theme.control(28.))
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_secondary)
                    .child(status_icon(YeziIcon::Check, theme.space(13.), None))
                    .child(tr(l, "installed"))
                    .into_any_element(),
            ),
            OfferAction::Conflict => entry
                .notice
                .is_none()
                .then(|| warning(theme, tr(l, "conflict")).into_any_element()),
        };
        let note = if let Some((error, market)) = self.problem(id) {
            Some(confirmation::problem(error, market, l, theme))
        } else if self.ready(id, &offer.package.digest, s).is_some() {
            Some(small(tr(l, "download_ready")))
        } else {
            entry
                .notice
                .map(|notice| market::requirements(notice, true, l, theme))
        };
        let hover = palette.bg_card_hover;
        let target = id.to_owned();
        Some(
            card.cursor_pointer()
                .hover(move |card| card.bg(hover))
                .card_focus(
                    palette.focus_ring,
                    t_args(l, "plugins.open_detail", &[("name", &name)]),
                )
                .when(self.opened_from(id), |v| v.track_focus(&self.command_focus))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_detail(target.clone(), window, cx)
                }))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            h_flex()
                                .items_start()
                                .gap_2()
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            h_flex()
                                                .gap(theme.space(6.))
                                                .child(title)
                                                .when(s.official.iter().any(|v| v == id), |row| {
                                                    row.child(official(l, theme))
                                                }),
                                        )
                                        .child(
                                            small(join([m.publisher.clone(), version])).truncate(),
                                        ),
                                )
                                .when_some(control, |row, control| {
                                    // The button acts on its own. Its click must not open the card.
                                    row.child(
                                        div()
                                            .flex_shrink_0()
                                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation()
                                            })
                                            .child(control),
                                    )
                                }),
                        )
                        .child(small(entry.summary(l).to_owned()).line_clamp(2))
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap(theme.space(6.))
                                .mt_1()
                                .children(tags.into_iter().map(StatusTag::new)),
                        )
                        .children(note),
                )
                .reveal_on_focus()
                .into_any_element(),
        )
    }
}

fn join(parts: [String; 2]) -> String {
    parts
        .into_iter()
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}
