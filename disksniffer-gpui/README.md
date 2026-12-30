# DiskSniffer（GPUI）

用 GPU 加速的树图查看文件和目录的实际磁盘占用。界面使用与 FileDeck 相同的 GPUI Kit 0.13，包含文件类型统计、最大文件排行、虚拟列表和全树搜索。

## 首次运行

请安装 Rust 1.100 或更新的稳定版，保留仓库中的 `shared/` 目录。首次构建由 Cargo 下载依赖。

- macOS 上安装 Xcode 命令行工具。已在 Apple Silicon Mac 上验证构建和主要交互。
- Windows 目标使用 MSVC 工具链和 Windows SDK。
- Linux 需要图形桌面、适用的 GPU 驱动、中文字体和 `xdg-open`。Windows 和 Linux 尚未实机验证。

在本目录运行以下命令，或把要扫描的目录作为第一个参数传入。

```sh
cargo run --release --locked
cargo run --release --locked -- ../shared/disksniffer-core/src
```

## 使用

- 拖入文件夹、点击「浏览」，或输入路径后按回车。扫描时可以查看进度，按 Esc 或点击「停止扫描」取消。取消或失败会保留上次结果。
- 树图面积表示磁盘占用，目录颜色取决于占用最多的文件类型。点击目录标题或文件夹色块进入目录，点击上方路径跳转。输入框外按 Backspace 返回上一级。
- 点击「其他」查看对应目录的完整列表，包括零字节文件。大目录按需加载子项，只渲染可见行。左侧类型统计和最大的 10 个文件覆盖整个扫描范围。
- 在右上角输入名称并按回车，按占用从大到小显示最多 500 个非零占用的匹配项。点击匹配文件可跳到所在目录并选中该行。按 Esc 退出搜索。
- macOS 使用 ⌘L 聚焦路径、⌘F 聚焦搜索、⌘Q 退出。其他系统用 Ctrl+L 和 Ctrl+F 聚焦路径和搜索。
- 右键可定位文件、打开文件夹、复制完整路径或移到系统回收站。Linux 定位时打开父目录。移到回收站前会显示完整路径并要求确认，扫描根目录受保护。macOS 废纸篓若没有「放回」选项，可以拖出文件恢复。

扫描跳过符号链接和 Windows 联接点，硬链接只计一次。结果是扫描时的快照。外部文件变化后请重新扫描。移到回收站会更新扫描结果，磁盘可用空间可能保持不变。

## 构建

```sh
cargo build --release --locked
```

产物为 `target/release/disksniffer-gpui`，Windows 下带 `.exe` 后缀。macOS 在本目录运行 `./package-macos.sh` 生成 `target/release/DiskSniffer GPUI.app`。打包脚本复用 `../disksniffer/src-tauri/icons/icon.icns`，仅做本地临时签名，未公证。

## 校验

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo test --manifest-path ../shared/disksniffer-desktop/Cargo.toml
```

GPUI 窗口测试覆盖视图切换、目录进退、搜索结果跳转和路径编辑。手动校验时，用含中文子目录、空文件和可丢弃文件的临时目录，测试拖入、选择目录、扫描取消、树图下钻、列表滚动、全树搜索和系统定位。仅用临时文件分别取消和确认移到回收站，核对父目录占用与文件数。

## 代码结构

- `src/main.rs` 管理 GPUI 窗口、输入、后台任务和确认对话框。`src/view.rs` 绘制树图、虚拟列表、侧栏和导航。
- 五个版本通过相对路径依赖 `../shared/disksniffer-core`，共用扫描、索引和查询。
- egui、CPUI、GPUI 和 NSH 共用 `../shared/disksniffer-desktop` 的树图布局、格式化及文件管理器操作。CPUI、GPUI 和 NSH 还共用其中的 `src/model.rs`，负责目录缓存、扫描任务和回收站操作。
