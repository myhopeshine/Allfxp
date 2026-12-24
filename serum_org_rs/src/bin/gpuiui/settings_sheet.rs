//! 目录与高级设置侧滑抽屉（基于 gpui-kit Sheet / GroupBox / ButtonGroup / RadioGroup / Checkbox）

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _, WindowExt as _,
    button::{Button, ButtonGroup, ButtonVariants as _},
    checkbox::Checkbox,
    group_box::{GroupBox, GroupBoxVariants as _},
    h_flex,
    input::Input,
    notification::Notification,
    radio::RadioGroup,
    v_flex,
};
use gpui_kit::*;

use serum_org::cache::ScanCache;
use serum_org::state::MODES;
use serum_org::theme::ThemePreference;

use crate::app::SerumApp;

pub fn open_settings(app_entity: Entity<SerumApp>, window: &mut Window, cx: &mut App) {
    window.open_sheet(cx, move |sheet, _, cx| {
        let app = app_entity.read(cx);
        let theme = cx.theme().clone();
        let roots = app.model.roots.clone();
        let cur_mode = app.model.mode.clone();
        let cur_conflict = app.model.conflict.clone();
        let include_other = app.model.include_other;
        let dedupe_global = app.model.dedupe_global;
        let theme_pref = app.model.theme_pref;
        let root_input = app.root_input.clone();
        let out_input = app.out_input.clone();

        // 1. 外观主题卡片
        let theme_group = ButtonGroup::new("sheet-theme-group")
            .small()
            .child(
                Button::new("th-sys")
                    .icon(IconName::Palette)
                    .label("跟随系统")
                    .selected(theme_pref == ThemePreference::System)
                    .on_click({
                        let e = app_entity.clone();
                        move |_, window, cx| {
                            e.update(cx, |app, cx| {
                                app.set_theme_pref(ThemePreference::System, window, cx);
                            });
                        }
                    }),
            )
            .child(
                Button::new("th-light")
                    .icon(IconName::Sun)
                    .label("浅色")
                    .selected(theme_pref == ThemePreference::Light)
                    .on_click({
                        let e = app_entity.clone();
                        move |_, window, cx| {
                            e.update(cx, |app, cx| {
                                app.set_theme_pref(ThemePreference::Light, window, cx);
                            });
                        }
                    }),
            )
            .child(
                Button::new("th-dark")
                    .icon(IconName::Moon)
                    .label("暗黑")
                    .selected(theme_pref == ThemePreference::Dark)
                    .on_click({
                        let e = app_entity.clone();
                        move |_, window, cx| {
                            e.update(cx, |app, cx| {
                                app.set_theme_pref(ThemePreference::Dark, window, cx);
                            });
                        }
                    }),
            );

        // 2. 源目录管理
        let mut roots_col = v_flex().gap_2();
        if roots.is_empty() {
            roots_col = roots_col.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("尚未添加源目录"),
            );
        } else {
            for (i, r) in roots.iter().enumerate() {
                let e = app_entity.clone();
                roots_col = roots_col.child(
                    h_flex()
                        .w_full()
                        .px_2()
                        .py_1()
                        .gap_2()
                        .items_center()
                        .rounded(theme.radius)
                        .bg(theme.secondary)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_xs()
                                .text_color(theme.foreground)
                                .child(r.clone()),
                        )
                        .child(
                            Button::new(ElementId::Name(format!("del-root-{}", i).into()))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .on_click(move |_, _, cx| {
                                    e.update(cx, |app, cx| {
                                        if i < app.model.roots.len() {
                                            app.model.roots.remove(i);
                                            app.model.view_dirty = true;
                                            app.save_config();
                                            cx.notify();
                                        }
                                    });
                                }),
                        ),
                );
            }
        }

        let add_root_row = h_flex()
            .w_full()
            .gap_2()
            .child(div().flex_1().child(Input::new(&root_input).small()))
            .child(
                Button::new("sheet-add-root")
                    .small()
                    .icon(IconName::Plus)
                    .label("添加")
                    .on_click({
                        let e = app_entity.clone();
                        move |_, window, cx| {
                            e.update(cx, |app, cx| {
                                let p = app.root_input.read(cx).value().trim().to_string();
                                if !p.is_empty() && !app.model.roots.contains(&p) {
                                    app.model.roots.push(p);
                                    app.model.view_dirty = true;
                                    app.save_config();
                                }
                                app.root_input
                                    .update(cx, |inp, cx| inp.set_value("", window, cx));
                                cx.notify();
                            });
                        }
                    }),
            );

        let browse_root_btn = Button::new("sheet-browse-root")
            .small()
            .outline()
            .w_full()
            .icon(IconName::FolderOpen)
            .label("浏览选择源目录…")
            .on_click({
                let e = app_entity.clone();
                move |_, _, cx| {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        let p = d.to_string_lossy().to_string();
                        e.update(cx, |app, cx| {
                            if !app.model.roots.contains(&p) {
                                app.model.status = format!("已添加源目录：{}", p);
                                app.model.roots.push(p);
                                app.model.view_dirty = true;
                                app.save_config();
                            }
                            cx.notify();
                        });
                    }
                }
            });

        // 3. 输出目录
        let out_row = h_flex()
            .w_full()
            .gap_2()
            .child(div().flex_1().child(Input::new(&out_input).small()))
            .child(
                Button::new("sheet-browse-out")
                    .small()
                    .outline()
                    .icon(IconName::Folder)
                    .label("浏览…")
                    .on_click({
                        let e = app_entity.clone();
                        move |_, window, cx| {
                            if let Some(d) = rfd::FileDialog::new().pick_folder() {
                                let p = d.to_string_lossy().to_string();
                                e.update(cx, |app, cx| {
                                    app.model.out = p.clone();
                                    app.out_input
                                        .update(cx, |inp, cx| inp.set_value(p, window, cx));
                                    app.save_config();
                                    cx.notify();
                                });
                            }
                        }
                    }),
            );

        // 4. 放置方式
        let mode_idx = MODES.iter().position(|(v, _, _)| *v == cur_mode);
        let mode_labels: Vec<String> = MODES
            .iter()
            .map(|(_, label, hint)| format!("{}  ({})", label, hint))
            .collect();
        let cur_hint = MODES
            .iter()
            .find(|(v, _, _)| *v == cur_mode)
            .map(|(_, _, h)| *h)
            .unwrap_or("");

        let modes_group = RadioGroup::vertical("sheet-modes")
            .children(mode_labels)
            .selected_index(mode_idx)
            .on_change({
                let e = app_entity.clone();
                move |idx, _, cx| {
                    if let Some((val, _, _)) = MODES.get(*idx) {
                        e.update(cx, |app, cx| {
                            app.model.mode = (*val).to_string();
                            app.save_config();
                            cx.notify();
                        });
                    }
                }
            });

        // 5. 冲突策略与选项
        let conflict_group = ButtonGroup::new("sheet-conflict")
            .small()
            .child(
                Button::new("cf-skip")
                    .label("跳过 (skip)")
                    .selected(cur_conflict == "skip")
                    .on_click({
                        let e = app_entity.clone();
                        move |_, _, cx| {
                            e.update(cx, |app, cx| {
                                app.model.conflict = "skip".into();
                                app.save_config();
                                cx.notify();
                            });
                        }
                    }),
            )
            .child(
                Button::new("cf-rename")
                    .label("改名 (rename)")
                    .selected(cur_conflict == "rename")
                    .on_click({
                        let e = app_entity.clone();
                        move |_, _, cx| {
                            e.update(cx, |app, cx| {
                                app.model.conflict = "rename".into();
                                app.save_config();
                                cx.notify();
                            });
                        }
                    }),
            )
            .child(
                Button::new("cf-overwrite")
                    .label("覆盖 (overwrite)")
                    .selected(cur_conflict == "overwrite")
                    .on_click({
                        let e = app_entity.clone();
                        move |_, _, cx| {
                            e.update(cx, |app, cx| {
                                app.model.conflict = "overwrite".into();
                                app.save_config();
                                cx.notify();
                            });
                        }
                    }),
            );

        let chk_other = Checkbox::new("sheet-chk-other")
            .label("包含其他未支持插件的 .fxp / .fxb")
            .checked(include_other)
            .on_change({
                let e = app_entity.clone();
                move |val, _, cx| {
                    e.update(cx, |app, cx| {
                        app.model.set_include_other(*val);
                        app.save_config();
                        cx.notify();
                    });
                }
            });

        let chk_dedupe = Checkbox::new("sheet-chk-dedupe")
            .label("跨包全局去重（默认仅同一采样包内去重）")
            .checked(dedupe_global)
            .on_change({
                let e = app_entity.clone();
                move |val, _, cx| {
                    e.update(cx, |app, cx| {
                        app.model.set_dedupe_global(*val);
                        app.save_config();
                        cx.notify();
                    });
                }
            });

        let clear_cache_btn = Button::new("sheet-clear-cache")
            .small()
            .outline()
            .icon(IconName::RefreshCw)
            .label("清除增量扫描缓存")
            .on_click({
                let e = app_entity.clone();
                move |_, window, cx| {
                    let ok = ScanCache::clear_file();
                    e.update(cx, |app, cx| {
                        app.model.status = if ok {
                            "已清除增量扫描缓存，下次扫描将全量读取文件头".into()
                        } else {
                            "清除扫描缓存失败".into()
                        };
                        cx.notify();
                    });
                    window.push_notification(
                        Notification::info("已清除增量扫描缓存，下次扫描将全量读取文件头"),
                        cx,
                    );
                }
            });

        sheet
            .title("目录与高级设置")
            .size(px(480.))
            .child(
                v_flex()
                    .gap_4()
                    .child(
                        GroupBox::new()
                            .outline()
                            .title("外观主题")
                            .child(theme_group),
                    )
                    .child(
                        GroupBox::new()
                            .outline()
                            .title("源音色目录")
                            .child(
                                v_flex()
                                    .gap_2()
                                    .child(roots_col)
                                    .child(add_root_row)
                                    .child(browse_root_btn),
                            ),
                    )
                    .child(
                        GroupBox::new()
                            .outline()
                            .title("整理输出目录")
                            .child(out_row),
                    )
                    .child(
                        GroupBox::new()
                            .outline()
                            .title("目录放置方式")
                            .child(
                                v_flex()
                                    .gap_2()
                                    .child(modes_group)
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.success)
                                            .child(format!("输出示例：{}", cur_hint)),
                                    ),
                            ),
                    )
                    .child(
                        GroupBox::new()
                            .outline()
                            .title("整理规则与缓存")
                            .child(
                                v_flex()
                                    .gap_3()
                                    .child(conflict_group)
                                    .child(chk_other)
                                    .child(chk_dedupe)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .justify_between()
                                            .child(clear_cache_btn)
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .child(format!(
                                                        "厂牌词典：{} 家",
                                                        serum_org::brand::dict_size()
                                                    )),
                                            ),
                                    ),
                            ),
                    ),
            )
            .footer(
                h_flex()
                    .w_full()
                    .justify_end()
                    .child(
                        Button::new("sheet-done")
                            .primary()
                            .label("完成")
                            .on_click(|_, window, cx| {
                                window.close_sheet(cx);
                            }),
                    ),
            )
    });
}
