# AwesomeTools

AwesomeTools 收录了桌面工具、浏览器扩展和即开即用的轻量工具。按下面的使用场景选择工具，点击名称可查看操作说明、快捷键和平台要求。

## 工具与用法

| 工具 | 适合做什么 | 第一次使用 |
| --- | --- | --- |
| [DiskSniffer](disksniffer/README.md) | 用树图查看磁盘实际占用，通过列表或全树搜索定位大文件 | 把文件夹拖进窗口，点击大色块逐层查看，在右键菜单中定位文件。 |
| [DiskSniffer（egui）](disksniffer-egui/README.md) | 使用同一扫描内核，通过纯 Rust 桌面界面浏览树图 | 输入目录路径并回车，查看侧栏的最大文件排行，按 Backspace 返回上级。 |
| [DiskSniffer（CPUI）](disksniffer-cpui/README.md) | 用 CPU 绘制磁盘占用树图，切换列表或搜索全部目录 | 选择文件夹，点击色块下钻，或在右上角输入文件名并回车。 |
| [DiskSniffer（GPUI）](disksniffer-gpui/README.md) | 用 GPU 加速的树图和虚拟列表浏览磁盘占用 | 拖入文件夹，点击目录下钻，或搜索文件名并跳到所在目录。 |
| [DiskSniffer（NSH）](disksniffer-nsh/README.md) | 用 Native Shell 的原生桌面控件和画布查看磁盘占用 | 拖入文件夹，点击「其他」查看完整列表，或搜索名称跳到对应文件。 |
| [FileDeck](filedeck/README.md) | 在多个面板和标签页之间浏览、预览和复制文件 | 在左右面板打开源目录和目标目录，选中文件后复制，切换到目标面板粘贴。macOS 还可在[系统集成](filedeck/README.md#让其他应用通过-filedeck-打开文件夹)中设置默认文件浏览器。 |
| [FileDeck（CPUI）](filedeck-cpui/README.md) | 用 CPU 绘制 FileDeck 的多面板界面，支持多标签、搜索、预览和批量文件操作 | 在左下角切换布局，拖动文件跨栏移动，右键选择文件操作。 |
| [Clipboard](clipboard/README.md) | 在 Windows 托盘保存和置顶复制过的文本 | 复制几段文字，按 Ctrl+Shift+V 打开历史，选中一条按 Enter，再到目标窗口粘贴。 |
| [Payroll 工资单](payroll/README.md) | 记录每月工资、五险一金和扣税，查看滚动区间的到手合计 | 到手金额留空即可自动计算，填好月份和金额后回车保存。 |
| [QuickKit 随手工具箱](quickkit/README.md) | 还原日志或文本中的换行、引号和其他转义字符 | 双击本地的 `quickkit/text-unescape.html`，在左栏粘贴文本。 |
| [Repoman 仓库管家](repoman/README.md) | 克隆和分组管理 Git 仓库，查看远端变化并快进更新 | 在「添加仓库」中选择本地仓库或从链接克隆，点「刷新远端」查看落后数，再选择要更新的仓库或分组。 |
| [VideoSeek](videoskip/README.md) | 在 Chrome 的 HTML5 视频中按步长或时间点跳转 | 按 Shift+→ 前进一个步长（默认 30 秒），或按 Shift+G 输入 `1:30` 跳到 1 分 30 秒处。 |

选择 DiskSniffer 版本时，可查看 [macOS 五版性能对比](docs/disksniffer-macos/README.md)，比较 Tauri、egui、CPUI、GPUI 和 NSH 的应用大小、内存、扫描耗时和渲染开销。

选择 FileDeck 版本时，可查看 [GPUI 与 CPUI 的 macOS 性能对比](docs/filedeck-macos/README.md)，比较启动、大目录加载、滚动、搜索、预览和批量复制。

## 获取与运行

可在 [GitHub Releases](https://github.com/wsp1911/AwesomeTools/releases) 按工具名和版本查找发布产物。也可以从源码运行。以下示例均从仓库根目录开始。

**QuickKit** 无需构建。单独下载 [文本反转义](quickkit/text-unescape.html) 的 HTML 文件即可用浏览器离线打开。

**Rust 桌面工具**使用 Cargo 启动。例如运行 FileDeck，可执行以下命令。首次构建所需的系统依赖见 [FileDeck 运行说明](filedeck/README.md#运行)。

```sh
cd filedeck
cargo run --release --locked
```

进入以下任一目录，也可用 `cargo run --release --locked` 启动对应工具： `clipboard/`（Windows）、`disksniffer-egui/`、`disksniffer-cpui/`、`disksniffer-gpui/`、`disksniffer-nsh/`、`filedeck-cpui/`、`payroll/` 和 `repoman/`。Repoman 还需要在 PATH 中能找到 `git`。

**DiskSniffer 的 Tauri 版**需要 Rust、Node.js、npm 和当前系统的 Tauri 桌面构建依赖。保留完整仓库目录，以便 Cargo 找到五个版本共用的扫描内核。

```sh
cd disksniffer
npm ci
npm run tauri dev
```

**VideoSeek** 可直接加载。在 Chrome 打开 `chrome://extensions`，启用「开发者模式」，点击「加载已解压的扩展程序」并选择仓库中的 `videoskip/` 目录。打开或刷新视频页面即可使用。

## 开发指南

每个工具在自己的目录中构建和校验。根目录没有统一的 Cargo 工作区或 npm 项目。下表命令均在对应目录内执行。

| 修改范围 | 开发与校验 |
| --- | --- |
| QuickKit | 用浏览器直接打开 HTML 文件，按 [QuickKit 校验步骤](quickkit/README.md#校验) 检查转换和复制。 |
| FileDeck（GPUI、CPUI） | 在 `filedeck/` 和 `filedeck-cpui/` 中分别运行 `cargo fmt --check`、`cargo test --locked` 和 `cargo clippy --locked --all-targets -- -D warnings`。修改 `shared/filedeck-core/` 时另按 [FileDeck 校验步骤](filedeck/README.md#校验) 测试共享内核。 |
| Clipboard、Payroll、Repoman | 运行 `cargo test` 和 `cargo clippy --all-targets`。Payroll 与 Repoman 还可运行 `cargo run --example preview` 生成界面预览。 |
| DiskSniffer（Tauri） | 安装 npm 依赖后，运行 `npm run check:rust` 检查内核与后端，`npm run check:treemap` 检查布局，`npm run build` 检查类型并构建前端。桌面打包使用 `npm run tauri build`。 |
| DiskSniffer（egui） | 在 `disksniffer-egui/` 运行 `cargo test --locked` 检查构建，并按工具文档校验共享布局。 |
| DiskSniffer（CPUI） | 在 `disksniffer-cpui/` 运行 `cargo fmt --check`、`cargo test --locked` 和 `cargo clippy --locked --all-targets -- -D warnings`。 |
| DiskSniffer（GPUI） | 在 `disksniffer-gpui/` 运行 `cargo fmt --check`、`cargo test --locked` 和 `cargo clippy --locked --all-targets -- -D warnings`。 |
| DiskSniffer（NSH） | 在 `disksniffer-nsh/` 运行 `cargo fmt --check`、`cargo test --locked` 和 `cargo clippy --locked --all-targets -- -D warnings`。 |
| DiskSniffer 共享库 | 修改 `shared/disksniffer-core/` 后校验全部五个版本。egui、CPUI、GPUI 和 NSH 还以相对路径引用 `shared/disksniffer-desktop/`，在该目录运行 `cargo test` 检查树图布局、命中和格式化。 |
| VideoSeek | 在 `videoskip/` 运行 `node tests/time-check.mjs`。改动扩展后，在扩展管理页重新加载，再刷新视频页面验证按键。 |

仓库结构、新增工具、版本发布和 AI 协作约定见 [AGENTS.md](AGENTS.md)。

## 许可

[MIT](LICENSE) © 2026 wsp1911
