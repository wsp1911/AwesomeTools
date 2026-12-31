# FileDeck（CPUI）

使用 [CPUI](https://github.com/DEEIX-AI/cpui) 在 CPU 上绘制的多面板文件管理器。布局、文件操作和快捷键沿用 [GPUI 版 FileDeck](../filedeck/README.md)。

## 首次运行

安装 rustup 和系统编译工具，使用本目录的 Rust 工具链（最低 1.100）。macOS 需要 Xcode Command Line Tools。Windows 推荐 MSVC 和 Windows SDK。Linux 需要桌面环境、中文字体、pkg-config 和 GLib/GIO 开发包，打开文件使用系统默认应用。

保留仓库中的 `shared/` 和 `filedeck/`。在 `filedeck-cpui/` 下执行以下命令，首次运行时 Cargo 会下载依赖。

```sh
cargo run --release --locked
```

首次启动时，左栏打开工作目录，右栏打开 FileDeck 设置中的新标签目录，默认是主目录。也可以运行 `cargo run --release --locked -- ../shared`，在左栏打开指定目录。下次启动恢复上次的布局、标签、选区、排序、预览和窗口大小。

## 操作

详细步骤和快捷键见 [FileDeck 使用说明](../filedeck/README.md#使用)。macOS 使用 ⌘，Windows 和 Linux 使用 Ctrl。

- 左下角依次是设置、布局和全局搜索。布局可选单栏、左右、上下或四分栏。拖动分界线调整比例，双击复原。隐藏的面板保留标签。
- 当前面板的标签和路径栏使用主题强调色。单击上级目录名跳转，单击当前目录名或按 ⌘L 编辑路径。拖动标签到其他面板可移动标签。
- 用 ⌘1、⌘2、⌘3 切换图标、列表、紧凑视图。点击地址栏的眼睛按钮展开预览，在预览标题栏切换底部或右侧显示。
- 按住 Shift 连选、⌘ 点选，或从空白处拖动框选。将文件拖到另一面板可移动文件。复制使用 ⌘C 和 ⌘V。按 F2 原地重命名，删除需要确认。
- 右键文件可设置颜色标签、选择打开方式、压缩或解压。右键文件夹、目录标签或文件区空白处可在对应目录内搜索。单击搜索结果会打开新标签。
- 在设置中调整语言、主题、背景图片、字体、侧栏和搜索方式。更换字体族并保存时，CPUI 会重建原生窗口并保留当前工作区。

## 构建

```sh
cargo build --release --locked
```

生成 `target/release/filedeck-cpui`，Windows 下带 `.exe` 后缀。在 macOS 上也可以打包并打开本地临时签名的应用。

```sh
./package-macos.sh
open "target/FileDeck CPUI.app"
```

## 与 GPUI 版的关系

- 两个版本各自维护 Cargo 清单和锁文件，通过路径依赖共用 [文件操作和工作区模型](../shared/filedeck-core/src/lib.rs)。CPUI 版的[视图](src/view.rs)处理输入和虚拟列表，[后台任务](src/jobs.rs)负责扫描目录、监听变化、解码预览和执行文件操作。构建 CPUI 版无需编译 GPUI。
- 共用[中英文文案](../filedeck/locales/ui.yml)、[应用图标](../filedeck/assets/filedeck.svg)和[桌面资源与打包脚本](../shared/filedeck-desktop/)。两个版本使用不同的 macOS 应用标识。打包后可在「设置 → 系统集成」选择是否作为文件夹打开程序或文件查看器，详见 [macOS 设置说明](../filedeck/README.md#让其他应用通过-filedeck-打开文件夹)。打包本身不改变默认应用。
- 系统配置目录下的 `FileDeck/settings.json`、`places.json` 和 `tags.json` 由两个版本共用。CPUI 版将布局和按文件夹记忆的视图保存在 `layout-cpui.json`，GPUI 版使用 `layout.json`。两个版本都操作真实文件。切换版本前请先退出当前版本，避免同时更改同一份收藏或标签。

## 校验

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

修改共享内核时还需运行 [FileDeck 的校验命令](../filedeck/README.md#校验)。[离屏测试](src/tests.rs)在临时目录中运行，可设置 `FILEDECK_SCREEN_DIR` 为现有目录保存测试截图。按 [GPUI 版的桌面检查步骤](../filedeck/README.md#校验)对照两个版本，在临时目录中重点检查以下操作。

1. 缩到最小窗口，切换多张标签，测试长文件名、路径编辑和中英文显示。滚动到大目录末尾，切换标签后返回，确认位置保留。
2. 多选后跨栏复制，再测试系统剪贴板与系统文件管理器互相粘贴。检查重名文件内容，确认原文件保留。
3. 两栏打开同一目录，在外部增删或重命名文件，确认两栏同步。关闭再打开，验证原有标签和选区恢复，同时检查 GPUI 版布局未变。
4. 切到四分栏，分别打开三种视图，拖动标签、列头分隔线和预览。搜索文件并从结果定位。验证设置保存、取消、按 Esc 和点击外部的行为。
5. 在 Windows 打开「此电脑」并刷新盘符。macOS 使用打包的应用验证外部打开目录和定位文件。更改默认程序后检查撤销和恢复。
