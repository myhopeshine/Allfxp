# Allfxp — Serum & Sylenth1 音色预设整理工具

基于 **Rust + GPUI (`gpui-kit`)** 构建的高性能 Windows 桌面音色库整理工具。自动递归扫描散落在各级采样包目录中的 **Serum 1 / Serum 2 / Sylenth1** 预设文件（`.fxp` / `.fxb` / `.serumpreset`），精准识别厂牌与采样包归属、包内去重，并一键整理输出为清晰的目录树。

---

## 核心特性

- **多合成器识别**：
  - **Serum 1**（`S1`）：`CcnK` + `FPCh` + `XfsX`
  - **Serum 2**（`S2`）：`XferJson\0`
  - **Sylenth1**（`SY1`）：`CcnK` + `FPCh` / `FBCh` / `FxCk` / `FxBk` + `syl1`（同时支持单音色 `.fxp` 与整套音色库 `.fxb`）
  - **其他**（`OT`）：Cthulhu、HALion、LFO Tool 等其他 `.fxp`（可按需勾选包含或排除）
- **智能厂牌与包名归类**：
  - 内置 **631 个规范厂牌 / 653 条别名**（`brands.tsv` / `厂牌字典_全量.tsv`），自动归并同一厂牌的不同命名变体（如 `Surge.Sounds.xxx` / `Surge Sounds - xxx`）。
  - 基于 **Aho-Corasick 自动机** 实现零堆分配毫秒级厂牌匹配。
  - 智能回溯目录层级跳过通用容器文件夹（如 `Presets`、`Sylenth1`、`Bass`、`Kit 01` 等），保留原始采样包完整名称。
- **极速扫描与增量缓存**：
  - Windows 原生 `FindFirstFileExW`（`FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`）枚举文件，零额外 `stat` 系统调用。
  - 通过 `IOCTL_STORAGE_QUERY_PROPERTY` 自动检测机械硬盘（HDD）与固态硬盘（SSD），自适应并发度避免机械盘磁头抖动。
  - 持久化增量缓存（`serum-org-scan-cache.json`）：按 `(path, size, mtime)` 跳过未修改文件的磁盘头读取，**15,000+ 预设二次扫描 < 1 秒**。
- **现代化 GPUI-Kit 双主题界面**：
  - 自绘无边框 `TitleBar`，支持 **暗黑 / 白天 / 跟随系统** 一键切换与持久化。
  - 可拖拽调节左右分栏、三列对齐的厂牌筛选侧栏、顶部类型药丸筛选、可点击排序的表头、右键菜单（打开位置 / 定位高亮文件 / 复制路径 / 只看此包 / 只看此厂牌）与侧滑设置抽屉。
- **无弹窗可靠打开目录**：
  - 在独立 STA 线程通过零子进程 Shell COM（`SHOpenFolderAndSelectItems` / `IShellDispatch::Open`）打开资源管理器并支持高亮选中预设文件；兜底 `CreateProcessW` 绑定 `JobObject` 阻断 `0xC0000142` 硬错误弹窗。

---

## 界面预览

### 暗黑模式（主界面）
![暗黑模式主界面](docs/screenshots/dark-main.png)

### 白天浅色模式
![浅色模式主界面](docs/screenshots/light-main.png)

### 目录与高级设置抽屉
![设置侧滑抽屉](docs/screenshots/settings-sheet.png)

---

## 快速开始

### 直接使用（免安装）

下载仓库根目录的 **`serum-org-gui-gpui.exe`**（单文件免依赖，双击即可运行，无控制台黑框）：

1. 点击右上角 **⚙ 设置**（或工具栏 **目录设置**），添加你的采样包源目录与输出目录，选择放置方式（默认 `厂牌 / 包名`）。
2. 点击 **▶ 扫描**（首次全量读取文件头后自动建立增量缓存；后续点击 **刷新** 图标可强制忽略缓存重扫）。
3. 可在左侧勾选厂牌、顶部切换 `Serum 1` / `Serum 2` / `Sylenth1` 类型标签、或在搜索框实时过滤。
4. 建议先开启 **演练模式** 预览计划数量，确认无误后关闭演练模式点击 **整理** 输出目录树。

> **注意**：请勿将 `serum-org-gui-gpui.exe` 放在带有 Windows `Low Mandatory Level`（低完整性级别）的受限沙盒目录下直接双击运行，否则系统可能拦截 WinSxS/Shell 初始化。放到桌面或常规磁盘目录即可正常使用。

### 6 种目录放置模式

| 模式 | 目录结构示例 |
|---|---|
| `brand-pack`（默认） | `<输出目录>\<厂牌>\<包名>\<预设>` |
| `kind-pack` | `<输出目录>\<Serum 1 \| Serum 2 \| Sylenth1>\<包名>\<预设>` |
| `kind-brand` | `<输出目录>\<类型>\<厂牌>\<预设>` |
| `brand` | `<输出目录>\<厂牌>\<预设>` |
| `pack` | `<输出目录>\<包名>\<预设>` |
| `kind` | `<输出目录>\<类型>\<预设>` |

---

## 命令行与诊断参数

`serum-org-gui-gpui.exe` 内置无头诊断入口（在终端下自动回接控制台输出）：

```powershell
# 逻辑层、Sylenth1 识别与明暗对比度自检
.\serum-org-gui-gpui.exe --selftest

# 真实磁盘扫描基线复验（打印冷扫与增量缓存二次扫描耗时）
.\serum-org-gui-gpui.exe --scan-probe

# GUI 启动冒烟测试（开窗 2.5s 后自动退出）
.\serum-org-gui-gpui.exe --verify

# 打开文件夹链路诊断与连续压测（日志写入同目录 打开目录日志.txt）
.\serum-org-gui-gpui.exe --open-test "E:\Sample Pack"
.\serum-org-gui-gpui.exe --open-stress "E:\Sample Pack" 10
```

另附纯命令行版本 **`serum-org.exe`**（支持 `scan` / `organize` / `brands` / `probe` 子命令）：

```powershell
.\serum-org.exe scan "E:\Sample Pack" --kind sylenth1 --packs
.\serum-org.exe organize "E:\Sample Pack" --out "E:\Serum_Organized" --mode brand-pack --dry-run
```

---

## 从源码构建（Docker 交叉编译）

本项目所有工具链封装在 Docker（`rust:bookworm` + `mingw-w64`）中，宿主机无需安装 Rust：

### 前置准备
1. 启动 Docker Desktop。
2. 准备 [`gpui-kit`](https://github.com/longbridge/gpui-kit) 源码目录（配套 `gpui-pre = 0.3.12`），并在构建时通过 `-GpuiKitDir` 指定路径。

### 编译命令（PowerShell）

```powershell
cd serum_org_rs

# 构建 GPUI 主程序（产物自动输出到仓库根目录 serum-org-gui-gpui.exe）
pwsh -ExecutionPolicy Bypass -File .\build-gpui.ps1 -GpuiKitDir "B:\Downloads\Compressed\gpui-kit-main\gpui-kit-main"

# 构建纯命令行版等其他二进制（serum-org.exe）
pwsh -ExecutionPolicy Bypass -File .\docker-build.ps1
```

> 说明：`serum_org_rs/vendor-gpui-pre-windows/` 包含了预烘焙的 DirectX HLSL 字节码补丁，解决了 Linux 容器交叉编译 Windows GPUI 时无法调用 `fxc.exe` 的问题。

---

## 仓库目录结构

```text
.
├─ README.md                        # 本说明文档
├─ serum-org-gui-gpui.exe           # 最新 GPUI 桌面端主程序（16.0 MB，双击即用）
├─ serum-org.exe                    # 纯命令行版（1.0 MB）
├─ 厂牌字典_全量.tsv                 # 631 家规范厂牌词典
├─ HANDOFF.md                       # 开发交接与架构备忘
├─ 打开文件夹弹窗问题总结.md         # 历史 0xC0000142 排查记录
├─ docs/screenshots/                # 实机界面截图（暗黑/浅色/设置）
├─ tests/                           # Python UI 自动化与诊断测试脚本
└─ serum_org_rs/                    # Rust 源码工程
   ├─ Cargo.toml / Cargo.lock
   ├─ Dockerfile / build-gpui.ps1 / docker-build.ps1
   ├─ vendor-gpui-pre-windows/      # GPUI Windows 预编译 shader 补丁
   └─ src/
      ├─ types.rs / classify.rs / brand.rs / cache.rs / scan.rs / organize.rs / state.rs / theme.rs
      └─ bin/
         ├─ cli.rs                  # 命令行入口
         └─ gpuiui/                 # GPUI-Kit 现代桌面界面实现
```
