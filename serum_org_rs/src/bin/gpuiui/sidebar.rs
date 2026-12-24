//! 左侧厂牌筛选栏（基于 gpui-kit 组件：Input / ButtonGroup / Checkbox / Scrollbar）

use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonGroup, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::Input,
    scroll::Scrollbar,
    tag::Tag,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use serum_org::state::{Act, MODES};
use serum_org::types::{human, truncate};

use crate::app::{BrandRowData, SerumApp};

const BRAND_ROW_H: f32 = 30.;

pub fn render_sidebar(app: &SerumApp, cx: &mut Context<SerumApp>) -> impl IntoElement {
    let this = cx.entity();
    let q = app.brand_search.read(cx).value().to_lowercase();
    let brands: Vec<BrandRowData> = app
        .model
        .brands
        .iter()
        .filter(|(b, _, _)| q.is_empty() || b.to_lowercase().contains(&q))
        .map(|(b, n, sz)| BrandRowData {
            name: b.clone(),
            count: *n,
            size: *sz,
        })
        .collect();

    let sel_count = app.model.brand_filter.len();
    let total_brands = app.model.brands.len();
    let hint_text = if sel_count == 0 {
        "未选 = 显示全部厂牌".to_string()
    } else {
        format!("已筛选 {} / {} 家厂牌", sel_count, total_brands)
    };

    let all_names: Vec<String> = app.model.brands.iter().map(|(b, _, _)| b.clone()).collect();
    let all_names_inv = all_names.clone();

    let header = h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(cx.theme().foreground)
                        .child("厂牌"),
                )
                .child(Tag::secondary().xsmall().child(format!("{}", total_brands))),
        )
        .child(
            ButtonGroup::new("brand-ops")
                .xsmall()
                .child(Button::new("brand-all").label("全选").on_click({
                    let t = this.clone();
                    let names = all_names.clone();
                    move |_, _, cx| {
                        t.update(cx, |app, cx| {
                            for n in &names {
                                app.model.brand_filter.insert(n.clone());
                            }
                            app.model.view_dirty = true;
                            cx.notify();
                        });
                    }
                }))
                .child(Button::new("brand-inv").label("反选").on_click({
                    let t = this.clone();
                    let names = all_names_inv.clone();
                    move |_, _, cx| {
                        t.update(cx, |app, cx| {
                            for n in &names {
                                if !app.model.brand_filter.remove(n) {
                                    app.model.brand_filter.insert(n.clone());
                                }
                            }
                            app.model.view_dirty = true;
                            cx.notify();
                        });
                    }
                }))
                .child(Button::new("brand-clr").label("清空").on_click({
                    let t = this.clone();
                    move |_, window, cx| {
                        t.update(cx, |app, cx| {
                            app.apply_acts(vec![Act::ClearBrands], window, cx);
                            cx.notify();
                        });
                    }
                })),
        );

    let search = Input::new(&app.brand_search)
        .small()
        .cleanable(true)
        .prefix(
            Icon::new(IconName::Search)
                .small()
                .text_color(cx.theme().muted_foreground),
        );

    let list_len = brands.len();
    let this_list = this.clone();
    let brand_list = uniform_list("brand-list", list_len, move |range, _w, cx| {
        let t = this_list.clone();
        let theme = cx.theme().clone();
        range
            .map(|i| {
                let row = &brands[i];
                let name = row.name.clone();
                let count = row.count;
                let size_str = human(row.size);
                let checked = t.read(cx).model.brand_filter.contains(&name);
                let t_click = t.clone();
                let name_click = name.clone();

                h_flex()
                    .id(ElementId::Name(format!("brand-{}-{}", i, name).into()))
                    .w_full()
                    .h(px(BRAND_ROW_H))
                    .px_2()
                    .gap_2()
                    .items_center()
                    .rounded(theme.radius)
                    .when(checked, |d| d.bg(theme.accent))
                    .hover(|s| s.bg(theme.list_hover))
                    .on_click(move |_, _, cx| {
                        t_click.update(cx, |app, cx| {
                            if app.model.brand_filter.contains(&name_click) {
                                app.model.brand_filter.remove(&name_click);
                            } else {
                                app.model.brand_filter.insert(name_click.clone());
                            }
                            app.model.view_dirty = true;
                            cx.notify();
                        });
                    })
                    .child(
                        Checkbox::new(ElementId::Name(format!("cb-brand-{}", i).into()))
                            .small()
                            .checked(checked),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_xs()
                            .font_weight(if checked {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(theme.foreground)
                            .child(name),
                    )
                    .child(
                        div()
                            .w(px(44.))
                            .flex_shrink_0()
                            .text_right()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.primary)
                            .child(format!("{}", count)),
                    )
                    .child(
                        div()
                            .w(px(62.))
                            .flex_shrink_0()
                            .text_right()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(size_str),
                    )
            })
            .collect()
    })
    .track_scroll(&app.brand_scroll)
    .size_full();

    let mode_label = MODES
        .iter()
        .find(|(v, _, _)| *v == app.model.mode)
        .map(|(_, l, _)| *l)
        .unwrap_or("—");

    let footer = Button::new("sidebar-settings-shortcut")
        .ghost()
        .small()
        .w_full()
        .icon(IconName::Settings)
        .label(format!("{} · {}", mode_label, truncate(&app.model.out, 24)))
        .on_click({
            let t = this.clone();
            move |_, window, cx| {
                t.update(cx, |app, cx| {
                    app.open_settings_sheet(window, cx);
                });
            }
        });

    v_flex()
        .size_full()
        .p_3()
        .gap_2()
        .bg(cx.theme().sidebar)
        .child(header)
        .child(search)
        .child(
            div()
                .text_xs()
                .text_color(if sel_count == 0 {
                    cx.theme().muted_foreground
                } else {
                    cx.theme().warning
                })
                .child(hint_text),
        )
        .child(div().w_full().h(px(1.)).bg(cx.theme().border))
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(brand_list)
                .child(Scrollbar::vertical(&app.brand_scroll)),
        )
        .child(div().w_full().h(px(1.)).bg(cx.theme().border))
        .child(footer)
}
