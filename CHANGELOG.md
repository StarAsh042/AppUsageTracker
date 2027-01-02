# Changelog

本项目所有值得注意的用户可见变更都记录在此文件中。

格式依据 [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/)，版本遵循 [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html)。版本日期为发布当日日期（本地时区 Asia/Shanghai）；[GitHub Releases](https://github.com/StarAsh042/AppUsageTracker/releases) 的时间戳为 UTC，跨日显示可能相差一天。各版本标签与安装包见 [GitHub Releases](https://github.com/StarAsh042/AppUsageTracker/releases)。

本仓库为单人维护，发布提交多为直接提交或 squash 合并，历史条目没有可核实的 PR 编号，因此条目未附 PR / Issue 链接，也不编造链接。已提交但尚未发布的变更先追加到 `## [Unreleased]`；发布时由维护者移入新版本标题、同步 manifest 版本号并打标签。维护约定见 [README 的贡献章节](README.md#贡献与许可)。

## [Unreleased]

### Added

- **页内状态选中反馈：** Dashboard 日期范围、日历月/年、趋势时长/效率与对比预设现在持续显示当前选择；选中态使用较轻的容器底色、描边和勾号，与主导航的实心强调色区分。按钮支持键盘操作并暴露按下状态；手动编辑日期或交换对比对象后，没有匹配预设时清除选中。

## [1.0.0] - 2026-12-30

### Added

- **后台自动检查更新：** 更新检查改由 Rust 后端调度，不依赖主窗口或 WebView；`update_check_mode` 支持 `login`（启动约 5 秒后检查一次）、`daily`（到 `update_daily_hour` 且当天未检查时检查一次）与 `off`；检查失败静默不打扰用户。
- **Windows 原生更新提示：** 系统右下角原生 Toast 提供「升级」「忽略」「自动安装」与下载进度条，无需打开主界面；忽略的版本写入 `ignored_update_version`，只有更高版本才再次提示。
- **断点续传与离线安装：** 更新包按 `Range` 续传，最多重试 4 次；下载缓存为数据目录 `updates/` 下的 `.part` 与 `.part.json` 侧车，验签通过后可直接离线安装，不再强制联网复查。

### Changed

- **更新管线统一：** 删除旧的 `install_update` 与 `download_and_install` 路径，设置页手动检查与自动更新统一调用 `start_update_download` / `install_downloaded_update` 并监听 `update://progress`。
- **发布包体积：** release 构建改用 `opt-level = "z"`，实测独立 exe 从 18,894,336 字节降至 12,701,696 字节（-32.78%），NSIS 安装包从 5,303,405 字节降至 3,874,391 字节（-26.95%）。

### Fixed

- **自动检查失败补检：** 检查失败后按 60 / 120 / 300 秒退避重试，仅在检查成功后写入 `update_last_check_date`；切换模式会重置调度状态。
- **英文界面：** 修复英文日历因星期表头重复 key 无法进入的问题，补齐 47 条英文译文并清理重复词条，后端固定中文错误也改用 `t!`。
- **窗口恢复：** 恢复窗口位置与尺寸时按显示器工作区夹紧宽高并平移，避免下缘超出屏幕或被任务栏遮挡。
- **设置保存：** 写盘失败现在会返回前端并显示错误，e2e 在保存后校验 `settings.json` 实际落盘；`start_with_windows` 未变化时不再重写 HKCU Run 注册表项。
- **依赖安全：** 用精准 npm `overrides` 修复 e2e 依赖链安全告警；升级 `zbus` / `zvariant` 修复 RUSTSEC-2026-0740 与 RUSTSEC-2026-0741。

### Internal

- **语言与告警清理：** 两个 crate 迁移到 Rust 2024 edition 并清理相关 clippy 告警；11 个 Svelte 组件迁移 `class:`、`{@const}`、`use:` 弃用写法，`svelte-check` 从 30 条警告清零。
- **测试与 CI：** 补更新管线、调度退避、窗口几何夹紧、设置写盘失败、英文界面与 i18n 用例；`tracker-core` 50、`app-usage-tracker` 77、vitest 53。CI 的 `upload-artifact` 统一到 v7。

## [0.9.0] - 2026-12-27

### Added

- **启动更新提示：** 主窗口启动约 5 秒后静默检查一次更新，发现新版本在右下角提示「开始更新」与「忽略更新」；安装中显示进度、失败可重试，忽略的版本只有出现更高版本才再次提示。检查失败不打扰用户。
- **备份脱敏：** 设置页「隐私」新增「备份剔除标题与网页明细」开关（`backup_redact_sensitive`，默认开启），导出的 JSON 备份默认不含窗口标题与网页浏览明细，日聚合、前台区间与状态区间照常保留；关闭后可导出完整备份。

### Changed

- **数据目录切换：** 切换目录时合并五张表而非只搬两张：日聚合按 `(UsageDate, AppKey)` 取较大值，四类明细按事件自然键去重，目标已有行优先；来回切换不再丢明细或统计翻倍，合并失败整体回滚。
- **更新代理：** 关闭「更新时使用系统代理」时下载也强制直连，不再无条件把下载链接重写到 `gh-proxy.com`；开启镜像时避免重复拼接前缀。
- **备份恢复：** 先单事务写库、成功后再清内存并递增代际，写库失败时内存态保留可重试；导入只识别 `backup_YYYYmmdd_HHMMSS.json`，不再误读目录里其它 JSON。
- **日历与对比性能：** 两页改用轻量聚合接口，跳过图标、中文名与逐日效率评分；消除重复请求并加请求序号，快速切换区间时不再被旧响应覆盖。前端 `Math.max(...arr)` 改为循环、分类配色改为预计算查找。

### Fixed

- **SQL 安全：** `delete_app_rows` 与 `purge_before` 改为参数化查询，PRAGMA 入口收敛为固定 SQL，消除来自排除名单、设置文件与清理定时器的注入面。
- **查询性能：** `get_top_titles` 从每条标题重复扫一次日聚合改为单次查询后按应用名索引组装，消除 N+1 查询。
- **依赖安全：** 升级 `serde_json` 修复 RUSTSEC-2026-0649 / 0650；非破坏性更新 `cross-spawn` 修复命令注入等安全通告；刷新 Rust / npm / Actions 依赖与工具链。

### Internal

- **回归测试：** 新增日历与对比页陈旧响应竞态用例、WAL 故障注入与检查点用例、事务中途失败整批回滚用例、SQL 参数化与备份脱敏用例；前端 vitest 合计 59 个用例，`tracker-core` 46 个、`app-usage-tracker` 62 个。
- **分支卫生：** 清理已合并的远程与本地旧分支，Dependabot 安全更新与版本更新的目标分支约定写入配置说明。

## [0.8.0] - 2026-12-01

### Added

- **窗口记忆：** 主窗口与悬浮窗记住位置与尺寸，重启后还原；保存的坐标落在已拔掉的显示器上时回落主屏居中。
- **备份保留：** 导出备份只保留最近 N 份（默认 10，设置页可改，上限 100），更早的按时间戳自动删除并记日志；只清理 `backup_YYYYmmdd_HHMMSS.json`，目录里其他文件不动。

### Fixed

- **不丢数据：** 启动时发现 `usage.db` 不是有效的 SQLite 数据库，就改名为 `usage.db.corrupt-<时间戳>` 留档，用新库继续启动，不再卡在打不开的库上。
- **可诊断：** 设置保存、窗口几何这些原先静默失败的路径补上日志，出问题时日志里有痕迹。

### Internal

- **CI：** 无界面冒烟接进流水线并探测本地 API 是否真的在监听；依赖审计改为可阻断合并；新增真实 Tauri 启动的端到端冒烟。
- **构建与依赖：** 刷新 GitHub Actions、前端工具链与 Tauri crate；Dependabot 的依赖 PR 改指向 `dev`，不再落到 `main`。
- **设置页：** 拆成四个面板组件，行为不变。

## [0.7.0] - 2026-11-28

### Added

- **日志：** 运行日志写到数据目录下的 `logs/app-YYYY-MM-DD.log`，按天滚动、保留 7 天；设置页新增「打开日志目录」。
- **错误提示：** 写入失败、设置文件损坏、监控线程异常、热键无效都改成界面上的明确提示，不再只留一条控制台输出。
- **设置：** 新增「排除应用」输入框的无障碍标签，键盘与读屏都能定位到。

### Changed

- **保存设置：** `settings.json` 改为先写临时文件再原子替换，并保留一份 `.bak`；主文件损坏时自动从备份恢复，两份都读不出来时回到默认值，损坏的原文件改名为 `settings.json.corrupt` 留档。
- **本地 HTTP API：** 只对扩展与本地客户端放行，网页来源一律拒绝；并发连接改为固定线程池（4 个工作线程、8 个排队），超出返回 503；错误响应统一为合法 JSON 并补齐 400 / 403 / 404 / 500 / 503。
- **前端文案：** 中英文案改放在 `src-tauri/locales/` 与后端共用一份，不再分两处维护；带插值的句子（如「日均 X（Y 天）」）整句成条，不再拼接标点。
- **界面结构：** 仪表盘的排行、分类占比、趋势图与设置页的扩展安装弹窗拆成独立组件，行为不变。
- **依赖：** `rusqlite` 升到 0.41（内置 SQLite 3.54.1）、`url` 升到 2.5.9、`cookie` 升到 0.18.3，修掉三个已公开的 RUSTSEC 条目。

### Fixed

- **不丢数据：** 落库失败时采样批次保留在内存并按间隔重试，写成功才出队；连续失败 3 次发系统通知。整批写入放进一个事务，重试不会写出重复明细。
- **不跟着 panic：** 取锁统一走可恢复路径，持锁线程 panic 后统计与界面继续工作；监控线程单轮 panic 不再终止整个统计。
- **热键：** `hotkey_main` / `hotkey_widget` 填了非法串时保存被拒绝，启动后按热键也不会崩溃，只记一条告警。
- **本地 HTTP API：** 从 0.6.4 起服务启动后立刻退出，端口从未进入监听，外部工具一直连不上，日志里也没有任何痕迹。代际判断的停止谓词写反了，线程一启动就被判定为「该停」，现已改正并补上用例。

### Internal

- **测试：** 前端接上 `@testing-library/svelte` 与 jsdom，仪表盘、时间线、设置三个视图补 14 个组件用例（前端合计 47 个）；`src-tauri` 抽出备份解析、设置版本迁移、贴边收起三处纯函数并补用例（合计 44 个）。
- **仓库卫生：** 接 Prettier 与 ESLint（CI 跑 `npm run lint` 与 `npm run format:check`），加 `.gitattributes` 固定换行符，Dependabot 管 npm / cargo / Actions 三类依赖，CI 增加 `cargo audit` 与 `npm audit`，补 `SECURITY.md`。

## [0.6.6] - 2026-11-22

### Added

- **dashboard:** 应用排行新增应用图标，按可执行文件提取并缓存为 data URL；行内图标与名称同排显示。
- **dashboard:** 为常用应用与 Windows 系统工具补充中文备注（如 `Taskmgr(任务管理器)`、`百分浏览器`），中文备注仅在中文界面显示；名称过长时省略号截断，鼠标悬停滚动展示完整名称。

### Fixed

- **dashboard:** 应用排行「占比」表头与下方百分比右对齐，不再错位。

## [0.6.5] - 2026-11-21

### Added

- **settings:** 设置页新增「数据库维护」面板：一键做完整性检查 + VACUUM 并截断 WAL 日志，结果里显示检查结论、压缩结果、主库体积、页数与空闲页数。

### Changed

- **frontend:** 弹窗外壳抽成共用组件 `src/lib/Modal.svelte`（遮罩点击与 Esc 关闭、打开即把焦点移进弹窗、内容超高时自己滚动），仪表盘的应用详情与设置页的扩展安装两处共用。
- **frontend:** 仪表盘应用排行行由 `div` 改为 `button`，键盘可 Tab 聚焦、回车打开详情，聚焦时有可见描边。
- **frontend:** 时间线、仪表盘、对比、设置、悬浮窗与弹窗等处剩余的硬编码文案全部收进 `t()`（字典从 222 条增到 270 条），内置分类名在英文下显示为 Development / Browser 等。
- **app:** 休息提醒的通知正文与托盘悬停提示改走 `rust_i18n` 词条，英文下不再露出中文。

### Fixed

- **a11y:** `npm run check` 的 svelte-check 告警从 13 条清到 0 条；两处弹窗此前按 Esc 无反应，现已支持 Esc 关闭。
- **app:** 修复启动瞬间先闪一下白底、随后才变暗：主窗口启用 `noRedirectionBitmap` 并把 `backgroundColor` 设为全透明。
- **app:** 修复点「悬浮窗」按钮后主界面卡死、图表不再更新：建窗在同步 IPC 命令里等待主线程事件循环而死锁，改为在独立线程建窗。

### Internal

- **core:** 悬浮窗改为在 `src-tauri/tauri.conf.json` 的 `app.windows` 里声明（含 `"create": false`），`windows.rs` 按 label 读取该配置建窗，只保留随偏好变化的尺寸与置顶两项运行时覆写。
- **core:** 收紧 `app.security.csp`：从 `null` 改为白名单策略；去掉 `tauri` 的 `unstable` feature，`features` 只剩 `["tray-icon"]`。
- **core:** 按职责拆分 `src-tauri/src/lib.rs`：依次搬出 `update`、`tray`、`windows`、`monitor`、`ext_install`、`api_server`、`backup`、`dashboard`、`timeline`、`apps`、`settings`、`reports`、`live`、`commands` 十四个模块，`lib.rs` 从 3624 行降到 324 行；`fmt`、`ext`、`accent` 三块纯逻辑下沉到 `crates/tracker-core` 并补单元测试。
- **core:** 治理 WAL 日志膨胀：设 `wal_autocheckpoint=1000` 与 `journal_size_limit=1048576`，监控线程每 5 分钟 checkpoint 一次，退出与切换数据目录时也截断一次；此前实测出现过 3.7 MB 主库旁边挂着 7.3 MB 的 `usage.db-wal`。

## [0.6.4] - 2026-11-16

### Added

- **frontend:** 引入 vitest 单元测试（`npm test` / `npm run test:watch`），覆盖 `localDateKey`、对比视图四种区间预设、变化率计算与每日限额读写，共 29 个用例；新增 `src/lib/compare.ts`、`src/lib/limits.ts` 承接被测逻辑。
- **ci:** `frontend` job 在类型检查与构建之间新增 `npm test`。

### Changed

- **ci:** GitHub Actions 升级到 Node 24 运行时：`actions/checkout` 与 `actions/setup-node` 升到 `v5`、`actions/upload-artifact` 升到 `v6`、`actions/download-artifact` 升到 `v7`。

### Fixed

- **frontend:** 修复仪表盘右栏在分类较多时，「分类占比」的类目列表盖到下方「效率趋势」图上：右栏面板改为可收缩，列表与图例各自滚动。

## [0.6.3] - 2026-11-16

### Added

- **backup:** JSON 备份升到 v2，新增窗口标题与网页浏览区间；恢复后时间线的「Top 标题」与「Top 网页」不再整块为空。旧版 v1 备份仍可直接恢复。
- **settings:** 备份与恢复新增「打开备份目录」与「选择备份文件恢复」，并可在备份列表中点选任意一份恢复。
- **extension:** 「智能安装扩展」扩展到自动识别 17 款常见 Chromium 内核浏览器（含 Cent Browser / Brave / Vivaldi / Opera 等）。

### Changed

- **frontend:** 对比视图默认区间改为「今天 vs 昨天」（A = 昨天、B = 今天），工具栏新增同名快捷按钮，原「昨天 vs 前日」保留。
- **frontend:** 顶栏「悬浮窗」按钮移到导航最左侧，紧邻品牌区。

### Fixed

- **frontend:** 主界面与时间线加载失败时中间内容不再整块空白：加载中 / 加载失败（含错误信息与「重试」）/ 暂无数据三态分别可见，快速切换日期时丢弃过期响应。
- **app:** 修复开启悬浮窗后重启只见悬浮窗、主窗口不出现。
- **app:** 开机自启不再弹出主窗口：自启项改写为带引号的 `"exe路径" --autostart`，兼容含空格的安装路径。
- **frontend:** 修复日历点选某一天后仪表盘与时间线被永久钉在那一天：选中日期只消费一次。
- **widget:** 悬浮窗与主界面顶栏的「当前前台应用」不再显示已排除的应用。
- **extension:** 修复智能安装误把家目录下无关的 `extension/` 目录打包注册：改用编译期内置副本，打包前校验 manifest 名称，并清理旧版本遗留的错误注册表键。
- **category:** 修复右键「设置分类」与「保存分类规则」未实时生效：写后立即重建分类解析缓存并通知主界面重新拉数据。
- **backup:** 恢复备份改为单事务清空并写回五张表，耗时从数万条逐条隐式提交降到毫秒级，失败整体回滚。
- **extension:** 智能安装按 Chrome / Edge 优先顺序依次尝试，失败自动降级到下一款，全部失败时逐条返回原因；打包前清理残留私钥。
- **backup:** JSON 备份新增版本号校验与文件名路径逃逸校验，打开备份目录时转义含空格路径。

## [0.6.2] - 2026-11-11

### Added

- **frontend:** 主界面顶栏新增「悬浮窗」按钮，按钮高亮状态与悬浮窗实际可见性同步。
- **frontend:** 悬浮窗悬停时右上角显示 ✕ 关闭按钮，不必再经托盘或热键关闭。
- **settings:** 更新区块新增「更新时使用系统代理」开关（`update_use_proxy`），默认关闭即强制直连。
- **extension:** 新增「智能安装扩展」：自动探测本机 Chrome / Edge，用浏览器自带的 `--pack-extension` 打包 CRX3 并写入外部扩展注册表，成功后自动开启网页浏览统计。

### Changed

- **frontend:** 移除设置页「界面配色」区块与悬浮窗右键菜单的配色子菜单。
- **frontend:** 仪表盘四个汇总卡改为单行等分排布，窗口收窄后仍保持一排。

### Fixed

- **frontend:** 对比视图默认区间对调为「A = 前 7 天、B = 最近 7 天」，变化率按时间先后自动判断，不再出现负数百分比。
- **frontend:** 悬浮窗开启「贴边收起」但未贴边时不再静默收起，改为提示「请先拖到屏幕边缘再离开」。
- **frontend:** 修复悬浮窗贴边收起 / 展开动画中的蓝色闪烁与锁定徽标遮挡今日时长。

### Internal

- **chore:** 删除 `lib.rs` 中重复注册 `get_top_titles` 的一行，并移除已无入口的悬浮窗右键配色分支。

## [0.6.1] - 2026-11-08

### Added

- **frontend:** 新增浏览器扩展一键安装引导弹窗，可选择 Chrome 或 Edge 并自动复制扩展目录路径。

### Changed

- **settings:** 设置页布局改版，主题并入首屏「外观」区块，改用独立强调色选择器，选色后实时应用到主界面与悬浮窗。

### Fixed

- **frontend:** 修复日历年热力图的 GitHub 风格布局（方块改为响应式尺寸并补齐月份与星期标签），以及无数据日期不显示方块。

## [0.6.0] - 2026-11-07

### Added

- **frontend:** 新增日历年热力图，以 GitHub contribution 风格的小方块展示全年活跃分布，支持月 / 年切换。
- **frontend:** 设置页提供 6 种配色按钮，选色后立即应用到主界面与悬浮窗。
- **frontend:** 语言切换（中文 / English 分段按钮）提升到设置页首屏；新增浏览器扩展安装引导按钮。
- **settings:** 新增网页心跳间隔设置，默认 10 秒；受 MV3 定时器限制实际间隔不低于 30 秒。
- **updater:** 新增更新下载通道设置：`auto`（官方失败后回退镜像）、`official` 与 `mirror`（经 `gh-proxy.com` 加速）。

### Fixed

- **updater:** 修复镜像通道下载失败：下载 URL 改走 `gh-proxy.com` 代理，避开失效的系统代理。
- **frontend:** 修复日历年视图无法正确渲染的问题。

## [0.5.1] - 2026-11-07

### Changed

- **updater:** 发布验证版本，用于端到端验证从 `0.5.0` 升级到 `0.5.1` 的应用内自动更新流程；本版本无功能变化。

## [0.5.0] - 2026-11-07

### Added

- **extension:** 新增可选的 Manifest V3 浏览器扩展，定时把当前标签页的 URL 与标题上报到本机 API，按域名聚合网页浏览时长。
- **privacy:** 新增「网页浏览统计」隐私开关，默认关闭；关闭时浏览器心跳返回 403。
- **frontend:** 时间线页新增「Top 网页」面板。
- **api:** 本地 HTTP API 新增 `POST /api/web-heartbeat` 与 `GET /api/web-top` 两个端点。
- **settings:** 设置页新增数据库维护，可一键执行完整性检查与 VACUUM，并查看页数与空闲页统计。
- **i18n:** 补全静态 `title` / `placeholder` 文案翻译；英文模式时长改为 `1h23m` / `12m30s` 格式。

### Fixed

- **data:** 修复多个同名工具链项目共用数据目录导致的配置互相覆盖问题。

## [0.4.0] - 2026-11-07

### Added

- **updater:** 新增应用内自动更新，集成 `tauri-plugin-updater` 并用 minisign / ed25519 校验更新包签名；Release 流水线自动生成 `latest.json`。
- **settings:** 新增全局热键自定义，保存时校验组合键有效性与冲突。
- **privacy:** 新增「窗口标题记录」隐私开关（默认关闭）与标题排除规则，开启后时间线出现「Top 标题」。
- **frontend:** 新增效率趋势视图，按天绘制效率评分并支持时长 / 效率切换。
- **frontend:** 新增 Markdown 周报导出，输出到下载目录。
- **i18n:** 新增中英双语界面，主界面、托盘菜单、通知与悬浮窗跟随语言设置切换，缺译回退中文。
- **cli:** 新增 `--smoke N` 无界面冒烟模式，输出 `smoke-report.json`。

### Changed

- **frontend:** 合并汇总卡为单卡，展示总活跃、日均与环比。
- **frontend:** 分类树支持「开发/前端」层级命名，顶层改为汇总环形图加树形占比。
- **frontend:** 应用别名在排行、悬浮窗与时间线的读取层全局生效。
- **api:** 本地 HTTP API 提供 `live`、`dashboard`、`timeline`、`settings`、`version` 五个端点。

## [0.3.0] - 2026-11-06

### Breaking Changes

- **BREAKING:** 从 C#/WPF 实现全量重写为 Rust 核心 + Tauri 2 壳 + Svelte 5 前端，旧版数据文件与设置格式不再兼容。仓库未提供旧版数据的自动迁移，升级前请在旧版导出 JSON 备份，升级后重新核对分类规则、排除列表与数据目录。

### Added

- **backend:** 新增 `tracker-core` 聚合状态机，识别空闲、锁屏、睡眠与暂停状态，支持跨午夜区间切分。
- **frontend:** 新增仪表盘，支持今天 / 昨天 / 本周 / 本月 / 自定义区间，含汇总卡、每日目标、应用排行、分类占比与每日趋势。
- **frontend:** 新增 24 小时时间线色带，支持滚轮缩放、拖拽平移、明细表与搜索。
- **frontend:** 新增日历热力图、对比视图、分类树与应用详情下钻。
- **frontend:** 新增桌面悬浮窗（Mica 常显、DWM 圆角、缩略 / 贴边收起、置顶 / 锁定 / 透明度）与系统托盘。
- **settings:** 新增全局热键 `Ctrl+Alt+D` / `Ctrl+Alt+W`、休息提醒与分类限额系统通知。
- **api:** 新增本地 HTTP API，监听 `127.0.0.1:59598`。
- **data:** 新增 JSON 全量备份导出 / 恢复、数据保留策略、CSV 导出、开机自启与单实例。
- **frontend:** 新增深色 / 浅色主题，以及扫描桌面与开始菜单快捷方式补齐分类。

### Fixed

- **backend:** 修复程序自身被计入统计的问题：按路径与进程名双重排除，并自动清理历史行。
- **frontend:** 修复悬浮窗圆角白边（圆角交由 DWM 裁切）、失焦后玻璃效果消失（改为 Mica 常显）与置顶失效。
- **frontend:** 修复悬浮窗贴边收起的吸附判定、锚点漂移与展开抖动。

## [0.2.0] - 2026-11-01

> 旧 C#/WPF 版本的历史记录，未发布对应的 Git tag 与 GitHub Release，故无 compare / Release 链接。

### Added

- **frontend:** 新增交互式时间线（滚轮缩放、左键拖拽平移、刻度自适应）与分类下钻。
- **settings:** 新增分类每日限额与托盘气泡通知（当日去重），悬浮窗状态点随限额变色。
- **data:** 新增 JSON 全量导出 / 导入（`schemaVersion=1`），导入支持「合并」与「替换」两种模式。
- **frontend:** 新增悬浮窗逐小时迷你柱状图，排行榜实时加入新增应用。
- **settings:** 新增全局快捷键 `Ctrl+Alt+U` 打开主界面、`Ctrl+Alt+P` 暂停 / 恢复。
- **frontend:** 新增排行右键菜单，可按行设置分类覆盖，优先于规则匹配。

### Fixed

- **settings:** 修复设置窗口保存报错、底部按钮不可见与数字框文字裁切。
- **frontend:** 统一悬浮窗与仪表盘的计时口径，并修正默认贴左上角与拖动越界。
- **frontend:** 修复排行占比显示为 4266% 的缺陷（基数未加载）与日期步进的单日死按钮。
- **frontend:** 启动后只打开悬浮窗（widget-first），主界面按需打开。

## [0.1.0] - 2026-10-31

> 旧 C#/WPF 版本的首版历史记录，未发布对应的 Git tag 与 GitHub Release，故无 compare / Release 链接。

### Added

- **backend:** 首次实现前台活跃时间统计，含 1 秒轮询、空闲检测、锁屏 / 睡眠感知与跨午夜切分。
- **backend:** 首次实现分类规则引擎，支持关键词匹配、覆盖表与未分类。
- **data:** 首次实现 SQLite WAL 持久化，含前台明细、每日聚合与保留策略。
- **frontend:** 首次实现 WPF 仪表盘（排行、环形图、时间线、趋势、CSV 导出）、系统托盘与悬浮窗。
- **settings:** 首次实现设置窗口、开机自启与久坐提醒。
- **packaging:** 以 MIT 许可证开源发布首个版本。

[Unreleased]: https://github.com/StarAsh042/AppUsageTracker/compare/v1.0.0...HEAD
[1.0.0]: https://github.com/StarAsh042/AppUsageTracker/compare/v0.9.0...v1.0.0
[0.9.0]: https://github.com/StarAsh042/AppUsageTracker/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/StarAsh042/AppUsageTracker/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/StarAsh042/AppUsageTracker/compare/v0.6.6...v0.7.0
[0.6.6]: https://github.com/StarAsh042/AppUsageTracker/compare/v0.6.5...v0.6.6
[0.6.5]: https://github.com/StarAsh042/AppUsageTracker/compare/v0.6.4...v0.6.5
[0.6.4]: https://github.com/StarAsh042/AppUsageTracker/compare/v0.6.3...v0.6.4
[0.6.3]: https://github.com/StarAsh042/AppUsageTracker/compare/v0.6.2...v0.6.3
[0.6.2]: https://github.com/StarAsh042/AppUsageTracker/compare/v0.6.1...v0.6.2
[0.6.1]: https://github.com/StarAsh042/AppUsageTracker/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/StarAsh042/AppUsageTracker/compare/v0.5.1...v0.6.0
[0.5.1]: https://github.com/StarAsh042/AppUsageTracker/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/StarAsh042/AppUsageTracker/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/StarAsh042/AppUsageTracker/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/StarAsh042/AppUsageTracker/releases/tag/v0.3.0
