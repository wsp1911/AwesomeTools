# DiskSniffer（NSH）

使用 [Native Shell 0.11.1](https://github.com/longbridge/nsh/tree/v0.11.1) 的纯 Rust 界面分析磁盘占用。树图由 NSH Canvas 绘制，文件列表按可见范围渲染，目录选择、右键菜单和回收站确认使用系统控件。macOS 直接使用 AppKit 后端，无需 Node.js、WebView 或 NSH CLI。

## 首次运行

安装 Rust 1.100 或更新的稳定版，保留仓库中的 `shared/` 目录。Cargo 首次构建会下载依赖。

| 桌面平台 | 环境 | 验证情况 |
| --- | --- | --- |
| macOS 14+ | Xcode 命令行工具，AppKit | 已在 Apple Silicon 上验证主要交互 |
| Windows 10 1809+ | MSVC、Windows SDK，Win32 | 未实机验证 |
| Linux | GTK 4.14+ 开发库、pkg-config、桌面会话、中文字体和 xdg-open | 未实机验证 |

在本目录执行以下任一命令。

```sh
cargo run --release --locked
# 也可以在启动时指定扫描目录
cargo run --release --locked -- ../shared/disksniffer-core/src
```

## 使用

- 拖入文件夹、点击「浏览」，或输入路径按回车。扫描期间点击「停止扫描」或按 Esc 可取消，保留上次成功的结果。
- 色块面积表示实际磁盘占用。左侧显示整个扫描范围内的文件类型分布和最大的 10 个文件。悬停查看路径和大小，点击文件夹标题进入目录。点击路径导航或在输入框外按 Backspace 返回。
- 点击「其他」打开所属目录的完整列表，列表也能显示零字节文件。较大的目录按需加载全部直接子项。
- 在右上角输入名称按回车，跨目录搜索最多 500 个非零占用项目，按占用降序排列。点击匹配文件可进入所在目录并选中该行，按 Esc 清除搜索。macOS 使用 ⌘L 和 ⌘F 聚焦路径和搜索框，其他系统使用 Ctrl+L 和 Ctrl+F。
- 右键可定位、复制完整路径、打开文件夹或移到系统回收站。Linux 定位时打开父目录。移到回收站前会显示路径并要求确认，扫描根目录受保护。macOS 若没有「放回」选项，可从废纸篓拖出文件恢复。

扫描跳过符号链接和 Windows 联接点，硬链接只计一次。外部文件发生变化后需要重新扫描。移到回收站会更新扫描结果，磁盘可用空间可能保持不变。

## 构建

```sh
cargo build --release --locked
```

产物为 `target/release/disksniffer-nsh`，Windows 带 `.exe` 后缀。macOS 可运行 `./package-macos.sh` 生成 `target/release/DiskSniffer NSH.app`。脚本复用 `../disksniffer/src-tauri/icons/icon.icns`，使用本地临时签名，未公证。

## 校验

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo test --manifest-path ../shared/disksniffer-desktop/Cargo.toml
```

在临时目录中准备中文子目录、空文件和含 260 个非空文件的文件夹。测试选择、拖入、取消扫描、进入目录和返回。点击「其他」检查列表的项目总数和滚动，搜索中文名称并跳转。仅用可丢弃文件测试移到回收站，分别取消和确认，核对父目录大小。

## 代码结构

- `src/main.rs` 选择桌面后端并创建窗口，`src/explorer.rs` 负责导航、后台任务和文件操作。
- `src/ui.rs` 组织输入框、统计侧栏和虚拟列表。`src/map.rs` 使用两层画布，悬停时只更新高亮层。
- `../shared/disksniffer-core` 负责扫描、索引和查询。`../shared/disksniffer-desktop` 提供树图布局、命中测试、格式化和文件管理器操作。其中的 `model.rs` 与 CPUI、GPUI 共用，负责目录缓存、扫描任务和回收站操作。
