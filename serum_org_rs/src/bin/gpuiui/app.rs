//! GPUI Kit 现代化主界面（Serum & Sylenth1 音色整理）

use gpui_kit::base::Disableable as _;
use gpui_kit::component::{
    ActiveTheme as _, ColorName, Icon, IconName, Sizable as _, Theme, ThemeMode, TitleBar,
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{InputEvent, InputState},
    notification::Notification,
    progress::Progress,
    resizable::{ResizableState, h_resizable, resizable_panel},
    status_bar::StatusBar,
    switch::Switch,
    tag::Tag,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use serum_org::state::{Act, AppModel};
use serum_org::theme::{self, ThemePreference};
use serum_org::types::human;

use crate::config::UiConfig;
use crate::pack_table::render_pack_table;
use crate::settings_sheet::open_settings;
use crate::sidebar::render_sidebar;
use crate::win;

#[derive(Clone)]
pub struct BrandRowData {
    pub name: String,
    pub count: usize,
    pub size: u64,
}

pub struct SerumApp {
    pub model: AppModel,
    pub pack_search: Entity<InputState>,
    pub brand_search: Entity<InputState>,
    pub root_input: Entity<InputState>,
    pub out_input: Entity<InputState>,
    pub brand_scroll: UniformListScrollHandle,
    pub table_scroll: UniformListScrollHandle,
    pub split_state: Entity<ResizableState>,
    pub selected: Option<usize>,
    last_notified_busy: bool,
    _subscriptions: Vec<Subscription>,
}

impl SerumApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut model = AppModel::with_defaults();
        UiConfig::load_into(&mut model);
        model.ensure_view();

        let pack_search = cx.new(|cx| InputState::new(window, cx).placeholder("搜包名 / 厂牌…"));
        let brand_search = cx.new(|cx| InputState::new(window, cx).placeholder("搜厂牌…"));
        let root_input = cx.new(|cx| InputState::new(window, cx).placeholder("粘贴源目录路径…"));
        let out_default = model.out.clone();
        let out_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输出目录")
                .default_value(out_default)
        });
        let split_state = cx.new(|_| ResizableState::default());

        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(&pack_search, window, |this, state, ev, _, cx| {
            if matches!(ev, InputEvent::Change) {
                let v = state.read(cx).value().to_string();
                if v != this.model.pack_search {
                    this.model.pack_search = v;
                    this.model.view_dirty = true;
                    cx.notify();
                }
            }
        }));
        subs.push(cx.subscribe_in(&brand_search, window, |this, state, ev, _, cx| {
            if matches!(ev, InputEvent::Change) {
                let v = state.read(cx).value().to_string();
                if v != this.model.brand_search {
                    this.model.brand_search = v;
                    cx.notify();
                }
            }
        }));
        subs.push(cx.subscribe_in(&out_input, window, |this, state, ev, _, cx| {
            if matches!(ev, InputEvent::Change) {
                let v = state.read(cx).value().to_string();
                if v != this.model.out {
                    this.model.out = v;
                    this.save_config();
                }
            }
        }));

        // 监听系统外观变化（仅当偏好为跟随系统时同步）
        subs.push(cx.observe_window_appearance(window, |this, window, cx| {
            if this.model.theme_pref == ThemePreference::System {
                Self::apply_theme(this.model.theme_pref, window, cx);
                cx.notify();
            }
        }));

        Self::apply_theme(model.theme_pref, window, cx);

        // 后台消息泵：80ms 检查一次，完成扫描/整理时同步通知
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(80))
                    .await;
                let alive = this.update(cx, |app, cx| {
                    if app.model.pump() {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            model,
            pack_search,
            brand_search,
            root_input,
            out_input,
            brand_scroll: UniformListScrollHandle::new(),
            table_scroll: UniformListScrollHandle::new(),
            split_state,
            selected: None,
            last_notified_busy: false,
            _subscriptions: subs,
        }
    }

    pub fn save_config(&self) {
        UiConfig::save_from(&self.model);
    }

    pub fn apply_theme(pref: ThemePreference, window: &mut Window, cx: &mut App) {
        let sys_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let dark = pref.resolve_dark(sys_dark);
        theme::set_dark(dark);
        let mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
        Theme::change(mode, Some(window), cx);
    }

    pub fn set_theme_pref(&mut self, pref: ThemePreference, window: &mut Window, cx: &mut Context<Self>) {
        self.model.theme_pref = pref;
        Self::apply_theme(pref, window, cx);
        self.save_config();
        cx.notify();
    }

    pub fn toggle_theme_quick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = if theme::is_dark() {
            ThemePreference::Light
        } else {
            ThemePreference::Dark
        };
        self.set_theme_pref(next, window, cx);
    }

    pub fn push_pack_search(&mut self, window: &mut Window, cx: &mut App) {
        let v = self.model.pack_search.clone();
        self.pack_search
            .update(cx, |inp, cx| inp.set_value(v, window, cx));
    }

    pub fn open_settings_sheet(&self, window: &mut Window, cx: &mut Context<Self>) {
        open_settings(cx.entity(), window, cx);
    }

    pub fn apply_acts(&mut self, acts: Vec<Act>, window: &mut Window, cx: &mut App) {
        let mut model_acts = Vec::new();
        for a in acts {
            match a {
                Act::Open(d) => match win::open_folder(&d) {
                    Ok(how) => self.model.status = format!("已打开（{}）：{}", how, d),
                    Err(e) => {
                        self.model.status = format!("打开失败：{}", e);
                        window.push_notification(
                            Notification::error(e).title("打开目录失败"),
                            cx,
                        );
                    }
                },
                Act::Select(f) => match win::open_containing(&f) {
                    Ok(how) => {
                        self.model.status = format!("已定位文件（{}）：{}", how, f);
                    }
                    Err(e) => {
                        self.model.status = format!("定位失败：{}", e);
                        window.push_notification(
                            Notification::error(e).title("定位文件失败"),
                            cx,
                        );
                    }
                },
                Act::Copy(d) => {
                    win::copy_text(cx, &d);
                    self.model.status = format!("已复制路径：{}", d);
                    window.push_notification(
                        Notification::success(d).title("已复制到剪贴板"),
                        cx,
                    );
                }
                other => model_acts.push(other),
            }
        }
        let before_pack = self.model.pack_search.clone();
        self.model.apply(model_acts);
        if self.model.pack_search != before_pack {
            self.push_pack_search(window, cx);
        }
    }
}

fn kpi_item(label: &str, value: String, color: Hsla, muted: Hsla) -> impl IntoElement {
    h_flex()
        .items_center()
        .gap_1()
        .child(div().text_xs().text_color(muted).child(label.to_string()))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .text_color(color)
                .child(value),
        )
}

impl Render for SerumApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.model.ensure_view();

        // 从后台任务完成时推一条 Toast 通知
        if self.last_notified_busy && !self.model.busy {
            if self.model.status.contains("整理完成") || self.model.status.contains("演练完成") {
                window.push_notification(
                    Notification::success(self.model.status.clone()).title("操作完成"),
                    cx,
                );
            }
        }
        self.last_notified_busy = self.model.busy;

        let this = cx.entity();
        let theme = cx.theme().clone();
        let s = self.model.summary;
        let can = !self.model.busy;
        let dry = self.model.dry_run;
        let is_dark = theme::is_dark();

        let sel_row = self
            .selected
            .filter(|i| *i < self.model.view.len())
            .map(|i| self.model.view[i].clone());

        // 1. 自定义统一明暗标题栏
        let title_bar = TitleBar::new().child(
            h_flex()
                .w_full()
                .pr_2()
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(IconName::LayoutDashboard)
                                .small()
                                .text_color(theme.primary),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                                .child("Serum & Sylenth1 音色整理"),
                        )
                        .when(s.total_presets > 0, |d| {
                            d.child(
                                Tag::secondary()
                                    .xsmall()
                                    .child(format!("{} 预设 · {} 包", s.total_presets, s.total_packs)),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("btn-theme-toggle")
                                .ghost()
                                .xsmall()
                                .icon(if is_dark { IconName::Sun } else { IconName::Moon })
                                .label(if is_dark { "浅色" } else { "暗黑" })
                                .tooltip("切换浅色 / 暗黑主题")
                                .on_click({
                                    let t = this.clone();
                                    move |_, window, cx| {
                                        t.update(cx, |app, cx| {
                                            app.toggle_theme_quick(window, cx);
                                        });
                                    }
                                }),
                        )
                        .child(
                            Button::new("btn-title-settings")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Settings)
                                .label("设置")
                                .on_click({
                                    let t = this.clone();
                                    move |_, window, cx| {
                                        t.update(cx, |app, cx| {
                                            app.open_settings_sheet(window, cx);
                                        });
                                    }
                                }),
                        ),
                ),
        );

        // 2. 顶部命令操作栏
        let scan_btn = Button::new("btn-scan")
            .primary()
            .small()
            .icon(IconName::Play)
            .loading(self.model.busy && self.model.progress.0.contains("扫描"))
            .disabled(!can)
            .label("扫描")
            .on_click({
                let t = this.clone();
                move |_, _, cx| {
                    t.update(cx, |app, cx| {
                        app.model.do_scan();
                        cx.notify();
                    });
                }
            });

        let rescan_btn = Button::new("btn-rescan")
            .outline()
            .small()
            .icon(IconName::RefreshCw)
            .disabled(!can)
            .tooltip("忽略缓存，强制全量重新读取文件头")
            .on_click({
                let t = this.clone();
                move |_, _, cx| {
                    t.update(cx, |app, cx| {
                        app.model.do_scan_ex(true);
                        cx.notify();
                    });
                }
            });

        let org_btn = Button::new("btn-org")
            .primary()
            .small()
            .icon(IconName::FolderOpen)
            .loading(self.model.busy && self.model.progress.0.contains("整理"))
            .disabled(!can || s.vis_presets == 0)
            .label(if dry {
                format!("演练 ({})", s.vis_presets)
            } else {
                format!("整理 ({})", s.vis_presets)
            })
            .on_click({
                let t = this.clone();
                move |_, _, cx| {
                    t.update(cx, |app, cx| {
                        app.model.do_organize();
                        cx.notify();
                    });
                }
            });

        let dry_switch = Switch::new("sw-dry")
            .small()
            .checked(dry)
            .label("演练模式")
            .on_change({
                let t = this.clone();
                move |val, _, cx| {
                    t.update(cx, |app, cx| {
                        app.model.dry_run = *val;
                        app.save_config();
                        cx.notify();
                    });
                }
            });

        let settings_btn = Button::new("btn-settings")
            .outline()
            .small()
            .icon(IconName::Settings2)
            .label("目录设置")
            .on_click({
                let t = this.clone();
                move |_, window, cx| {
                    t.update(cx, |app, cx| {
                        app.open_settings_sheet(window, cx);
                    });
                }
            });

        let quick_actions = if let Some(row) = sel_row {
            let (d, f) = (row.dir.clone(), row.sample.clone());
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("btn-qopen")
                        .small()
                        .outline()
                        .icon(IconName::FolderOpen)
                        .label("打开位置")
                        .on_click({
                            let t = this.clone();
                            let d = d.clone();
                            move |_, window, cx| {
                                t.update(cx, |app, cx| {
                                    app.apply_acts(vec![Act::Open(d.clone())], window, cx);
                                    cx.notify();
                                });
                            }
                        }),
                )
                .child(
                    Button::new("btn-qsel")
                        .small()
                        .ghost()
                        .icon(IconName::ExternalLink)
                        .label("定位文件")
                        .on_click({
                            let t = this.clone();
                            let f = f.clone();
                            move |_, window, cx| {
                                t.update(cx, |app, cx| {
                                    app.apply_acts(vec![Act::Select(f.clone())], window, cx);
                                    cx.notify();
                                });
                            }
                        }),
                )
                .child(
                    Button::new("btn-qcopy")
                        .small()
                        .ghost()
                        .icon(IconName::Copy)
                        .label("复制路径")
                        .on_click({
                            let t = this.clone();
                            let d = d.clone();
                            move |_, window, cx| {
                                t.update(cx, |app, cx| {
                                    app.apply_acts(vec![Act::Copy(d.clone())], window, cx);
                                    cx.notify();
                                });
                            }
                        }),
                )
        } else {
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("btn-qopen-dis")
                        .small()
                        .outline()
                        .disabled(true)
                        .icon(IconName::FolderOpen)
                        .label("打开位置"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("单击选中包 · 双击直达目录 · 右键更多操作"),
                )
        };

        let progress_widget = if self.model.busy {
            let (ph, d, total) = &self.model.progress;
            let pct = if *total == 0 {
                0.0
            } else {
                (*d as f32 / *total as f32) * 100.0
            };
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    Progress::new("scan-progress")
                        .small()
                        .w(px(160.))
                        .loading(*total == 0)
                        .value(pct),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(if *total == 0 {
                            format!("{} 发现 {}", ph, d)
                        } else {
                            format!("{} {}/{}", ph, d, total)
                        }),
                )
        } else {
            h_flex()
        };

        let command_bar = h_flex()
            .w_full()
            .px_3()
            .py_2()
            .gap_3()
            .items_center()
            .bg(theme.background)
            .border_b_1()
            .border_color(theme.border)
            .child(h_flex().items_center().gap_1().child(scan_btn).child(rescan_btn))
            .child(org_btn)
            .child(dry_switch)
            .child(div().w(px(1.)).h(px(20.)).bg(theme.border))
            .child(settings_btn)
            .child(div().w(px(1.)).h(px(20.)).bg(theme.border))
            .child(quick_actions)
            .child(div().flex_1())
            .child(progress_widget);

        // 3. 数据一览带（含 S1 / S2 / SY1 实时分类计数 + 排除开关）
        let kpi_bar = h_flex()
            .w_full()
            .px_3()
            .py_1()
            .gap_3()
            .items_center()
            .bg(theme.secondary.opacity(0.45))
            .border_b_1()
            .border_color(theme.border)
            .child(kpi_item("总预设", format!("{}", s.total_presets), theme.foreground, theme.muted_foreground))
            .child(kpi_item("总包", format!("{}", s.total_packs), theme.foreground, theme.muted_foreground))
            .child(kpi_item("厂牌", format!("{}", s.total_brands), theme.foreground, theme.muted_foreground))
            .child(div().w(px(1.)).h(px(14.)).bg(theme.border))
            .child(Tag::color(ColorName::Green).xsmall().child(format!("S1 {}", s.s1_count)))
            .child(Tag::color(ColorName::Blue).xsmall().child(format!("S2 {}", s.s2_count)))
            .child(Tag::color(ColorName::Purple).xsmall().child(format!("SY1 {}", s.syl_count)))
            .child(div().w(px(1.)).h(px(14.)).bg(theme.border))
            .child(kpi_item("重复", format!("{}", s.total_dups), theme.warning, theme.muted_foreground))
            .child(kpi_item("总量", human(s.total_size), theme.foreground, theme.muted_foreground))
            .child(kpi_item(
                "当前可见",
                format!("{} 预设 / {} 包", s.vis_presets, s.vis_packs),
                theme.primary,
                theme.muted_foreground,
            ))
            .child(div().flex_1())
            .child(
                Checkbox::new("chk-excl-dups")
                    .small()
                    .label("排除重复")
                    .checked(!self.model.show_dups)
                    .on_change({
                        let t = this.clone();
                        move |checked, _, cx| {
                            t.update(cx, |app, cx| {
                                app.model.set_show_dups(!*checked);
                                app.save_config();
                                cx.notify();
                            });
                        }
                    }),
            )
            .child(
                Checkbox::new("chk-excl-other")
                    .small()
                    .label("排除 Other")
                    .checked(!self.model.include_other)
                    .on_change({
                        let t = this.clone();
                        move |checked, _, cx| {
                            t.update(cx, |app, cx| {
                                app.model.set_include_other(!*checked);
                                app.save_config();
                                cx.notify();
                            });
                        }
                    }),
            );

        // 4. 可拖拽左右分栏工作区
        let workspace = h_resizable("main-split")
            .with_state(&self.split_state)
            .child(
                resizable_panel()
                    .size(px(300.))
                    .size_range(px(230.)..px(460.))
                    .child(render_sidebar(self, cx)),
            )
            .child(
                resizable_panel()
                    .child(render_pack_table(self, cx)),
            );

        // 5. 底部状态栏
        let status_text = self.model.status.clone();
        let status_color = if status_text.contains("失败") || status_text.contains("错误") {
            theme.danger
        } else if status_text.contains("完成") || status_text.contains("已打开") || status_text.contains("已复制") {
            theme.success
        } else {
            theme.muted_foreground
        };
        let status_bar = StatusBar::new()
            .left(div().text_xs().text_color(status_color).child(status_text))
            .right(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("主题：{}", self.model.theme_pref.label())),
            );

        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(title_bar)
            .child(command_bar)
            .child(kpi_bar)
            .child(div().flex_1().min_h_0().w_full().child(workspace))
            .child(status_bar)
    }
}
