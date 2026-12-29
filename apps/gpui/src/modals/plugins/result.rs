use super::*;
use serde::Deserialize;

#[derive(Clone, Deserialize)]
#[serde(from = "WireChoice")]
pub(super) struct Choice {
    pub(super) value: String,
    label: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum WireChoice {
    Legacy(String),
    Named { value: String, label: String },
}

impl From<WireChoice> for Choice {
    fn from(value: WireChoice) -> Self {
        match value {
            WireChoice::Legacy(v) => Self::plain(&v),
            WireChoice::Named { value, label } => Self { value, label },
        }
    }
}

impl Choice {
    pub(super) fn plain(v: &str) -> Self {
        Self {
            value: v.into(),
            label: v.into(),
        }
    }
    pub(super) fn display(&self) -> String {
        if self.value == self.label {
            self.label.clone()
        } else {
            format!("{} · {}", self.label, self.value)
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum Output {
    #[serde(alias = "markdown")]
    Text { content: String },
    Table {
        columns: Vec<Column>,
        rows: Vec<Row>,
    },
}
#[derive(Deserialize)]
pub(super) struct Column {
    key: String,
    title: String,
}
#[derive(Deserialize)]
pub(super) struct Row {
    name: String,
    cells: BTreeMap<String, Option<String>>,
}

impl Row {
    fn value<'a>(&'a self, column: &Column, locale: Locale) -> &'a str {
        self.cells
            .get(&column.key)
            .and_then(Option::as_deref)
            .unwrap_or_else(|| t(locale, "plugins.no_data"))
    }
}

fn tsv_cell(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains(['"', '\t', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\"")).into()
    } else {
        text.into()
    }
}

impl Output {
    pub(super) fn copy_text(&self, l: Locale) -> String {
        match self {
            Self::Text { content } => content.clone(),
            Self::Table { columns, rows } => {
                let header = std::iter::once(t(l, "plugins.application"))
                    .chain(columns.iter().map(|c| c.title.as_str()))
                    .map(tsv_cell)
                    .collect::<Vec<_>>()
                    .join("\t");
                let data = rows.iter().map(|row| {
                    std::iter::once(row.name.as_str())
                        .chain(columns.iter().map(|c| row.value(c, l)))
                        .map(tsv_cell)
                        .collect::<Vec<_>>()
                        .join("\t")
                });
                std::iter::once(header)
                    .chain(data)
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
    }
    pub(super) fn body(
        &self,
        l: Locale,
        receipt: Option<&catalog::Receipt>,
        cx: &Context<PluginDialog>,
    ) -> gpui::Div {
        let detail = |i: usize, name: &str| {
            let button = ActionButton::new(
                SharedString::from(format!("catalog-detail-{i}")),
                t(l, "plugins.catalog_details"),
            )
            .accessibility_label(format!("{} · {name}", t(l, "plugins.catalog_details")))
            .trailing_icon(crate::assets::YeziIcon::ChevronRight)
            .ghost()
            .on_click(cx.listener(move |d, _, _, cx| d.inspect(Some(i), cx)));
            h_flex()
                .min_w_0()
                .w_full()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .whitespace_normal()
                        .font_weight(crate::theme::FONT_WEIGHT_SEMIBOLD)
                        .child(name.to_owned()),
                )
                .child(button)
        };
        let mut body = v_flex().min_w_0().gap_2();
        match self {
            Self::Text { content } => {
                body.child(selectable_text("output", content))
                    .when_some(receipt, |body, r| {
                        body.child(
                            v_flex().w_full().gap_1().children(
                                r.rows
                                    .iter()
                                    .enumerate()
                                    .map(|(i, row)| detail(i, &row.name)),
                            ),
                        )
                    })
            }
            Self::Table { columns, rows } => {
                let theme = YeziTheme::global(cx);
                for (i, row) in rows.iter().enumerate() {
                    let mut card = v_flex()
                        .min_w_0()
                        .gap_1()
                        .bg(theme.palette.bg_fill_control)
                        .p_3()
                        .rounded(theme.radii.lg)
                        .child(if receipt.is_some() {
                            detail(i, &row.name).into_any_element()
                        } else {
                            div()
                                .font_weight(crate::theme::FONT_WEIGHT_SEMIBOLD)
                                .child(row.name.clone())
                                .into_any_element()
                        });
                    for col in columns {
                        card = card.child(
                            h_flex()
                                .gap_3()
                                .items_start()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(theme.palette.text_secondary)
                                        .child(col.title.clone()),
                                )
                                .child(
                                    div().flex_1().min_w_0().child(row.value(col, l).to_owned()),
                                ),
                        );
                    }
                    body = body.child(card.id(("result-row", i)));
                }
                body
            }
        }
    }
}
