# PingLedger 0.1.3 — Windows 便携版

[English](README.en.md)

[![CI](https://github.com/BeautyAppears/pingledger/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/BeautyAppears/pingledger/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

轻量、本地优先的 Windows 批量 ICMP 监测工具，用于对照同一时段多个目标的延迟、丢包率和稳定性。紧凑表格支持分组、检索、排序、行内备注和实时趋势，配置、历史及导出均在本地处理。

> 状态：0.1.3 预览，仅 Windows x64，界面为中文。

![PingLedger 界面](docs/screenshot.png)

## 下载

从 [Releases](https://github.com/BeautyAppears/pingledger/releases/latest) 下载最新的 `pingledger-v<版本>.zip`，解压到可写父目录（桌面、`D:\Tools` 等），得到 `pingledger\pingledger.exe` 后直接运行。不要放进 `Program Files`。ZIP 只包含 exe 和 `LICENSE`，不包含 `data`；首次运行会在 exe 同级创建 `data\pingledger.db`。

Release 同时提供 ZIP 的 `.sha256` 和 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。下载后可校验并解压：

```powershell
certutil -hashfile .\pingledger-v0.1.3.zip SHA256
Expand-Archive .\pingledger-v0.1.3.zip -DestinationPath D:\Tools
```

运行需要 Microsoft Edge WebView2 Runtime（Windows 11 自带）。exe 未做代码签名，首次运行可能被 SmartScreen 拦截，请核对 SHA256 后自行决定是否放行。

### 升级

先退出 PingLedger，把新 ZIP 解压到同一父目录并覆盖 `pingledger\pingledger.exe`，保留 `pingledger\data\`。不要直接删除或替换整个 `pingledger` 文件夹；如果确实要换目录，先备份 `data`。

从 0.1.1 升级是一次性调整：0.1.1 的 `pingledger.exe` 和 `data` 在同一层。退出应用后创建 `pingledger` 文件夹，把旧的 `data` 移进去，再用 0.1.2 ZIP 覆盖 exe。完整规则见 [数据兼容策略](docs/compatibility.md)。

## 从源码构建

构建需要 Node.js 22、pnpm 10、Rust stable（x64 MSVC）、Visual Studio 2022 Build Tools 的 C++ 桌面开发组件及 Windows SDK。

```powershell
git clone https://github.com/BeautyAppears/pingledger.git
cd pingledger
pnpm install --frozen-lockfile
npm run build:app
npm run package:zip
```

打包脚本先用 Tauri 构建，再将 `src-tauri/target/release/pingledger.exe` 复制到 `release/pingledger.exe`。`npm run package:zip` 再生成 `release/pingledger-v<版本>.zip`，结构为 `pingledger/pingledger.exe` 和 `pingledger/LICENSE`，与 CI 发布产物一致。构建目录中的 `.pdb` 保存 Windows 调试符号。

## 发布新版本

CI 在 `main` 分支上执行类型检查、前端测试和 Rust 测试；推送 `v*` 标签时，Release 工作流在 Windows 上构建便携版 exe，打包成 ZIP、生成 SHA256 并创建 GitHub Release。

1. 同步 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json` 三处版本号；
2. 提交并推送；
3. 打标签并推送，例如 `git tag v0.1.3 && git push origin v0.1.3`。

工作流会校验标签与三处版本号一致，不一致直接失败。Release 资产包括 `pingledger-v<版本>.zip`、对应的 `.sha256` 和 `THIRD-PARTY-NOTICES.md`；`LICENSE` 在 ZIP 内。

## 使用

1. 点击监测工具栏中的 **添加目标**（或在空列表时点 **批量添加目标**），在弹窗内按每行 `IP或域名 备注` 输入，下拉选择已有分组或直接输入新建分组，按 `Ctrl + Enter` 或点击 **添加目标** 完成添加。在监测表格中也可直接点击每行地址旁的分组标签移动目标所属分组。
2. 设置间隔、超时和 **每目标包数**（0 表示持续），点击 **开始监测**。每次开始都会新建一个未命名的结果组；顶部导航分为 **监测**、**保存结果列表** 和 **设置**，右侧徽标显示当前是监测中还是已暂停。左侧的分组只用来切换监测范围（点「全部目标」或某个分组），点 **开始监测** 后才会探测该范围内启用的目标。
3. 监测中按钮为 **暂停监测** 和 **结束监测**；暂停后变为 **继续监测** 和 **结束监测**。暂停后已启动的探测可完成并保存，继续监测把新样本累加到同一个结果组。
4. 点 **结束监测** 时用结束时间 `YYYY-MM-DD HH:mm:ss` 命名并保存结果；没有样本的结果不会保存。如果暂停期间给结果改过名，结束时会沿用原名。
5. 关闭 **保存结果** 时样本只留在内存：结束时不会生成结果，也不能导出。
6. 左侧栏下半是保存的结果列表，悬停或聚焦可重命名、删除，点击即可查看。结果页另提供 **查看**、**继续**、**导出** 和 **删除**：继续监测会在原结果上累加样本并保持原名；查看结果时表格只列出该组里的目标，按钮变为 **继续监测** 和 **开始新测试**。继续监测只探测该结果里仍勾选的目标，不会加入或勾选其他目标；未勾选的目标仍列出（空勾选框、不探测），其已有数据保留。分组与保存结果互斥：正在监测分组时点结果会先结束并保存当前组，查看结果时点分组会先退出查看并切回该分组（监测仍需点开始）。
7. 使用搜索和排序（或直接点击「目标 / 备注」「平均」「丢包 %」表头切换排序及升降序）在**当前分组**内查找目标，分组本身决定监测范围。结果页的「目标」列是该组样本里实际出现的目标数，继续监测后增删目标会随之变化；如果某个目标留过样本、现在被取消勾选，会额外标注「N 个未勾选」（样本仍保留在结果里）。「启用」表头的复选框显示全选、未选或部分选中。点击部分选中时全选。复选框和 **反选** 都只操作当前筛选结果。
8. 点击 **导出 XLSX** 并选择保存位置。每个目标一张工作表，包含最多 10,000 条最新样本（由 Rust 直接查库写入）；从保存结果列表导出时包含该结果的全部样本。目标没有样本时，工作表保留目标信息和表头。
9. 点击 **复制 JSON** 将已勾选（「启用」）目标的统计汇总（`name`、`host` 与 `stats`）按当前排序复制为 JSON 数组到剪贴板，不受搜索和分组筛选影响。行尾的复制图标用同一格式只复制单个目标，未勾选「启用」时不可用。成功或失败结果以浮层提示显示，不占表格高度。
10. 行尾的「重置样本」图标清空该目标的样本：表格中的统计、趋势和「当前」值回到空状态，该目标已触发的连续异常告警随之解除，监测继续时从下一条样本重新累积。在查看或继续某个结果时，只清空该目标在**这个结果**里的样本，其他结果与实时历史不受影响；实时视图里仍会删除该目标的全部历史。
11. 表头「样本」右侧的两个图标对已勾选（「启用」）的目标批量重置样本、批量删除目标，不受搜索和分组筛选影响；批量重置、批量删除、单行删除目标以及删除保存结果均提供气泡二次确认防误触。
12. **设置** 页调整外观与关闭窗口行为，并显示目标数、结果组数和存储位置。间隔、超时、每目标包数、保存开关和这些选项都会随配置保存，下次启动沿用。

工作表名优先使用备注，空白时使用地址，最多 31 个字符。点号可保留，Excel 禁用字符（包括 IPv6 地址里的冒号）替换为下划线，重名会加编号。表内保留 `name`、`host`、`group`，时间以 UTC 显示。

## 托盘与告警

首次点击关闭窗口按钮时，会弹窗询问 **收进托盘** 还是 **直接退出**（默认勾选「记住我的选择，以后不再询问」）。选择收进系统托盘后，探测继续在 Rust 侧运行，再次启动 exe 或点击托盘图标可重新打开窗口；选择直接退出则停止探测、保存配置、回收 WAL 并退出。也可随时在 **设置** 页的「关闭窗口」中切换为 **关闭时询问**、**收进系统托盘** 或 **直接退出**。托盘菜单提供 **显示窗口**、**开始监测**、**暂停监测** 和 **退出 PingLedger**。

同一目标连续 3 次非回包结果（超时、不可达、DNS 或执行错误）会触发告警：工具栏出现红色徽标、弹出浮层提示、窗口标题改为「PingLedger — N 个目标异常」、托盘提示同步异常数量，并让任务栏闪烁一次（最多每 30 秒一次）。恢复回包或暂停监测后自动解除。

## 数据存放与迁移

- 数据库在 exe 同级的 `data/pingledger.db`。从发布 ZIP 解压后运行 `pingledger/pingledger.exe` 时，数据库位于 `pingledger/data/pingledger.db`；本地 `release/pingledger.exe` 对应 `release/data/pingledger.db`。首次启动会创建数据目录，请把程序放在普通用户可写的位置。数据库无法迁移或打开时，窗口会显示错误。
- schema 升级前会自动生成 `pingledger.db.bak-v<旧版本>`（SQLite 备份接口，包含 WAL 中尚未落盘的数据）；新版首次启动并确认数据无误后可手动删除。跨主版本无法兼容时，应用会提示使用新版并保留原库，不会静默重置。
- 数据库、配置 JSON、XLSX 与剪贴板 JSON 的兼容规则见 [数据兼容策略](docs/compatibility.md)。
- 默认开发构建的 exe 在 `src-tauri/target/debug/`，数据在 `src-tauri/target/debug/data/`。数据路径取决于运行的 exe 所在目录。
- **从旧名字 PingLab 升级**：同目录若还有 `data/pinglab.db`，启动时会通过 SQLite 在线备份复制为 `pingledger.db`，原文件保留，确认无误后可自行删除。
- 如果便携目录里还没有数据库，且改名前的 `%APPDATA%\org.pinglab.desktop\pinglab.db` 存在，启动时同样会复制过来（当前应用标识符是 `org.pingledger.desktop`）。
- 备份或迁移到另一台电脑时，先退出 PingLedger，再复制 exe 和整个同级 `data` 目录。SQLite 使用 WAL，目录中若还有 `pingledger.db-wal` 或 `pingledger.db-shm`，也随目录一起复制。

SQLite 编译进桌面应用。配置和历史存于同一个库，正常关闭前会先停止探测、等待待提交的配置保存并回收 WAL。同一数据目录同时只允许运行一个实例，重复启动会激活已有窗口。旧版 v0 库会在事务中升级到 v2，保留配置、目标 ID、时间和延迟，新增样本状态、结果组归属 `samples.run` 和 `runs` 表。数据库使用 `auto_vacuum = INCREMENTAL`：删除结果或目标后立即回收空闲页，文件不会只增不减；旧库在首次启动时会执行一次 VACUUM 完成切换。

活跃目标的普通样本保留最近 7 天，调度线程每小时清理一次过期数据；已结束结果组的样本不参与按天清理，只在 **保存结果列表** 里手动删除。删除目标或清理孤儿样本时仍会立即删除该目标的历史，包括它在各结果组中的数据。WAL 下使用 `synchronous = NORMAL`：进程崩溃不会丢已提交样本，仅系统掉电可能丢最近几条。

## 探测与统计

- Rust 负责采样调度与探测，前端只负责展示。定时器不依赖 WebView，窗口最小化或隐藏后仍按设定间隔探测。调度按绝对节拍推进：下一轮基于计划时间计算，而不是每轮结束后再睡一个完整间隔，所以长时间运行不会累计慢于设定间隔；单个间隔仍受系统计时器精度影响（约 ±10ms），整分钟分桶偶尔出现 59/61 条属于正常抖动，首尾和当前未走完的桶也会更少。Tauri 通过事件把每个探测结果推给界面。
- Windows 使用系统 `PING.EXE` 发送真实 ICMP 探测，支持中英文回包解析。每批最多探测 16 个目标，各轮次依次运行。DNS 失败和命令错误会显示在目标行。
- 丢包率为「超时 + 不可达」除以「回包 + 超时 + 不可达」，显示两位小数。旧记录中无法分类的空值排除在分母之外。
- 延迟统计使用成功回包。P95 按排序后第 `ceil(0.95 × 样本数)` 项取值，抖动取相邻成功回包对的延迟差绝对值的平均值。中间有丢包时不跨越计算。Windows 回包低于 1 ms 时存为 `0`，界面当前值显示 `<1`。
- 表格统计基于界面加载的最近 10,000 条样本；保存的结果和点击趋势打开的整体曲线由 Rust 按整段时间流式聚合，统计使用全部原始样本，曲线按时间桶取点（自动模式下最多约 160 个，也可在弹窗里切换 1 分钟 / 5 分钟 / 10 分钟 / 30 分钟 / 1 小时的分桶，选择会随配置保存；固定粒度的桶按整点对齐，自动模式从窗口起点开始）。曲线横轴是真实时间并按整分/整 5 分钟带刻度，鼠标悬停可查看该桶的平均值、最小/最大值、样本数和丢包；相邻数据间隔超过一个桶宽时曲线断开，表示那段时间没有样本。行内小趋势只画最近 60 条样本，所以形状可能与弹窗不同。原始样本仍逐条入库，导出不受分桶影响。
- 界面用有序延迟索引增量维护 P95 和极值，新样本只做二分插入，不对全部样本重新排序。

## 开发与验收

安装依赖后可运行以下检查与桌面开发命令。`npm run dev` 用于浏览器界面预览，真实探测在桌面端执行。

```powershell
npm run typecheck
npm test
npm run build
cargo test --locked --manifest-path src-tauri/Cargo.toml
npm run dev:tauri
```

前端使用 `pnpm-lock.yaml` 锁定依赖，Rust 使用 `src-tauri/Cargo.lock`。临时安装前端依赖也可用 `npm install --no-package-lock`。

注意：调试构建（`tauri dev` / `cargo build`）按 `devUrl` 加载页面。`npm run dev:tauri` 会先由 `beforeDevCommand` 自动启动 Vite（<http://localhost:1420>），再编译并打开桌面窗口；直接运行 `cargo build` 的产物则需要单独执行 `npm run dev`。只有 `npm run build:app` 产出的 release 版本才内嵌 `dist`，可脱离 Vite 运行。

Windows 11 x64 中文环境的 P0 验收覆盖 IPv4、IPv6、超时、不可达、DNS 失败、暂停、SQLite 迁移及重启恢复。向临时 WSL 2 对端发送 21 次探测，收到 20 次回包，丢包率为 4.76%。XLSX 桌面验收生成 4 张工作表，21 条真实 IPv4/IPv6 回环样本逐条与 SQLite 一致。调度与保留策略有 Rust 单元测试覆盖，其中包含一次真实的本机回环探测（`cargo test`）。

## 已知限制与后续方向

退出只能通过托盘菜单（或结束进程）；关闭窗口默认收进托盘，可在 **设置** 页改为直接退出。不内置开机自启，需要时把 exe 的快捷方式放进 `shell:startup`。探测周期受目标数量、实际超时和 DNS 影响，其他语言的 Windows Ping 输出可能显示解析错误。各目标的短趋势独立缩放，适合观察单个目标的变化。普通历史只保留最近 7 天；结束的结果组长期保留、需手动删除；界面实时表格每目标最多加载 10,000 条样本，整体曲线按时间桶展示。

后续优先考虑原生 Windows ICMP API、告警阈值可配置、定时任务、结果组的目标快照与保留期设置及同轴趋势比较。

## 许可证

本项目以 MIT 许可发布，见 [LICENSE](LICENSE)。第三方组件及其许可见 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。欢迎通过 [Issues](https://github.com/BeautyAppears/pingledger/issues) 反馈问题或提交 Pull Request；改动前请阅读 [AGENTS.md](AGENTS.md)。
