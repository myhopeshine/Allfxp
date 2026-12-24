# Serum 音色整理 · 项目交接文档（HANDOFF.md）

> **给新会话 / 新模型**：读完本文即可完整接手本项目。
> 生成时间：2026-11-21 20:20（GPUI 版七项修复完成并验收后）
> 项目根目录：`B:\Documents\deepseek-harness\default-workspace\kontakt8-hang\serum-org-project\`

---

## 0. 忖D;D 快速上手（TL;DR）

| 项 | 值 |
|---|---|
| 项目 | Serum 音色整理（Serum Preset Organizer）——扫描 15,000+ Serum 预设，按厂牌/包名归类、去重、输出目录树 |
| 技术栈 | Rust 引擎（jwalk/rayon/serde/clap）+ 多套 Windows 原生 GUI；**当前主程序是 GPUI 版** |
| 主交付物 | `serum-org-project\serum-org-gui-gpui.exe`（7.6 MB，双击即用，无控制台黑框） |
| 源码 | `serum-org-project\serum_org_rs\`（GPUI 界面在 `src\bin\gpuiui\`） |
| 构建 | 全程 Docker（镜像 `serum-org-builder`）：`pwsh -File .\build-gpui.ps1`（增量约 65 秒） |
| 验证 | `serum-org-gui-gpui.exe --selftest`（15 项）/ `--scan-probe`（基线复验，冷扫约 2 分钟） |
| 唯一未解问题 | 打开文件夹偶发系统弹窗（0xc0000142）→ 见 `打开文件夹弹窗问题总结.md`，**用户已决定拿去问外部 AI，勿再纠缠** |
| 第一份要读的文件 | 本文 → `serum_org_rs\README.md`（构建细节）→ `打开文件夹弹窗问题总结.md` |

---

## 1. 项目是什么（产品视角）

把散落在几十个采样包目录里的 **Serum 预设（.fxp）** 自动认出来，按**厂牌**和**包名**归好类、去掉包内重复，再整齐输出成一棵可以直接拖进 Serum 的目录树。

- 源库：`E:\Sample Pack`（exFAT + 16TB 机械盘），实测 **15,552 条预设 / 350 包 / 113 厂牌 / 8.0 GB**
- 解决的问题：预设藏在七八层深的目录里，手工翻不可能；工具一次算清「谁家的、属于哪个包、多少个、多大」，并按口径重新摆放
- 更完整的产品描述（含目录树示例、能力表）在同目录 `项目交接提示词.md` 的「二、软件描述」章节 —— 那部分仍然有效

**`项目交接提示词.md` 的两处已过时**（以本文为准）：
1. 它写"当前主界面是 Slint" → **现在是 GPUI 版**（`serum-org-gui-gpui.exe`）
2. 它写"不存在深色模式分支" → **现在明暗主题跟随系统**（用户 2026-11-21 明确要求）；但浅色下白底黑字 19.8:1 对比度的硬要求仍有效

---

## 2. 本文件夹地图（serum-org-project\）

```
serum-org-project\
├─ HANDOFF.md                       ★ 本文（唯一权威交接文档）
├─ 项目交接提示词.md                 上一代交接文档（Slint 时代）；分类规则/产品描述仍有效
├─ 打开文件夹弹窗问题总结.md          未解问题的完整技术总结（给外部 AI 看的）
├─ 打开目录日志.txt                  打开文件夹动作日志（程序运行时追加）
├─ patch_openfolder.ps1              打开文件夹补丁实验脚本（历史）
│
├─ serum-org-gui-gpui.exe           ★ GPUI 版（当前主程序，v1 界面 + 明暗主题）
├─ serum-org.exe                     命令行版（纯引擎）
├─ serum-org-gui.exe                 Slint 版（上一任主程序）
├─ serum-org-gui-legacy.exe          egui 版（回滚用）
├─ serum-org-winui.exe               nwg 版（回滚用）
├─ serum-org-cli-旧.exe              更早的 CLI 备份
├─ 启动Serum音色整理.bat              双击启动 Slint 版（GPUI 版直接双击 exe 即可）
├─ serum-org-gui-gpui-error.log      GPUI 版 panic 日志（运行时生成）
├─ serum-org-selftest.txt            历史自检输出
│
├─ serum_org_rs\                     ★ Rust 工程（全部源码 + 构建脚本 + vendor 补丁）
│  ├─ src\                           lib（types/classify/brand/scan/organize/state/theme）
│  │  └─ bin\gpuiui\                 GPUI 界面（main.rs / app.rs / text_input.rs / win.rs）
│  ├─ ui\app.slint                   Slint 界面声明（slint 版用）
│  ├─ vendor-gpui-pre-windows\       GPUI shader 预烘焙补丁（构建关键！）
│  ├─ Cargo.toml / Cargo.lock
│  ├─ build-gpui.ps1                 GPUI 版构建脚本（Docker）
│  ├─ docker-build.ps1               其余 bin 构建脚本（Docker）
│  ├─ Dockerfile                     工具链镜像定义（rust:bookworm + mingw）
│  ├─ README.md                      工程 README（含 GPUI 构建章节）
│  └─ target\                        构建缓存（可删，重建约 65s 增量 / 全量数分钟）
│
├─ legacy-python\                    Python 前身（早期原型，保留参考）
│  ├─ serum_preset_tool.py / serum_preset_gui.py / serum_organizer_gui.py / serum_library.py
│  └─ 启动Serum预设工具箱.bat         启动 Python 版 GUI（找同目录 .py）
│
├─ dev-history\                      开发过程目录（别当现役代码）
│  ├─ egui-v1\                       egui 时代工程快照
│  ├─ gpui_probe\ / gpui_spike\      GPUI 可行性探针（shader 生成实验在此）
│  ├─ _slint_probe\ / _inno\         Slint 字体探针 / Inno 打包实验
│  └─ backup\源码快照_20261120\      源码快照（gui.rs.egui版 / slintui.rs.slint版 / winui.rs.nwg版）
│
├─ test-artifacts\                   历史测试产物（截图/取证/自检输出）
│  └─ final-ui\                      ★ GPUI 版最终界面截图（v1 布局+设置面板+右键菜单+扫描后）
│
└─ tests\                            UI 自动化验证脚本（Python，合成点击+截图）
   ├─ ui_flow_test.py                全流程：启动→扫描→右键→双击→截图
   ├─ settings_panel_test.py         设置面板打开/点外部关闭
   ├─ measure_toolbar.py             工具栏按钮像素定位
   ├─ shellexec_diag.py              ShellExecute 失败诊断
   └─ launch_shot.py                 启动+截图
```

**不在本文件夹但相关：**
- `..\serum-gpui\`（kontakt8-hang 根下）——**另一并行会话**的 GPUI 设计稿（demo 数据 2992/64，v2 风格统计卡界面）。不是本项目产物，**界面以本项目 v1 布局为准，别被它带偏**（历史上就被它误导改错过一次，用户明确纠正）。
- `B:\Downloads\Compressed\gpui-kit-main\gpui-kit-main\` —— longbridge/gpui-kit 开源项目，本项目 UI 视觉 token 的参考来源（只读参考，勿动）。
- `..\..\..\..\..\..\..\..\` 无 git 仓库——版本历史靠 `dev-history\backup\` 快照和本文档。

---

## 3. 版本演进与可执行文件对照

| 代 | GUI 框架 | 源码 | exe | 状态 |
|---|---|---|---|---|
| 0 | Python/tkinter | `legacy-python\` | （脚本） | 原型，弃用 |
| 1 | nwg 0.13 | `src/bin/winui.rs` | `serum-org-winui.exe` | 回滚备胎 |
| 2 | egui/eframe 0.29 | `src/bin/gui.rs`（1,961 行） | `serum-org-gui-legacy.exe` | 回滚备胎；**功能基线的参照物** |
| 3 | Slint 1.19 | `src/bin/slintui.rs` + `ui/app.slint` | `serum-org-gui.exe` | 上一任主程序 |
| 4 | **GPUI（gpui-pre 0.3.12）** | `src/bin/gpuiui/` | `serum-org-gui-gpui.exe` | ★ **当前主程序**（2026-11-21） |
| CLI | 无界面 | `src/bin/cli.rs` | `serum-org.exe` | 现役 |

所有版本共用同一个 lib 引擎（`src/{types,classify,brand,scan,organize,state}.rs`），**分类结果必须逐代一致**（由基线数字保证）。

---

## 4. 核心分类规则（绝对不能改错）

> 完整版见 `项目交接提示词.md`「一、功能提示词」。以下是要点 + GPUI 版复验结果。

1. **按「包名」分类，不按预设名分类。**
2. **顶层先按 Serum 版本分流**：`types::Kind::{Serum1, Serum2, Other}` → `sy1\` / `serum\` / `other\`。
3. **再按包文件夹分组**：输出目录名 == 源包文件夹名，**逐字一致**，不许剥离 " - Serum Presets" 这类后缀。
4. **厂牌识别**：`brand::brand_of(包名)`，内置 631 个规范名 + 别名表（`src/brands.tsv`，653 条别名 / 630~631 规范名）。
5. **包内去重**：`scan::mark_dups(recs, Dedupe::{Pack,Global})`，同包同名文件标 `dup_of`，不计入可见统计/整理。

### 基线数字（任何改动后必须逐项复验，`--scan-probe` 可一键复验）

| 项 | 值 | 2026-11-21 复验 |
|---|---|---|
| 预设总数 | 15,552 | ✓ |
| 包数（含重复记录） | 350 | ✓ |
| 厂牌数 | 113 | ✓ |
| 包内重复 | 1,449 | ✓ |
| 可见预设（排 Other+排重复） | 12,264 | ✓ |
| 可见包 | 267 | ✓ |
| 含 S1+其它：预设 / 包 | 14,103 / 377 | ✓ |
| 总量 | 8.0 GB | ✓ |
| 搜索「melo」 | 12 包 / 851 预设 | ✓ 逐字一致 |
| 厂牌「Surge Sounds」 | 10 包 / 1,460 预设 | ✓ 逐字一致 |

**回归包清单（改分类逻辑后 8 条全 OK 才算过）**：
```
AWAKE Vol.2 Illenium - Serum Presets              → 厂牌 Illenium
Bouncer - Serum Presets                           → 164
Surge Sounds - The Sky - Serum Presets            → Surge Sounds
Aubit - Awake Vol. 1 for Serum                    → Aubit
Serum - Ultrasonic - Future Bass Essentials Vol.2 → Ultrasonic 152
Surge Sounds - Melo - Serum Presets               → 128
Disformity Future Bounce for Serum Vol. 2         → 201
Big EDM Melodic Future MYTHS                      → Big EDM Sounds 154
```
（第 9 条变体 "Awake Vol. 1 for Serum" 无厂牌前缀，旧版本就不命中，属预期。）

**厂牌 Top12**（含重复计数）：Echo Sound Works 2554 / Aubit 1929 / Surge Sounds 1685 / 未标注 828 / Dropgun Samples 691 / StiickzZ 635 / Production Master 522 / Ghosthack 480 / Lonely Studios 411 / Disformity 358 / Brighter Days 304 / Bouncer 293

---

## 5. GPUI 版架构（当前主程序）

### 5.1 源码结构（`serum_org_rs\src\`）

| 文件 | 职责 |
|---|---|
| `state.rs` | UI 无关状态层 `AppModel`：roots/out/mode/conflict/include_other/**show_dups**/dedupe_global/dry_run/recs/brands/brand_filter/view/progress/status + `Msg`/`Act` 消息泵 + `logic_selftest()` |
| `theme.rs` | 明暗双色板（u8 key）：light=gpui-kit light token，dark=gpui-kit `ColorTokens::dark()`；字阶 12/14/16/18/20；对比度自检函数 |
| `types.rs / classify.rs / brand.rs / scan.rs / organize.rs` | 引擎（与所有 GUI 版共用，**分类规则在此**） |
| `bin/gpuiui/main.rs` | 入口：panic hook、`--selftest`/`--scan-probe`/`--verify`/`--open-test` 无头入口、GUI 启动（`windows_subsystem="windows"` 无黑框） |
| `bin/gpuiui/app.rs` | 主界面 `SerumApp`（约 1,450 行）：v1 布局 + 数据一览条 + 设置面板 + 右键菜单 + 列拖宽 |
| `bin/gpuiui/text_input.rs` | 移植自 gpui-pre examples/input.rs 的 `TextInput`（IME/选区/光标），已接入明暗主题 |
| `bin/gpuiui/win.rs` | Windows 集成：打开文件夹五路回退、打开并定位、复制到剪贴板、写「打开目录日志.txt」、自动清系统错误弹窗 |

### 5.2 v1 界面布局规格（用户硬性要求，勿改成别的风格）

窗口 1252×792 逻辑（150% 缩放=1878×1188 物理）。自上而下：

1. **工具栏**（TOOLBAR_H=52）：标题「Serum 音色整理」｜ ▶ 扫描 ｜⤓ 整理(N)｜☑ 演练｜⚙ 目录设置｜📂 打开位置 —— 扫描/整理同级 PRIMARY 高对比（min_w 96，禁用态 opacity 0.45）
2. **数据一览条**：总预设 · 总包 · 厂牌 · 重复 · 总量 · 可见（预设/包）＋ 右侧「排除重复」「排除 Other」两个交互勾选（实时联动过滤，state.show_dups / include_other）
3. **左厂牌栏**（LEFT_W=286）：搜厂牌框 + 全选/反选/清空 + 厂牌勾选列表
4. **表格区**：「类型：全部」下拉（Kind 筛选）+ 5 列表（类型 62 / 厂牌 196 / 包名 220 / 预设 70 / 大小 92；ROW_H=26、HEADER_H=30、列可拖宽 COL_MIN=[48,100,170,54,66]）
5. **状态栏**（STATUS_H=30）：进度条 + 状态文字
6. **目录设置**：居中卡片（460px），半透明遮罩，内容区滚动；含源目录增删/📁浏览、输出目录、6 种放置模式 radio（含输出示例）、冲突策略、include_other、dedupe_global；**点面板外任意处自动关闭**

**交互清单**：双击包行→打开所在文件夹；右键包行→菜单 5 项（打开所在位置/定位文件/复制包路径/只看这个包/只看这个厂牌）；搜索框边打边筛；表头拖宽；类型下拉筛选。

**视觉**：gpui-kit token；浅色白底近黑字（19.8:1），暗色按系统（19.0:1）；主题**跟随系统**（`WindowAppearance` + `observe_window_appearance`）。

### 5.3 2026-11-21 七项修复（都已实测验收）

1. 数据一览条 + 排除重复/排除 Other 交互开关
2. 去控制台黑框（GUI 子系统 + 诊断参数 AttachConsole）
3. 右键闪退修复：`&label[..8]` 字节切片切断中文 → 索引 id（**教训：Rust 字符串截断必须 char 边界**）
4. 设置面板排版（overflow_y_scroll 滚动）+ 点外部自动关闭
5. 扫描/整理按钮同级高对比
6. 打开位置 0xc0000142 兜底（五路回退 + 自动清弹窗）
7. 明暗主题跟随系统

### 5.4 GPUI（gpui-pre 0.3.12）API 备忘（继续开发前先看）

- `Context::spawn` 闭包是 `AsyncFnOnce(WeakEntity<T>, &mut AsyncApp)` **两参**：`cx.spawn(async move |this, cx| …)`
- `overflow_y_scroll` 在 `StatefulInteractiveElement` 上——链上必须先 `.id()`
- `MouseButton::Right`（不是 Secondary）；双击用 `click_count>=2`；拖拽 `on_drag`+`on_drag_move`（`DragMoveEvent<T>` 要标注泛型）
- `window.focus(&handle, cx)` 两参；`observe_window_appearance` 监听系统主题
- 闭包 `move` 捕获冲突 → 预克隆（`let this_bl = this.clone();`）
- `Pixels` 与 f32 混算要显式转：`let x: f32 = e.event.position.x.into();`
- 禁 let-chains（Rust 2024）→ 嵌套 if

---

## 6. 构建指南

**铁律：工具链全部在 Docker 里，宿主机不装 rustc。Docker 命令必须走 PowerShell 走**（Git Bash 的 MSYS 会把 `-w /src` 路径转换搞坏）。

```powershell
cd B:\Documents\deepseek-harness\default-workspace\kontakt8-hang\serum-org-project\serum_org_rs
pwsh -ExecutionPolicy Bypass -File .\build-gpui.ps1      # GPUI 主程序（增量约 65s）
pwsh -ExecutionPolicy Bypass -File .\docker-build.ps1     # 其余 bin（CLI/Slint/egui/nwg）
```

- 镜像：`serum-org-builder`（`Dockerfile` = rust:bookworm + gcc-mingw-w64-x86-64）；cargo 缓存卷 `serum_org_cargo_registry`
- 目标：`x86_64-pc-windows-gnu` + `+crt-static`（产出 exe 仅依赖系统 DLL，7.6 MB 单文件）
- **GPUI shader 补丁**（构建关键）：`vendor-gpui-pre-windows\` 是打了补丁的 gpui-pre-windows——build.rs 改为拷贝预烘焙 shader 字节码 `shaders_bytes_pregen.rs`（16 常量 346.9KB，fxc 离线烘焙），移除 windows-registry build 依赖；`Cargo.toml` 里 `[patch.crates-io]` 指向它。没有它 Windows 交叉编译过不了（host-cfg 门控拿不到 fxc.exe）。`gpui_spike\gen-shaders.ps1` 是当年生成字节码的脚本（已烘焙进 vendor，构建时不需要）。
- 两个构建脚本会把产物 exe 拷到**工程上级目录**（即 `serum-org-project\` 根），与本文件夹布局一致，**移动工程后无需改脚本**。

---

## 7. 测试与验收

```text
serum-org-gui-gpui.exe --selftest              15 项逻辑自检（含明暗对比度 19.8:1 / 19.0:1），秒级
serum-org-gui-gpui.exe --scan-probe            真实磁盘冷扫，打印全部基线数字 + Top12 + melo/Surge + 回归 8 条（约 2 分钟）
serum-org-gui-gpui.exe --verify                开窗 2.5s 自动退出（GUI 冒烟）
serum-org-gui-gpui.exe --open-test <目录>       打开文件夹链路诊断（无界面，写打开目录日志.txt）
serum-org.exe --help / <参数>                   CLI 交叉回归
```

- **UI 实测**（合成点击，坐标须先像素测量）：`python tests\ui_flow_test.py` 等。注意：**必须在同一个 Python 进程内完成 启动→交互→截图→关进程 全流程**（bash 工具命令结束会回收进程树，跨命令窗口必死）。
- 验收截图见 `test-artifacts\final-ui\`（主界面/扫描后/右键菜单/设置面板/点外部关闭）。
- 打开目录动作日志写在 **exe 同目录** 的「打开目录日志.txt」。

---

## 8. 已知问题：打开文件夹偶发系统弹窗（未解，已外包）

完整技术总结在 **`打开文件夹弹窗问题总结.md`**（给外部 AI 的材料，含最小复现代码与实测对照表）。摘要：

- **现象 A**：`explorer.exe` 启动偶发 **0xC0000142**（3~8 次中 1 次）并弹系统「应用程序错误」框。已排除：环境块超限（最小环境仍复现）、SetErrorMode（压不住）、路径格式、交互状态。
- **现象 B**：`ShellExecuteW/ExW` 对**文件夹**目标在本进程稳定 ACCESS_DENIED(5)，同一会话 Python 相同调用成功（HINSTANCE=42）；对 exe 目标正常。疑与 mingw+static+gpui 链接的进程状态有关。
- **程序侧现状（兜底已做）**：五路回退 `SHOpenFolderAndSelectItems`(无进程) → `ShellExecuteW` → `ShellExecuteExW` → `CreateProcess explorer` → `cmd start`(NO_WINDOW)；某路失败下一路兜底；后台线程 EnumWindows 自动关「Application Error」弹窗（实测能清掉）。日常使用不受阻断。
- **用户已明确**：此问题总结换别的 AI 问，**不要再花时间纠缠**。

---

## 9. 环境坑清单（新会话必读，都是踩过的）

1. **Docker 命令必须走 PowerShell**，Git Bash 的 MSYS 路径转换会破坏 `-w /src`。
2. **Bash 工具命令结束回收整个进程树**：跨命令的 GUI 窗口必死；UI 自动化要在单个 Python 脚本里闭环。启动分离进程用 `subprocess.Popen(creationflags=0x8|0x200)`。
3. **MSYS 会把命令行反斜杠路径转成正斜杠**（如 `--open-test 'E:\Sample Pack'` 到程序里变 `E:/Sample Pack`）；`ILCreateFromPathW` 对正斜杠路径返回 NULL。
4. **rfd 0.15** 必须 `default-features=false, features=["common-controls"]`，否则 `pick_folder()` 静默返回 None（"浏览"按钮失效）。
5. **Rust 字符串字节切片切断多字节字符会 panic**（`&label[..8]` 切"📂 打开…"）→ 用索引/chars。
6. PowerShell 5.1 `Start-Process` 在本机因 `HTTPS_PROXY` 环境变量重复键报错 → 弃用。
7. Pillow 截屏 API 是 `ImageGrab.grab()`（不是 `screenshot()`）。
8. 环境块已 ~51KB（CODEBUDDY_MCP_CONFIG 一项 11KB），逼近 CreateProcess 32KB 极限——spawn 子进程失败时考虑这个。
9. gpui 合成点击**必须先像素测量按钮 bbox**（实测：白色扫描按钮 x=191-286，目录设置中心 x≈545），目测坐标会偏 60~150px。
10. 窗口标题 = 「Serum 音色整理」，EnumWindows 按标题找窗口裁剪截图。
11. **并行会话干扰**：`..\serum-gpui\` 是另一会话的 v2 设计稿；曾把它的设计误当用户需求改过界面，被用户纠正回 v1。**用户要的是 v1 布局**。
12. 扫描慢是磁盘瓶颈不是 UI：冷扫 99~115s（exFAT 机械盘），热缓存 ~1.4s。

---

## 10. 用户硬性要求与协作偏好

1. **界面 = v1 布局**（工具栏/数据条/左厂牌栏/类型下拉/5 列表/状态栏/居中设置面板）。改界面前先给用户确认，不要自作主张换风格。
2. **基线数字不可变**，分类规则逐字一致（见 §4）。
3. **构建工具链全在 Docker**；工具链缺东西给下载地址让用户手动下载。
4. **产物不覆盖旧版**：GPUI 是独立 bin，`gui.rs`（egui）/ `slintui.rs`（Slint）保留不动。
5. 视觉基线参考 gpui-kit token；对比度必须过硬（浅色 ≥19:1 正文）。
6. **结论带硬证据**（数字/命令/路径/像素统计），不要"应该可以"。
7. 每个改动留可回滚路径；交付物双击就能用。
8. 中文回答。
9. 主题跟随系统明暗（2026-11-21 新增要求）。

---

## 11. 待办 / 建议下一步

| 优先级 | 事项 | 备注 |
|---|---|---|
| — | 打开文件夹弹窗根因 | 用户拿 `打开文件夹弹窗问题总结.md` 问外部 AI，等结论再改 `win.rs` |
| 低 | `--verify` GUI 冒烟可增强（截图比对） | 现在只开窗 2.5s 退出 |
| 低 | 整理完成的结果弹窗（现在只写 整理结果.txt + 状态条） | 上代遗留需求 |
| 低 | 确认不再回滚后可删 nwg/eframe 依赖与 `winui.rs`/`gui.rs` | 用户未要求，别主动删 |
| 低 | 冷扫性能（磁盘瓶颈） | 已有 serde 缓存机制，空间不大 |

---

## 12. 参考资料

- `项目交接提示词.md` —— 产品描述、分类规则全文、Slint 时代验收记录（注意 §1 标注的两处过时）
- `serum_org_rs\README.md` —— 工程构建细节（含「1.5 倍缩放为什么不会糊」）
- `B:\Downloads\Compressed\gpui-kit-main\gpui-kit-main\` —— UI 视觉参考（crates\base\src\theme_tokens.rs 是 token 来源）
- `test-artifacts\final-ui\` —— GPUI 版最终界面截图（v1 布局长相以此为准）
- `dev-history\gpui_spike\README.md` + `gen-shaders.ps1` —— GPUI 交叉编译 shader 补丁的来龙去脉

（完 —— 有疑问先查本文，再查 README，再看源码注释。）
