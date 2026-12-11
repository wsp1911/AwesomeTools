# AwesomeTools 开发指引

本文件适用于整个仓库。开始修改前，先阅读目标工具的 README、依赖清单及相关源码，确认运行平台、入口和已有校验方式。

## 项目边界

- 每个顶层工具目录独立构建、测试和发布。在目标目录运行命令，沿用该工具的框架、锁文件与工具链设置。
- 两个 DiskSniffer 通过 Cargo 的相对路径依赖 `shared/disksniffer-core/`。扫描、索引和查询逻辑放在共享内核，Tauri 命令与 React 界面在 `disksniffer/`，egui 界面在 `disksniffer-egui/`。
- 新增工具时创建独立顶层目录，提供依赖清单和 README，写明用途、首次运行步骤、构建与校验命令，并在根 README 的工具表登记。仅在多个工具确实需要同一份实现时提取到 `shared/`，并记录依赖关系。

## 修改与验证

- 以受影响工具 README 中的「校验」为入口。FileDeck 使用目录内固定的 Rust 工具链。修改界面文案时同步维护 `filedeck/locales/ui.yml` 中的中英文文本。
- 修改共享扫描内核时，在 `disksniffer/` 运行 `npm run check:rust`（包含内核单测与 Tauri 后端测试），再在 `disksniffer-egui/` 运行 `cargo test`，验证两个调用方。
- 桌面交互按工具 README 的步骤在相应系统验证。修改托盘或全局热键时检查 Clipboard 的唤出与收起。修改 VideoSeek 时重新加载扩展并刷新视频页面。交付时说明已运行的检查和仍需实机验证的部分。
- 用户可见的功能、快捷键、运行或构建方式发生变化时，同步更新工具 README。工具定位或入口发生变化时也更新根 README。

## 提交与发布

- **Git 提交信息、PR 标题和 PR 正文使用英文。** PR 正文说明影响的工具、行为变化和验证结果。
- 各工具独立使用语义化版本号。发布时只调整目标工具的版本和对应锁文件。Rust 工具更新 `Cargo.toml`，VideoSeek 更新 `videoskip/manifest.json`。DiskSniffer 的 Tauri 版须同步 `disksniffer/package.json`、`disksniffer/src-tauri/Cargo.toml` 和 `disksniffer/src-tauri/tauri.conf.json`。
- 发版前完成该工具 README 列出的校验，提交后使用 `<工具目录名>/v<主版本>.<次版本>.<修订号>` 创建标签（如 `disksniffer-egui/v0.1.0`）。推送分支与标签后，基于该标签创建 GitHub Release，标题使用工具名与版本号，并上传对应构建产物。
