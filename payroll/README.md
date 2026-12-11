# Payroll 工资单

记录每个月的工资、五险一金、扣税与到手，并按「以某个月为终点往前推 N 个月」的滚动区间合计。只记账、只算合计，不联网、不解析工资条。界面用 [CPUI](https://crates.io/crates/cpui) 0.1 绘制：纯 CPU 渲染的即时模式 Rust 原生 UI，没有 webview，也不用 GPU。

## 快速开始

1. 在本目录运行 `cargo run --release --locked`，在表单中输入月份（如 `2026-03`）、应发工资、五险一金和扣税。
2. 到手金额留空即可按扣除项计算，也可以填写实发金额。按回车保存。要更正某个月的数据，点击表格中对应的行再编辑。
3. 录入多个月份后，切换「近 3 月」或「近 1 年」查看累计值。顶部统计以最新记录为终点，表格每行则以该行月份为终点。

## 功能

- **每月一条记录**：月份 + 应发工资 + 五险一金 + 扣税 + 到手 + 备注。同一个月只能有一条，填重了会提示去表格里点那一行改。
- **到手可以自动算**：到手留空时按 `应发 − 五险一金 − 扣税` 计算，输入过程中实时显示算式结果；也可以手填（有专项扣除、补贴之类的差异时）。
- **滚动区间合计**：表头切换近 3 月 / 近 6 月 / **近 1 年（默认）** / 近 2 年 / 全部。四张统计卡给出该区间的到手、应发工资、五险一金、扣税总额与占比。
- **每行自带尾部合计**：表格每一行的合计是「从这一行所在月份往前推 N 个月」的和，所以能直接看到截止到某个月的近一年累计，而不只是最新一行的数字。
- **趋势与明细**：最近 12 个月的到手柱状图（在表格里选中的月份高亮）；表格列出应发 / 五险一金 / 扣税 / 到手 / 区间到手 / 区间月均 / 备注，点一行就把该条载入表单，可改可删（删除有确认框）。
- **本地落盘**：记录放在应用数据目录的 `payslips.json`，先写临时文件再 `rename`，写一半被打断不会截断原文件；文件损坏或缺失时从空表开始，只在底栏提示，不会卡启动。
- **键盘顺手**：任一输入框里按回车即保存。

## 数据位置

| 平台 | 路径 |
| --- | --- |
| macOS | `~/Library/Application Support/AwesomeTools/payroll/payslips.json` |
| Windows | `%APPDATA%\AwesomeTools\payroll\payslips.json` |
| Linux | `$XDG_DATA_HOME/awesome-tools/payroll/payslips.json`（默认 `~/.local/share`） |

## 构建

    cargo build --release

产物：`target/release/payroll`（macOS / Linux）、`target/release/payroll.exe`（Windows）。release profile 已开 LTO、`opt-level = "s"`、strip。需要 Rust ≥ 1.89。

macOS 想在 Dock / Finder 里看到图标，必须打成 app bundle（直接跑终端里的二进制时，Dock 只会显示通用图标）：

    ./scripts/bundle-macos.sh

产物：`target/Payroll.app`（`Contents/MacOS/payroll` + `Info.plist` + `Resources/Payroll.icns`）。

## 图标

图标是**画出来的**，不是仓库里的图片文件：`src/icon.rs` 用几何描述（蓝色圆角方块 + 白色硬币 + ¥）按 4×4 超采样渲染成任意尺寸的 RGBA，同一份代码喂给三处：

| 平台 | 用法 |
| --- | --- |
| macOS | `scripts/bundle-macos.sh` → `examples/icon.rs` 写出 `target/Payroll.iconset` → `iconutil` 生成 `Payroll.icns` 放进 bundle |
| Windows | `build.rs` 生成 16~128 的多尺寸 `.ico`，用 `embed-resource` 编成 exe 的 ID 1 图标资源（文件、任务栏、标题栏、Alt+Tab 共用） |
| Linux | 运行时 `Options::icon(Bitmap)` 设置窗口图标 |

改图标只需改 `src/icon.rs` 里的常量，然后 `cargo run --example icon` 看效果。

## 校验

    cargo test
    cargo clippy --all-targets

`cargo test` 覆盖：按月倒序、同月唯一、非法月份、更新保留 id、区间合计（跨年、跳过空月、不受窗口之后月份影响）、全部区间、每行尾部合计、区间文案、删除后合计变化、落盘往返与坏文件回退，金额解析/格式化、月份工具，以及图标的尺寸、透明圆角、配色与 ¥ 的笔画。

不开窗口也能检查布局（生成 `target/preview-{light,dark}.png` 与两张空状态图）：

    cargo run --example preview

图标同理（`target/icon.png` 与 `target/Payroll.iconset/`）：

    cargo run --example icon

需要真实交互的部分只能手动验证：

1. 首次打开是空状态，表单月份默认当月；填三个金额时「到手」输入框应显示 `自动 ¥xx`，回车保存后统计卡、趋势和表格出现数据。
2. 记两条不同月份后切到近3月 / 全部：统计卡与每行的「区间到手」列应一起变。
3. 点表格里的一行：表单载入该条，改金额保存后合计随之变化。
4. 「新建」清空表单并把月份推到最新一条之后；填一个已存在的月份保存，应提示重复而不是覆盖。
5. 删除要弹确认框，确认后该行消失、合计减少；重启程序数据仍在。
6. 系统切深色外观，配色（卡片、柱状图、表格强调色）应正常。
7. 跑过 `./scripts/bundle-macos.sh` 后打开 `target/Payroll.app`：Dock 与 Finder 里应是蓝底白硬币 ¥ 图标，而不是通用二进制图标。

## 已知限制

- 每月只有一条记录。同一个月分两次发薪（工资 + 补发）需要自己合成一笔填，不做多条。
- 五险一金是一个总数，不拆养老 / 医疗 / 失业 / 工伤 / 生育 / 公积金；也不算缴费基数、专项附加扣除和年度汇算。
- 区间是「往前 N 个月」的滚动窗口，不是自然年；要看 1~12 月的自然年汇总请切「全部」再对表格。
- 备注只是文字，不参与计算，也不做分类账。
- 只在 macOS 上跑过；Windows / Linux 的存储路径与字体未实测，Windows 的 exe 图标资源也只有生成代码，没有在 Windows 上看过实际效果。
- 没有导出 CSV / 图片的功能。

## 架构

    src/
      model.rs     # Entry/Draft/Store/Totals/Row：每月唯一、按月倒序、区间合计、跨平台存储与原子写入（含单元测试）
      format.rs    # 金额解析与格式化（分 ↔ "18,000.00"）、月份解析与索引、占比、区间文案（含单元测试）
      app.rs       # Payroll：状态 + 动作（提交/删除/切区间/落盘/删除确认）+ impl App 的每帧布局
      view.rs      # 头部（标题/区间切换/新增）、主体（空状态、统计、趋势、表格、表单）、底栏
      summary.rs   # 四张统计卡 + 每月到手柱状图
      table.rs     # 明细表：列定义、数字右对齐、点击行载入表单
      icon.rs      # 应用图标：按几何绘制成 RGBA（含单元测试），没有任何二进制图标资源
      lib.rs       # 上面这些模块作为库导出，测试与离屏预览都能直接构建界面
      main.rs      # 只负责建窗口：Options::new("工资单").icon(..) + cpui::run
    build.rs       # Windows：由 src/icon.rs 生成多尺寸 .ico，编成 exe 的 ID 1 图标资源
    scripts/
      bundle-macos.sh  # 打成 target/Payroll.app：Info.plist + .icns + release 二进制
    examples/
      preview.rs   # 离屏渲染窗口成 PNG，不开窗也能看布局
      icon.rs      # 把图标画成 PNG（.iconset 与单张预览）

三个关键设计：

1. **金额一律存「分」**。`i64` 分的整数参与所有加总与平均，只在显示时格式化成 `1,234.56`，浮点误差不会进到合计里。
2. **合计是「尾部窗口」**。`Store::totals(end_month, months)` 取 `[end − months + 1, end]` 这几个月内所有记录之和，`months = 0`（`ALL_MONTHS`）表示不限起点。窗口终点是「最新一条记录」或「表格里某一行」，所以中间某个月没记也不会错位。
3. **界面每帧重建**。CPUI 是即时模式：状态全在 `Payroll` 里，点击/回车在同一帧返回一次 `bool`，随之改状态并落盘，下一帧按新状态重画。
