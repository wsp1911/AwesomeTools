# Repoman 仓库管家

从链接克隆 Git 仓库或添加已有的本地仓库，按组管理，一键对整组（或单个）做 `fetch` + 快进合并。界面用 [CPUI](https://crates.io/crates/cpui) 0.1 绘制：纯 CPU 渲染的即时模式 Rust 原生 UI，没有 webview，也不用 GPU。

## 快速开始

1. 确认终端能运行 `git --version`，然后在本目录执行 `cargo run --release --locked`。
2. 点击「添加仓库」。已有克隆时选「本地仓库」并指定目录。要克隆新仓库时选「从链接克隆」，粘贴 HTTPS 或 SSH 链接，选择保存位置和分组，核对目标路径后点「克隆并添加」。
3. 点击仓库行的「刷新远端」获取最新的落后数。确认要同步后，点击「更新」执行快进更新。组头的更新按钮会处理整组仓库。失败时可从底栏「日志」查看 Git 的输出。

## 功能

- **从链接克隆**：保存位置是已有的父目录，支持系统文件夹选择器和手填路径（支持 `~`）。例如粘贴 `git@github.com:org/demo.git` 并选择 `~/projects`，会新建 `~/projects/demo`。同名文件或文件夹已存在时会提示换位置，空目录也不会复用。私有仓库请使用 Git 凭据管理器或 SSH 密钥，勿把令牌写进链接。
- **自动跟踪**：克隆排在当前批次之后执行。点「后台运行」可以收起弹窗，请保持应用运行。成功后自动识别远程和检出的分支，保存到所选分组并检查状态。失败时保留表单供修改重试，收起后可点「添加仓库」重新查看。若 Git 已下载文件但检出失败，请先检查目标目录，应用不会递归删除它。
- **本地仓库**：用系统文件夹选择器选择已有克隆，也可以直接粘路径（支持 `~`）。添加只读取本地状态（不联网、不动分支），加入后立即显示真实的分支与落后数，目标分支可在设置里改。
- **分组**：按组显示，组头右侧是四个纯图标按钮（无边框）：更新本组、刷新本组远端、重命名、删除分组，都带悬浮提示。新建 / 重命名 / 删除分组；删除分组只是把里面的仓库移到「未分组」，目录和设置都不受影响。
- **单个仓库也能单独处理**：一行只做一件事时不用动整组——每行右侧有四个纯图标按钮（无边框）：`更新`、`刷新远端`（只 fetch 这一个）、`设置`、`打开`，都带悬浮提示。
- **只快进，不合并历史**：更新流程是 `fetch → checkout（缺分支时 `-b --track` 建） → merge --ff-only`。分叉、有未完成操作（rebase/merge/cherry-pick 等）、目录不在、不是 Git 工作区都会直接失败并说明原因，不会悄悄改动历史。
- **脏工作区两种态度**：默认拒绝更新并提示先提交；按仓库可选「自动暂存」（更新前 `stash` 已跟踪的改动，快进后 `pop` 恢复）。`pop` 冲突时改动留在 `git stash` 里，状态栏会说明。
- **状态一眼看全**：「检查状态」并发读取每个仓库的分支、是否脏、落后/领先多少个提交、有没有未完成的操作、目录是否还在，用颜色区分。它只读本地，落后数是**上次 fetch 时**的快照，重新检查会把上一轮的「更新了 N 个提交」换成当前真实状态。
- **刷新远端（只 fetch）**：头部的下载图标按钮刷新全部仓库、组头的同款小图标刷新本组、行内悬浮后的同款图标只刷新那一个，只把远端分支拉进 `refs/remotes/<remote>/<branch>`，不 checkout、不合并、不动工作区。用途是先看清「远端到底有没有新提交」再决定要不要更新，不会像更新那样被脏工作区或分叉挡住。
- **移除与删除**：移除只是从名单里去掉，目录不动；删除是把整个目录移到系统废纸篓（macOS `~/.Trash`、Windows 回收站、Linux `gio trash` / `trash-put`），移不动时才问是否永久删除。
- **运行日志落盘**：每次批量运行的每一步（fetch / checkout / merge / stash）、刷新远端与检查状态的结果、增删改分组与仓库的操作都按仓库（或 `-` 表示程序本身）追加到磁盘上的 `logs/repoman.log`，失败原因带 `ERROR` 级别。两个文件轮转（`repoman.log` + `repoman.log.1`），每个最大 1 MB，所以最多占用 2 MB、也不会把最近的历史挤掉。底栏右下角的「日志」按钮直接打开这个文件夹，用任何编辑器或 `tail -f` 看都行。
- **代理跟着系统走**：窗口进程（从 Finder / Dock / 资源管理器启动）拿不到 shell 里的 `https_proxy`，于是启动时按顺序找：git 配置里的 `http.proxy`（有就不插手）→ 环境变量 → 系统代理设置（macOS `scutil --proxy`、Windows 注册表、GNOME `gsettings`），找到的地址以 `-c http.proxy=…` 传给 git，只作用于这次调用，不改你的 git 配置。日志第一行会写清楚用的是哪个代理、从哪来，直连失败的错误里也会追加「本次没有走代理」的提示——挂在墙后的 github 直连要卡 75 秒才报错，以前只看这个错误根本猜不到原因。
- **本地落盘**：名单存在应用数据目录的 `repos.json`，先写临时文件再 `rename`，写一半被打断不会截断原文件；文件损坏或缺失时从空表开始，只在底栏提示，不会卡启动。

## 数据位置

| 平台 | 名单 | 日志 |
| --- | --- | --- |
| macOS | `~/Library/Application Support/AwesomeTools/repoman/repos.json` | `~/Library/Application Support/AwesomeTools/repoman/logs/repoman.log` |
| Windows | `%APPDATA%\AwesomeTools\repoman\repos.json` | `%APPDATA%\AwesomeTools\repoman\logs\repoman.log` |
| Linux | `$XDG_DATA_HOME/awesome-tools/repoman/repos.json`（默认 `~/.local/share`） | `$XDG_DATA_HOME/awesome-tools/repoman/logs/repoman.log` |

## 构建

    cargo build --release

产物：`target/release/repoman`（macOS / Linux）、`target/release/repoman.exe`（Windows）。release profile 已开 LTO、`opt-level = "s"`、strip。需要 Rust ≥ 1.89 与 PATH 上的 `git`。

macOS 想在 Dock / Finder 里看到图标，必须打成 app bundle（直接跑终端里的二进制时，Dock 只会显示通用图标）：

    ./scripts/bundle-macos.sh

产物：`target/Repoman.app`（`Contents/MacOS/repoman` + `Info.plist` + `Resources/Repoman.icns`）。

## 图标

图标是**画出来的**，不是仓库里的图片文件：`src/icon.rs` 用几何描述（蓝色渐变圆角方块 + 白色 git 分支）按 4×4 超采样渲染成任意尺寸的 RGBA，同一份代码喂给三处：

| 平台 | 用法 |
| --- | --- |
| macOS | `scripts/bundle-macos.sh` → `examples/icon.rs` 写出 `target/Repoman.iconset` → `iconutil` 生成 `Repoman.icns` 放进 bundle |
| Windows | `build.rs` 生成 16~128 的多尺寸 `.ico`，用 `embed-resource` 编成 exe 的 ID 1 图标资源（文件、任务栏、标题栏、Alt+Tab 共用） |
| Linux | 运行时 `Options::icon(Bitmap)` 设置窗口图标 |

改图标只需改 `src/icon.rs` 里的常量，然后 `cargo run --example icon` 看效果。

## 校验

    cargo test
    cargo clippy --all-targets

`cargo test` 覆盖：分组重名（忽略大小写）、删组后仓库落到「未分组」、添加去重（`~` 展开与 canonicalize）、坏文件修复、保存往返；用临时 bare origin 与 clone 跑真实 git 的集成测试（快进、脏工作区拒绝、自动暂存、`pop` 冲突、本地分叉、远端新分支、非仓库目录、只 fetch 不动分支与工作区）；批处理、inspect 与 fetch 的事件流；日志的写入/读回、坏行跳过、轮转边界与尾部顺序；代理来源的解析（scutil / 环境变量 / 注册表）、直连失败时追加的提示；界面侧的搜索、移除后重加、编辑、分组、副标题、检查清空上一轮结果、取回文案与状态行文案。

克隆测试使用临时仓库，覆盖 HTTPS 和 SSH 链接解析、同名目录保护、失败重试、自动跟踪和分组保存，以及克隆后的刷新与快进更新。

不开窗口也能检查布局（生成 `target/preview-{light,dark}*.png`，含空状态、全部对话框与 940×620 的最小窗口）：

    cargo run --example preview

图标同理（`target/icon.png` 与 `target/Repoman.iconset/`）：

    cargo run --example icon

需要真实交互的部分只能手动验证：

1. 首次打开是空状态，点「添加仓库」→「选择文件夹…」应弹出系统目录选择器，选中一个克隆后列表里出现它，分支是它当前的分支。
2. 加两三个仓库、建两个分组后再加一个仓库并选组，列表应分组显示，「未分组」排在最后。
3. 点「检查状态」：落后、已同步、有未提交改动、目录不存在应各显示对应颜色与文案；刚更新过的行应立刻从「更新了 N 个提交」回落到真实状态。
4. 点某行右侧的下载图标：只应刷新这一个仓库（其他行的落后数不变），该行状态显示「刷新中…」，结束后给出「远端有 N 个新提交」。
5. 点头部的下载图标（或组头的小图标）：只应更新行里的落后数，分支、工作区、`上次更新` 时间都不变；断网的仓库应报错而不是卡住。
6. 点组头最左边的更新图标（更新本组）：并行跑，进度与每行状态实时变；跑到一半点其他仓库的「更新」应排队而不是被打断。
7. 对脏工作区没开「自动暂存」的仓库点更新，应失败并提示去打开自动暂存；打开后再更新应成功且改动还在。
8. 移除后目录仍在；删除应弹「移到废纸篓」，确认后目录出现在废纸篓里。
9. 从 Finder 双击 `target/Repoman.app`（不在终端里启动）点「刷新远端」：日志第一行应写明用的是哪个代理、来自系统代理设置；能连上的仓库应在几秒内出结果，连不上的错误里会带「本次没有走代理」。关掉系统代理再试，应能立刻看到这条提示而不是毫无线索。
10. 更新几个仓库后点底栏「日志」：应打开系统文件管理器到 `logs/` 目录，`repoman.log` 里每行是 `时间 级别 仓库名 内容`；再手动把文件撑到 1 MB 以上，下一次写入应把它挪成 `repoman.log.1` 并重新开始写。
11. 系统切深色外观，配色（状态色、按钮、对话框）应正常。
12. 跑过 `./scripts/bundle-macos.sh` 后打开 `target/Repoman.app`：Dock 与 Finder 里应是蓝底白色分支图标。
13. 点「添加仓库」→「从链接克隆」，粘贴仓库链接，选父目录和分组，核对预览后点「克隆并添加」。应在父目录下新建仓库目录，列表中自动出现正确的分支和分组，重启后仍在。用同一位置重试应提示目标已存在。

## 已知限制

- **只快进**。本地领先或与远端分叉时不会帮你 rebase / merge / reset，只在状态里提示，需要自己处理。
- **落后数是快照**。`检查状态` 不联网，所以「落后 N 个提交」是上次 fetch 时留下的；要看远端真实情况先点「刷新远端」（它只拉索引，不合并）。
- **不处理未跟踪文件**。脏检查用 `git status --porcelain --untracked-files=no`，自动暂存也只 stash 已跟踪的改动；未跟踪文件不算脏，但快进要覆盖它们时 git 会报错，更新即失败。
- **macOS 移废纸篓是 `rename` 到 `~/.Trash`**，跨磁盘（例如仓库在另一块盘或外接盘）会失败并提示用 Finder 手动移动；失败后可以选择永久删除。
- **Windows / Linux 未实测**：回收站走 PowerShell，Linux 走 `gio trash` 或 `trash-put`，代码路径都有，但只在 macOS 上跑过；存储路径与字体也未在这两个平台验证。
- **不做定时更新**，也没有托盘常驻；想定时可以用 cron 调 `git` 或者自己包一层。
- **认证与代理交给 git 自己**：所有命令带 `GIT_TERMINAL_PROMPT=0`，需要输密码 / touch 确认时会失败而不是卡住；私有仓库请用 SSH key 或 git credential helper，需要代理请配 git 的配置，界面里没有这些设置。
- **不显示 diff**，也不支持多选批量移除；批量操作只按组来。

## 架构

    src/
      model.rs     # Group/Repo/Config：分组增删改名、按 canonicalize 去重的添加、分组视图、~ 展开、原子保存与加载、坏文件修复（含单元测试）
      git.rs       # CloneRequest（解析链接并克隆）、detect（识别分支与远程）、inspect（状态）、fetch（只拉远端索引）、update（fetch/checkout/ff-merge/stash）、trash、reveal（含集成测试，用临时 bare origin + clone 跑真实 git）
      proxy.rs     # 替窗口进程找代理：git 配置 → 环境变量 → 系统设置，解析 macOS scutil 与 Windows 注册表（含单元测试）
      update.rs    # Runner：单独运行克隆，或用最多 4 个 worker 线程跑一个批次的作业（Update / Fetch / Inspect），事件经 mpsc 回主线程并唤醒重绘（含单元测试）
      app.rs       # RepoMan：状态 + Action + 每帧流程 + 各对话框表单与提交逻辑（含单元测试）
      logs.rs      # 落盘的运行日志：tab 分隔的一行一条、两文件轮转、读回尾部（含单元测试）
      view.rs      # 头部（搜索/检查状态/刷新远端/更新全部/添加仓库/新建分组）、分组卡片与仓库行、底栏（进度/存储路径/打开日志）、6 个对话框
      icon.rs      # 应用图标：按几何绘制成 RGBA（含单元测试），没有任何二进制图标资源
      lib.rs       # 上面这些模块作为库导出，测试与离屏预览都能直接构建界面
      main.rs      # 只负责建窗口：Options::new("仓库管家").icon(..) + cpui::run
    build.rs       # Windows：由 src/icon.rs 生成多尺寸 .ico，编成 exe 的 ID 1 图标资源
    scripts/
      bundle-macos.sh  # 打成 target/Repoman.app：Info.plist + .icns + release 二进制
    examples/
      preview.rs   # 离屏渲染窗口成 PNG（含 940×620 最小窗口），不开窗也能看布局
      icon.rs      # 把图标画成 PNG（.iconset 与单张预览）

三个关键设计：

1. **克隆和批量操作在后台执行**。点「克隆并添加」或「更新」后，`Runner` 的 worker 线程跑 git 命令，把 `Cloned` 或批量操作的 `Started / Line / Updated / Fetched / Inspected / Done` 事件经 mpsc 送回，主线程 `drain` 后改状态再重绘。
2. **一次只有一批在跑**。批次运行期间的点击会排进 `pending` 队列，等这一批结束后自动接着跑，避免同一目录被两个 `git` 进程同时改。
3. **状态与「上次更新」分开存**。`repos.json` 只存用户意图（路径、远程、分支、暂存开关、上次成功更新的时间）；分支、脏、落后多少这类实时状态每帧从内存里的 `HashMap<u64, View>` 取，重启后重新检查一遍。
