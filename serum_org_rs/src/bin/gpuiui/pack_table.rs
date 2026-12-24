//! 主工作区包表格（类型药丸筛选 · 搜索 · 可排序虚拟列表 · 右键 ContextMenu · 空状态引导）

use gpui_kit::component::{
    ActiveTheme as _, ColorName, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    menu::{ContextMenuExt as _, PopupMenuItem},
    scroll::Scrollbar,
    tag::Tag,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use serum_org::state::{Act, SortCol};
use serum_org::types::{Kind, human};

use crate::app::SerumApp;

const ROW_H: f32 = 30.;
const HEADER_H: f32 = 32.;

pub fn render_pack_table(app: &SerumApp, cx: &mut Context<SerumApp>) -> impl IntoElement {
    let this = cx.entity();
    let theme = cx.theme().clone();
    let s = app.model.summary;

    // 1. 类型药丸筛选栏 + 搜索框
    let pills = [
        (0usize, "全部", s.total_presets),
        (1usize, "Serum 1", s.s1_count),
        (2usize, "Serum 2", s.s2_count),
        (3usize, "Sylenth1", s.syl_count),
        (4usize, "其他", s.other_count),
    ];

    let mut kind_pills = h_flex().items_center().gap_1();
    for (idx, label, count) in pills {
        if idx == 4 && !app.model.include_other && app.model.kind_filter != 4 {
            continue;
        }
        let active = app.model.kind_filter == idx;
        let t = this.clone();
        let text = if count > 0 || idx == 0 {
            format!("{} {}", label, count)
        } else {
            label.to_string()
        };
        let mut btn = Button::new(ElementId::Name(format!("kind-pill-{}", idx).into()))
            .xsmall()
            .label(text)
            .on_click(move |_, _, cx| {
                t.update(cx, |app, cx| {
                    app.model.kind_filter = idx;
                    if idx == 4 && !app.model.include_other {
                        app.model.set_include_other(true);
                    }
                    app.model.view_dirty = true;
                    cx.notify();
                });
            });
        btn = if active {
            btn.primary()
        } else {
            btn.ghost()
        };
        kind_pills = kind_pills.child(btn);
    }

    let search = Input::new(&app.pack_search)
        .small()
        .w(px(240.))
        .cleanable(true)
        .prefix(
            Icon::new(IconName::Search)
                .small()
                .text_color(theme.muted_foreground),
        );

    let filter_bar = h_flex()
        .w_full()
        .px_3()
        .py_2()
        .gap_3()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(theme.border)
        .bg(theme.background)
        .child(
            h_flex()
                .items_center()
                .gap_3()
                .child(kind_pills)
                .child(search),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!(
                    "{} 个包 · {} 预设 · {}",
                    s.vis_packs,
                    s.vis_presets,
                    human(s.vis_size)
                )),
        );

    // 2. 可排序表头（包名列采用 flex_1 自适应剩余宽度，不再截断）
    let header = {
        let sort_col = app.model.sort_col;
        let sort_desc = app.model.sort_desc;
        let make_col = |id: &'static str, title: &'static str, col: SortCol, width: Option<f32>, right: bool| {
            let active = sort_col == col;
            let t = this.clone();
            let mut el = h_flex()
                .id(id)
                .h_full()
                .px_2()
                .gap_1()
                .items_center()
                .cursor_pointer()
                .hover(|st| st.bg(theme.list_hover))
                .on_click(move |_, _, cx| {
                    t.update(cx, |app, cx| {
                        app.model.toggle_sort(col);
                        cx.notify();
                    });
                });
            el = match width {
                Some(w) => el.w(px(w)).flex_shrink_0(),
                None => el.flex_1().min_w(px(180.)),
            };
            if right {
                el = el.justify_end();
            }
            el.child(
                div()
                    .text_xs()
                    .font_weight(if active {
                        FontWeight::BOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active {
                        theme.foreground
                    } else {
                        theme.muted_foreground
                    })
                    .child(title),
            )
            .when(active, |d| {
                d.child(
                    Icon::new(if sort_desc {
                        IconName::SortDescending
                    } else {
                        IconName::SortAscending
                    })
                    .xsmall()
                    .text_color(theme.primary),
                )
            })
        };

        h_flex()
            .w_full()
            .h(px(HEADER_H))
            .px_2()
            .items_center()
            .bg(theme.table_head)
            .border_b_1()
            .border_color(theme.border)
            .child(make_col("sort-kind", "类型", SortCol::Kind, Some(72.), false))
            .child(make_col("sort-brand", "厂牌", SortCol::Brand, Some(180.), false))
            .child(make_col("sort-pack", "包名", SortCol::Pack, None, false))
            .child(make_col("sort-count", "预设", SortCol::Count, Some(80.), true))
            .child(make_col("sort-size", "大小", SortCol::Size, Some(96.), true))
    };

    // 3. 虚拟表格或空状态
    let rows = app.model.view.clone();
    let body: AnyElement = if rows.is_empty() {
        let is_empty_lib = app.model.recs.is_empty();
        let t_action = this.clone();
        div()
            .flex_1()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                v_flex()
                    .items_center()
                    .gap_3()
                    .max_w(px(420.))
                    .p_6()
                    .child(
                        div()
                            .p_3()
                            .rounded_full()
                            .bg(theme.secondary)
                            .child(
                                Icon::new(if is_empty_lib {
                                    IconName::Inbox
                                } else {
                                    IconName::Search
                                })
                                .large()
                                .text_color(theme.muted_foreground),
                            ),
                    )
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(if is_empty_lib {
                                "尚未扫描音色库"
                            } else {
                                "当前筛选条件下没有匹配的包"
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_center()
                            .text_color(theme.muted_foreground)
                            .child(if is_empty_lib {
                                "点击顶部「扫描」按钮，自动识别 Serum 1 / Serum 2 / Sylenth1 预设与厂牌归类。"
                            } else {
                                "可尝试清空搜索词、取消厂牌筛选或切换类型标签。"
                            }),
                    )
                    .child(
                        Button::new("empty-act")
                            .primary()
                            .label(if is_empty_lib { "开始扫描" } else { "重置筛选" })
                            .on_click(move |_, window, cx| {
                                t_action.update(cx, |app, cx| {
                                    if app.model.recs.is_empty() {
                                        app.model.do_scan();
                                    } else {
                                        app.model.kind_filter = 0;
                                        app.model.brand_filter.clear();
                                        app.model.pack_search.clear();
                                        app.push_pack_search(window, cx);
                                        app.model.view_dirty = true;
                                    }
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element()
    } else {
        let this_tl = this.clone();
        let table_list = uniform_list("pack-table", rows.len(), move |range, _w, cx| {
            let t = this_tl.clone();
            let theme = cx.theme().clone();
            let selected_idx = t.read(cx).selected;
            range
                .map(|i| {
                    let r = rows[i].clone();
                    let is_sel = selected_idx == Some(i);
                    let t_click = t.clone();
                    let r_open = r.clone();
                    let r_ctx = r.clone();
                    let t_ctx = t.clone();

                    let kind_tag = match r.kind {
                        Kind::Serum1 => Tag::color(ColorName::Green).xsmall().child("S1"),
                        Kind::Serum2 => Tag::color(ColorName::Blue).xsmall().child("S2"),
                        Kind::Sylenth1 => Tag::color(ColorName::Purple).xsmall().child("SY1"),
                        Kind::Other => Tag::secondary().xsmall().child("OT"),
                    };

                    let row_el = h_flex()
                        .id(ElementId::Name(format!("pack-row-{}", i).into()))
                        .w_full()
                        .h(px(ROW_H))
                        .px_2()
                        .items_center()
                        .border_b_1()
                        .border_color(theme.border.opacity(0.45))
                        .bg(if is_sel {
                            theme.table_active
                        } else if i % 2 == 1 {
                            theme.table_even
                        } else {
                            theme.table
                        })
                        .hover(|st| {
                            if is_sel {
                                st.bg(theme.table_active)
                            } else {
                                st.bg(theme.table_hover)
                            }
                        })
                        .on_mouse_down(MouseButton::Left, move |e, window, cx| {
                            t_click.update(cx, |app, cx| {
                                if e.click_count >= 2 {
                                    app.apply_acts(
                                        vec![Act::Open(r_open.dir.clone())],
                                        window,
                                        cx,
                                    );
                                } else {
                                    app.selected = Some(i);
                                }
                                cx.notify();
                            });
                        })
                        .child(div().w(px(72.)).flex_shrink_0().px_2().child(kind_tag))
                        .child(
                            div()
                                .w(px(180.))
                                .flex_shrink_0()
                                .px_2()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.info)
                                .child(r.brand.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(180.))
                                .px_2()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_xs()
                                .text_color(theme.foreground)
                                .child(r.pack.clone()),
                        )
                        .child(
                            div()
                                .w(px(80.))
                                .flex_shrink_0()
                                .px_2()
                                .text_right()
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.warning)
                                .child(format!("{}", r.count)),
                        )
                        .child(
                            div()
                                .w(px(96.))
                                .flex_shrink_0()
                                .px_2()
                                .text_right()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(human(r.size)),
                        );

                    row_el.context_menu(move |menu, _, _| {
                        let r1 = r_ctx.clone();
                        let r2 = r_ctx.clone();
                        let r3 = r_ctx.clone();
                        let r4 = r_ctx.clone();
                        let r5 = r_ctx.clone();
                        let t1 = t_ctx.clone();
                        let t2 = t_ctx.clone();
                        let t3 = t_ctx.clone();
                        let t4 = t_ctx.clone();
                        let t5 = t_ctx.clone();

                        menu.label(format!("{} · {}", r_ctx.brand, r_ctx.pack))
                            .separator()
                            .item(
                                PopupMenuItem::new("打开包所在位置")
                                    .icon(IconName::FolderOpen)
                                    .on_click(move |_, window, cx| {
                                        t1.update(cx, |app, cx| {
                                            app.apply_acts(
                                                vec![Act::Open(r1.dir.clone())],
                                                window,
                                                cx,
                                            );
                                        });
                                    }),
                            )
                            .item(
                                PopupMenuItem::new("定位到预设文件")
                                    .icon(IconName::ExternalLink)
                                    .on_click(move |_, window, cx| {
                                        t2.update(cx, |app, cx| {
                                            app.apply_acts(
                                                vec![Act::Select(r2.sample.clone())],
                                                window,
                                                cx,
                                            );
                                        });
                                    }),
                            )
                            .item(
                                PopupMenuItem::new("复制包目录路径")
                                    .icon(IconName::Copy)
                                    .on_click(move |_, window, cx| {
                                        t3.update(cx, |app, cx| {
                                            app.apply_acts(
                                                vec![Act::Copy(r3.dir.clone())],
                                                window,
                                                cx,
                                            );
                                        });
                                    }),
                            )
                            .separator()
                            .item(
                                PopupMenuItem::new("只看这个包")
                                    .icon(IconName::Search)
                                    .on_click(move |_, window, cx| {
                                        t4.update(cx, |app, cx| {
                                            app.apply_acts(
                                                vec![Act::OnlyPack(r4.pack.clone())],
                                                window,
                                                cx,
                                            );
                                        });
                                    }),
                            )
                            .item(
                                PopupMenuItem::new("只看这个厂牌")
                                    .icon(IconName::Palette)
                                    .on_click(move |_, window, cx| {
                                        t5.update(cx, |app, cx| {
                                            app.apply_acts(
                                                vec![Act::OnlyBrand(r5.brand.clone())],
                                                window,
                                                cx,
                                            );
                                        });
                                    }),
                            )
                    })
                })
                .collect()
        })
        .track_scroll(&app.table_scroll)
        .size_full();

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(table_list)
            .child(Scrollbar::vertical(&app.table_scroll))
            .into_any_element()
    };

    v_flex()
        .size_full()
        .bg(theme.background)
        .child(filter_bar)
        .child(header)
        .child(body)
}
