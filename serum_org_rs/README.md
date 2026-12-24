# serum-org 2.2 — Serum 预设扫描与整理（纯 Rust + Slint）

按**厂牌**和**包名**整理 Serum 1 / Serum 2 预设。
命令行和图形界面**都是 Rust**，没有任何 Python 依赖。
全部构建工具链封装在 Docker 内，宿主机不安装 Rust / mingw / CMake。

```
serum-org.exe            1.1 MB   命令行
serum-org-gui.exe       10.8 MB   图形界面 —— Slint 1.19（winit + 软件渲染器）
serum-org-gui-nwg.exe    0.9 MB   回滚版：native-windows-gui 1.0.13
serum-org-gui-legacy.exe 4.3 MB   回滚版：eframe / egui
```

---

## 命名约定（重要）

**`厂牌 - 包名` 是最省事的形式。** 例如：

```
Aubit - Flutter Vol. 1 Serum Presets
Lonely Studios - Horizons
Brighter Days - Future Bass Sample Pack
Surge Sounds - The Sky - Serum Presets
```

用 ` - `（空格-连字符-空格）分隔时，工具会：

- 厂牌 = 第一个 ` - ` 之前的部分
- 包名 = 整个文件夹名（不裁后缀）

不这么写也能认，只是要多靠词典和启发式。**不想改文件夹名也完全没问题**——
真正决定结果的是文件夹层级，命名只是加成：

1. 目录层级优先（`<产品目录>\<内容子目录>\*.fxp`，产品目录就是包名）
2. 厂牌词典匹配（630 个规范名 / 651 个别名）
3. `厂牌 - 包名` 拆分
4. 包名开头 1–3 个词

---

## 厂牌词典从哪来

| 来源 | 数量 | 说明 |
|---|---|---|
| ProducerLoops Sample Labels 全站 | 580 | 从 `robots.txt` 里的 `sitemap_uk_labels.xml` 抓，见下节 |
| 本机实际出现并人工确认的 | 约 70 | Aubit / Echo Sound Works / Surge Sounds / Lonely Studios / Brighter Days / Clouds / W.A. Production … |

合并去重后写入 [`src/brands.tsv`](serum_org_rs/src/brands.tsv)：
`规范名<TAB>规范化别名`，编译期 `include_str!` 直接打进 exe，运行时零 IO。

匹配规则：**出现位置最靠前优先，同位置取最长别名**。
所以 `Audentity Records` 与 `Audentity` 同时存在时不会分裂成两个厂牌。

### 为什么 ProducerLoops 网页打开是空白

实测（2026-11-20）：

```
GET https://www.producerloops.com/Sample-Labels/     → 200，body 0 字节
GET https://www.producerloops.com/robots.txt         → 200，1228 字节
DNS  www.producerloops.com → 198.18.2.10（本地代理 fake-IP）
```

不是网络问题，也不是被封：`robots.txt` 能正常返回。是站点的 HTML 页面本身
对非浏览器 UA 返回了空的 chunked body（`Server: cloudflare`，`Transfer-Encoding: chunked`）。
换 UA、加 Referer、`Accept-Encoding: identity`、放弃压缩都试过，HTML 依旧是 0 字节。

**绕法：走 sitemap。** `robots.txt` 里写着

```
Sitemap: https://www.producerloops.com/sitemap_uk_labels.xml
```

这个文件返回 121 KB 的完整厂牌 URL 清单（`https://www.producerloops.com/<Label>/`），
URL 里的连字符还原成空格就是厂牌名。比翻页抓 HTML 更全、更快。
（XML 里有个 `&atilde;` 未声明实体，标准 XML 解析器会报错，用正则取 `<loc>` 即可。）

---

## 两条归类轴

| 轴 | 依据 | 用途 |
|---|---|---|
| **厂牌 Brand** | 词典 + 命名约定 + 目录层级 | 「我只要 Aubit 的包」 |
| **包名 Pack** | 产品目录名 | 「一个包的预设放一起」 |

放置模式 `--mode` 六种：
`brand-pack`（GUI 默认）/ `kind-pack`（CLI 默认）/ `kind-brand` / `brand` / `pack` / `kind`。

```
E:\Serum_Organized\Aubit\Aubit - Flutter Vol. 1 Serum Presets\
E:\Serum_Organized\Lonely Studios\Lonely Studios - Horizons\
```

---

## 包名推断：四层规则

从预设文件所在目录往上走（最多 8 层，不越过扫描根）：

| 规则 | 说明 | 例子 |
|---|---|---|
| a | `X (内容类型)` 且 `X` 恰好等于父目录名 → 只是后缀，继续往上 | `Lonely Studios - Horizons (Serum Presets)` → `Lonely Studios - Horizons` |
| b | 纯容器名 → 继续往上 | `Presets` `Serum Presets` `_Basses_Sounds` `07 - Serum Presets` `Kit 01` |
| c | 只是「厂牌 + 内容词」，且**上一层是真正的产品目录** → 继续往上 | `Brighter Days - Presets` → `Brighter Days - Future Bass Sample Pack`<br>`Clouds - Serum Soundbank` → `Clouds - Future Bass Essentials`<br>`Horizons (Serum Presets)` → `Lonely Studios Horizons Melodic Dubstep Sample Pack` |
| d | 其余即包名 | — |

规则 c 的「上一层是产品目录」这个条件是必需的：`Bouncer - Serum Presets` 的上一层是
`Presets`（容器），所以它自己就是包名，不会被吞掉。

曲风目录（`Melodic Dubstep` / `Future Bass & Pop` / `Bass House`…）也判为容器，
否则会把曲风名当成包名。

后缀（` - Serum Presets` 之类）**不裁**，输出目录名与原始包文件夹一致。

验证样例：

```
E:\采样包\Sample Pack\Melodic Dubstep\AWAKE - Illenium Vol.2\
    AWAKE Vol.2 Illenium - Serum Presets\AWAKE Vol.2 - Illenium Key 5.fxp
  → 厂牌 = Illenium
  → 包名 = AWAKE Vol.2 Illenium - Serum Presets   ✔
```

---

## 去重：必须在「包内」

初版按 `(类型, 文件名, 大小)` 全局去重，Aubit 的 `Flutter Vol. 1 Serum Presets`
从 192 个文件被砍到 1 个——Aubit 把同一批预设同时放进了 `Chain-Pop` 和 `Flutter`，
191 个文件完全一致，全局去重留下路径较短的那份，Flutter 就被掏空了。

去重键改为 `(类型, 包名, 文件名, 大小)` 后 Flutter 恢复 192。

CLI `--dedupe pack|global|off`（默认 `pack`），GUI 有勾选框「跨包去重」。

---

## 界面（Slint 1.19）

```
┌ Serum 音色整理 ────────────────────────────────────────────────────────────┐
│ [▶ 扫描] [⤓ 整理 (12264)] [⚙ 目录设置] [字体: 大]   ☐ 包含非 Serum 的 .fxp   │
│ 15,552 个预设 · 350 个包 · 113 个厂牌        [搜包名/厂牌…            ]     │
├ 厂牌 113 ─────┬ 类型 │ 厂牌       │ 包名                    │ 预设 │ 大小 ─┤
│ ☑ Surge 1685  │ S1   │ Surge Snds │ Surge.Sounds.Tropical…  │  300 │ 23.7 MB│
│ ☑ Echo  2554  │ S1   │ Echo Sound │ Echo Sound Works Coda…  │  230 │728.8 MB│
│ ☐ Aubit 1929  │ S1   │ Disformity │ Disformity Future Bou…  │  201 │  2.3 MB│
│ …             │ …    │            │                         │      │        │
│ [全选][反选][清空]                                                          │
├───────────────┴──────┴────────────┴─────────────────────────┴──────┴────────┤
│ ████████████████████████████████████████████████ 100%                       │
│ 扫描完成 · 15552 个预设 · 350 个包 · 113 个厂牌 · 包内重复 1449             │
└─────────────────────────────────────────────────────────────────────────────┘
```

- 窗口 1600×1000，`Theme` 里集中定义所有尺寸/颜色，改一处全界面生效
- **列宽**：类型 80 / 厂牌 260 / 包名 弹性 / 预设 96 右对齐 / 大小 130 右对齐
- **搜索**：包名框按字符实时过滤（触发 `rebuild()` + ListView 刷新）
- **厂牌**：左侧列表带方框勾选，`全选 / 反选 / 清空`，勾选即过滤
- **双击整行** 打开包所在目录
- **右键**（整行任意位置）弹出四项菜单：
  1. 打开包所在位置
  2. 复制包路径（真的写系统剪贴板）
  3. 只看这个包
  4. 只看这个厂牌
- 「整理 (N)」只处理当前筛选结果；「演练」不写盘只算计划
- 「⚙ 目录设置」是独立窗口：扫描路径 A/B、输出目录、模式、演练开关

### 字体与配色

| 用途 | 字号 | 字重 |
|---|---|---|
| 标题「Serum 音色整理」 | 28px | 粗 |
| 表头 / 分区标题 | 21px | 粗 |
| 表格与列表正文 | 19px | 常规 |
| 底部状态栏 | 23px | 粗 |

字族**微软雅黑**（`Microsoft YaHei`），字色 `#000000`、底色 `#FFFFFF`
→ 对比 **21 : 1**（WCAG AAA 要求 7:1）。整个界面没有"中灰"，没有深色模式，
不读取系统主题。

「字体: 大」按钮在 正文 19/23px ↔ 行高 26/24 与 23/28px ↔ 行高 32/30
两档之间切换（想更省眼就点它）。

### 右键是怎么做到真能用的

egui 那代失效的根因是**事件被表格单元格和 Label 抢走**；Slint 这代不再依赖
控件内建菜单，而是：

1. 每个 `PackRowView` 里放一层 `TouchArea`，用 `pointer-event(ev)` 判
   `ev.button == PointerEventButton.right && ev.kind == PointerEventKind.down`
2. 命中就调 Rust 回调 `pack-right-pressed(row)`，记下这一行的 `Pack`
3. Rust 用 `GetCursorPos` 取真实鼠标屏幕坐标，把一个**独立的无边框
   Slint 窗口**（`ContextMenu`，272×170，`no-frame` + `always-on-top`）
   `show()` 到光标处，并做屏幕边界钳制
4. 四项菜单各自 `pick(idx)`；点背景 / Esc / 选中任意项都会 `hide()`

菜单不寄生在 ListView 里，所以列表滚动、虚拟化都不可能把它吃掉。
`--selftest` 实测链路：对 `serum-org-menu` 窗口 `PrintWindow` 成功
（272×170，近黑 1141 / 近白 40547），再命中第 2 项「复制包路径」，
回读剪贴板 == 期望目录（真实数据：`E:\Sample Pack\Purchase\Surge.Sounds.Tropical.House.(SCENE)-DISCOVER`）。

### 1.5 倍缩放为什么不会糊

软件渲染器**按物理像素栅格化字形**，不是先画 1× 再放大。`--fontshot`
实测（同一界面在 100% 与 `SLINT_SCALE_FACTOR=1.5` 下同屏抓图对比）：

| 文本 | 100% 墨迹框 | 150% 墨迹框 | 倍数 |
|---|---|---|---|
| 一（19px） | 2px 高 / 19px 宽 | 3px / 28px | 1.47× |
| 音（19px CJK） | 18px / 17px | 25px / 26px | 1.42× |
| 中英混排 19px | 18px / 199px | 27px / 298px | **1.50×** |
| 标题 28px 粗 | 27px / 111px | 40px / 166px | 1.48× |
| 状态条 23px 粗 | 22px / 244px | 33px / 365px | **1.50×** |

同时**纯黑核心占比从 76% 升到 81%**（核心/边缘灰阶比 3.18 → 4.44）——
位图放大只会让灰阶变多、核心占比掉下来，这里是反过来的，说明字形被重新
栅格化了一遍。

### 自检命令

```powershell
# 无头自检（演示数据，写 slint-selftest.txt + 5 张 bmp）
.\serum-org-gui.exe --selftest

# 真实数据自检（扫 E:\Sample Pack + E:\采样包，约 2 分钟）
.\serum-org-gui.exe --selftest --real

# 纯逻辑校验（不开窗口，写 slint-verify.txt）
.\serum-org-gui.exe --verify

# 字体取证：离屏渲染，量每个字号的墨迹行/列
.\serum-org-gui.exe --fontprobe

# 真实窗口字体取证（配合 $env:SLINT_SCALE_FACTOR=1.5 做缩放对比）
.\serum-org-gui.exe --fontshot
```

### 为什么从 egui / nwg 换到 Slint

> 两代 GUI 的老问题都给过结论，换框架不是"再试试"：
> - **egui**：拉丁字母默认 `Ubuntu-Light` 极细、`zoom_factor` 是整屏纹理放大、
>   表格单元格 `Sense::hover()` 吞掉右键、`ScrollArea::auto_shrink`
>   在自动定宽容器里回流 —— 四个坑都要靠补丁压，验一次回归一次。
> - **nwg 1.0.13**：`list_view` 的行事件在这台机器上实际不触发右键
>   （`WM_RBUTTONDOWN` 收不到），原生控件又没法统一字体尺寸。
> - **Slint**：`.slint` 是声明式 DSL，尺寸/颜色/字号写一次全部继承；
>   右键走自己的 `TouchArea` 事件，不依赖任何控件内建菜单；
>   渲染器是纯 Rust 软件光栅化，交叉编译 mingw 不碰 C++/Skia/GL。

---
## 命令行

```powershell
# 看有哪些厂牌
.\serum-org.exe brands "E:\Sample Pack"

# 全量扫描 + 厂牌统计
.\serum-org.exe scan "E:\Sample Pack" --brand_stats

# 只整理 Aubit / Lonely Studios
.\serum-org.exe organize "E:\Sample Pack" --brand aubit --out "E:\Serum_Organized" --mode brand-pack
.\serum-org.exe organize "E:\采样包" --brand "lonely studios" --out "E:\Serum_Organized" --mode brand-pack

# 厂牌清单写文件（每行一个）
.\serum-org.exe organize "E:\Sample Pack" --only-brands brands.txt --out "E:\Serum_Organized"

# 先演练
.\serum-org.exe organize "E:\Sample Pack" --brand aubit --out "E:\Serum_Organized" --mode brand-pack --dry-run
```

---

## 实测（2026-11-20）

| 项目 | 结果 |
|---|---|
| `E:\Sample Pack` | 13,823 预设 |
| `E:\采样包` | 1,729 预设 |
| 合计 | **15,552 预设 / 350 包 / 113 厂牌 / 包内重复 1,449** |
| 默认可见（排除非 Serum 与重复） | **12,264 预设 / 267 包** |
| 全量热扫描 | 108 s（冷）/ 1.4 s（热，纯磁盘瓶颈；`rebuild()` 0.01 s） |
| GUI 默认视图 | 267 包 / 12,264 预设 / 113 厂牌 |
| GUI 搜索「melo」 | 12 包 / 851 预设 |
| GUI 只看 Surge Sounds | 10 包 / 1,460 预设 |
| 勾「包含非 Serum」 | 377 包 / 14,103 预设 |

厂牌前 12：

| 厂牌 | 预设 |
|---|---|
| Echo Sound Works | 2,554 |
| Aubit | 1,929 |
| Surge Sounds | 1,685 |
| 未标注 | 828 |
| Dropgun Samples | 691 |
| StiickzZ | 635 |
| Production Master | 522 |
| Ghosthack | 480 |
| Lonely Studios | 411 |
| Disformity | 358 |
| Brighter Days | 304 |
| Bouncer | 293 |

「未标注」现在只剩 Sylenth 音色库、`Drop`/`Bank`/`Break` 这类占位目录——这是对的。

---

## 类型判定

每个文件只读前 32 字节，不解压：

| 特征 | 判定 |
|---|---|
| 前 9 字节 `XferJson\0` | Serum 2 |
| 前 4 字节 `CcnK` + 偏移 8 `FPCh`/`FBCh` + 偏移 16 `XfsX` | Serum 1 |
| 其他 | Other（Sylenth1 / Spire / HALion 等第三方 `.fxp`） |

`Other` 默认不参与整理（GUI 勾「包含非 Serum 的 .fxp」，CLI `--include-other`）。
macOS 的 `._xxx.fxp` 资源分支文件会被跳过，不算预设。

---

## 构建（只在 Docker 里）

```powershell
cd B:\Documents\deepseek-harness\default-workspace\kontakt8-hang\tools\serum_org_rs
pwsh -ExecutionPolicy Bypass -File .\docker-build.ps1
```

首次拉 `rust:bookworm` 并装 `gcc-mingw-w64-x86-64`，之后增量约 65 秒
（Slint 的 `.slint` 编译走 `build.rs` 里的 `slint_build::compile`，
改动界面后多一次代码生成）。
产物自动复制到 `..\`：`serum-org.exe`、`serum-org-gui.exe`、
`serum-org-gui-legacy.exe`，若存在也带上 `serum-org-gui-nwg.exe`。

Slint 依赖配置（软件渲染器是纯 Rust，不需要 C++ 和 Skia）：

```toml
[dependencies]
slint = { version = "1", default-features = false,
          features = ["compat-1-2", "std", "backend-winit", "renderer-software"] }

[build-dependencies]
slint-build = "1"
```

> 基础镜像必须 Rust ≥ 1.85。`rust:1.83` 会因 clap 4.6 要求 `edition2024` 而失败。

---

## GPUI 版（serum-org-gui-gpui）

原生 gpui 界面（视觉对齐 gpui-kit 浅色 token），与 egui 版功能一致、布局一致。
独立 bin，不覆盖 `gui.rs`（egui）与 `slintui.rs`（Slint）。

```powershell
pwsh -ExecutionPolicy Bypass -File .\build-gpui.ps1        # 增量
pwsh -ExecutionPolicy Bypass -File .\build-gpui.ps1 -Clean  # 全量
```

同 Docker 路线：镜像 `serum-org-builder`（rust:bookworm + mingw），
交叉编译 `x86_64-pc-windows-gnu` + `+crt-static`，增量约 65 秒。
产物：`target\x86_64-pc-windows-gnu\release\serum-org-gui-gpui.exe`（~7.5 MB，
导入表仅系统 DLL，无外部运行时）。

技术要点：

- 依赖 `gpui-pre 0.3.12`（crates.io 快照，API 同 Zed gpui）。
- `vendor-gpui-pre-windows/`：Windows shader 构建补丁——预烘焙 Direct3D
  着色器字节码（`shaders_bytes_pregen.rs`，16 常量 / 346.9 KB），
  绕过 windows-sys 下 `fxc.exe` 缺失问题，无需 Windows SDK / wine。
- `Cargo.toml` 里 `[patch.crates-io]` 把 `gpui-pre-windows` 指向补丁目录。
- rfd 文件选择框需 `features = ["common-controls"]`，否则静默返回 None。

开关与验证：

```powershell
.\serum-org-gui-gpui.exe --selftest    # 逻辑层 14 项断言（含对比度 19.8:1 / 4.7:1）
.\serum-org-gui-gpui.exe --verify      # 开窗冒烟，2.5 秒自动退出
.\serum-org-gui-gpui.exe --scan-probe  # 真实扫描打印基线数字（约 2 分钟）
```

---

## 源码结构

```
ui/app.slint            界面全部声明（~700 行）：Theme / PackRowView / 品牌行 /
                        右键菜单窗 / 目录设置窗 / 主窗 / 字体探针窗
build.rs                编译 app.slint（slint_build::compile）
src/
  lib.rs                模块导出
  types.rs              Kind / Rec / 分组键
  classify.rs           包名推断（容器 / 曲风 / 括号后缀）
  brand.rs              厂牌词典 + 命名约定 + 通用提取
  brands.tsv            厂牌数据（630 规范名 / 651 别名）
  scan.rs               遍历 / 类型判定 / 去重 / 垃圾文件过滤
  organize.rs           复制与目录规划（目标路径带 \\?\ 长路径前缀）
  state.rs              UI 无关状态层（AppModel / Msg / Act，GPUI 复用）
  theme.rs              gpui-kit 视觉 token（色板 / 字阶 / 间距 / 圆角）
  bin/cli.rs            命令行
  bin/slintui.rs        当前 GUI（Slint）+ 自检/取证
  bin/winui.rs          回滚 GUI（nwg）→ serum-org-gui-nwg
  bin/gui.rs            回滚 GUI（egui）→ serum-org-gui-legacy
  bin/gpuiui/           GPUI 版 → serum-org-gui-gpui
    main.rs               入口 / --selftest / --verify / --scan-probe
    app.rs                主界面（工具栏 / 厂牌栏 / 表格 / 右键 / 设置面板）
    text_input.rs         自定义文本输入（EntityInputHandler + IME）
    win.rs                Windows 集成（打开文件夹三级回退 / 剪贴板）
vendor-gpui-pre-windows/  gpui-pre-windows shader 补丁（见 GPUI 版一节）
build-gpui.ps1            GPUI 版 Docker 构建脚本
```

---

## 已知环境限制

受限令牌下**向盘符根目录**建文件夹可能返回 `拒绝访问 (os error 5)`：
`B:\`、`D:\` 根 ACL 是 `Authenticated Users:(M)`，受限令牌只匹配到 `Users:(RX)`；
`E:\` 是「所有用户完全控制」，正常。这不是程序缺陷。
遇到时用 `.\serum-org.exe probe <目录>` 一条命令确认。

