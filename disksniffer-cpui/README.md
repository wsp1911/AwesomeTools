# DiskSniffer（CPUI）

用 [CPUI 0.4.3](https://github.com/DEEIX-AI/cpui) 的 CPU 画布绘制磁盘占用树图，配有目录列表和全树搜索。无需 Node.js、WebView 或 GPU 渲染后端。

## 首次运行

面向 macOS、Windows 和 Linux 桌面。在 Apple Silicon Mac 上完成了构建和主要交互验证。请安装 Rust 1.100 或更新的稳定版和系统编译工具，保留仓库的 `shared/` 目录。Linux 需要桌面会话和中文字体，文件定位用到 `xdg-open`，选择目录可使用桌面门户、Zenity 或 KDialog。

在本目录执行以下命令。首次运行时 Cargo 会下载依赖。

```sh
cargo run --release --locked
# 也可以指定启动后立即扫描的目录
cargo run --release --locked -- ../shared
```

## 操作

- 拖入一个文件夹、点击「浏览」或输入目录路径按回车。扫描时可以查看进度，点「停止扫描」或按 Esc 取消。取消或失败会保留上次结果。
- 色块面积表示文件的实际磁盘占用。目录按占用最大的文件类型着色。悬停查看路径和大小，点击目录标题或未展开的文件夹进入下一级。点面包屑跳转，按 Backspace 返回上级。输入框获得焦点时 Backspace 编辑文本。
- 树图聚合较小的项目。点击「其他」色块进入对应目录的完整列表。列表按占用从大到小排列，显示当前目录占比，也能查看零字节文件。超大目录会按需加载完整子项数据，只有可见行参与渲染。
- 左侧统计和最大文件排行覆盖整个扫描范围。右上角输入名称并回车可跨目录搜索，按大小最多返回 500 个有磁盘占用的匹配项。点击文件进入所在目录并选中，点击文件夹进入该目录。Esc 清除搜索。
- 右键可定位、复制路径或移到系统回收站。Linux 定位时打开父目录。移到回收站前需确认完整路径，扫描根目录受保护。macOS 使用原生文件管理接口，若废纸篓没有「放回」选项，可将文件拖出恢复。
- 扫描跳过符号链接和 Windows 联接点，硬链接只计算一次。结果是扫描时的快照，外部文件变化后请重新扫描。移入回收站只更新扫描范围的占用，实际磁盘剩余空间可能不变。

## 构建

```sh
cargo build --release --locked
```

产物为 `target/release/disksniffer-cpui`，Windows 下带 `.exe` 后缀。macOS 可运行 `./package-macos.sh` 生成 `target/release/DiskSniffer CPUI.app`。打包脚本复用仓库中的 `disksniffer/src-tauri/icons/icon.icns`，使用本地临时签名，未公证。

## 校验

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo test --manifest-path ../shared/disksniffer-desktop/Cargo.toml
```

手动校验时准备含嵌套目录、空文件和可丢弃文件的临时目录。验证拖入和选择目录、扫描取消、树图下钻、返回、列表、跨目录搜索和定位。仅用临时文件测试回收站，分别取消和确认，核对文件数及父目录大小。

## 代码结构

- `src/main.rs` 处理窗口、输入、任务和确认对话框，与 GPUI、NSH 共用的 `../shared/disksniffer-desktop/src/model.rs` 管理扫描任务、目录缓存和回收站操作。
- `src/view.rs` 绘制侧栏、导航和虚拟列表，`src/map.rs` 绘制树图并处理鼠标命中。
- 五个版本通过相对路径依赖 `../shared/disksniffer-core`，共用扫描、索引和查询。egui、CPUI、GPUI 和 NSH 还共用 `../shared/disksniffer-desktop` 的树图布局、格式化及文件管理器操作。
