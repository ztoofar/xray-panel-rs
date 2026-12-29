# Changelog

本项目采用 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/) 格式，版本号遵循语义化版本规范。

## [0.2.81] - 2026-12-29

### Changed
- **客户端列表操作栏精简**：桌面端表格行内仅外显「二维码」「客户端信息」「编辑」三个高频按钮，将「审计」「重置流量」「删除」收纳至「更多（···）」下拉菜单，并将操作列宽度由 `228px` 缩减至 `148px`。

## [0.2.80] - 2026-12-29

### Fixed
- **侧边栏子菜单折叠**：修复选中 Xray 或面板设置子菜单时，点击父菜单无法手动收起的问题（仅在路由切入对应分组时自动展开）。

### Changed
- **菜单栏精简**：移除左侧侧边栏与移动端顶部栏中的搜索入口按钮。

## [0.2.79] - 2026-12-29

### Changed
- **左侧菜单栏**：移除桌面侧边栏与移动端抽屉顶部的版本号显示，使品牌区域更简洁。
- **Xray 基础设置**：移除「出站检测 URL」配置项（保留面板高级设置中的配置与底层出站检测能力）。

## [0.2.78] - 2026-12-29

### Changed
- **客户端流量展示**：客户端列表默认展示当月流量，数值取当月上行与下行的较大值（`max(up, down)`）；鼠标悬浮详情同步展示本月流量（上行/下行）、累计流量（上行/下行）与剩余流量。
- **单向流量限制**：客户端流量限额、超限自动禁用、已耗尽清理、剩余流量与列表状态分组均改为按上行或下行单向最大值判定，而非上下行总和。

## [0.2.77] - 2026-12-29

### Changed
- **UI 与视觉统一**：为左侧菜单选中项新增 `3px` 高亮指示条；侧边栏主题切换胶囊支持中文化显示（`自动 / 浅色 / 深色 / 极黑`）；深色模式同步极淡青色微网格与顶部微光晕（OLED 保持纯黑）；设置页单列表单限制 `960px` 舒适阅读宽度。
- **前端细节与残留清理**：补全 `index.html` 与 `login.html` 页面标题；清理 `page-shell.css` / `page-cards.css` 中已删除页面的历史选择器；统一各子组件 CSS 等宽字体为 `var(--font-mono)`。
- **自动化发布**：Release 工作流改为从 `CHANGELOG.md` 自动提取对应版本发布说明。

## [0.2.76] - 2026-12-29

### Changed
- 全面规范面板字体与排版体系：将页面语言声明更新为 `zh-CN`，统一 Ant Design 5 标准跨平台无衬线与等宽字体栈，消除低于 `12px` 的微小字号、半像素字号与非标准 `650` 字重，提升表头、侧边栏、表单与指标卡的中英文混排清晰度。

## [0.2.75] - 2026-12-29

### Changed
- 主内容区改为标准流式全宽布局（移除 `max-width: 1520px` 与居中留白），消除宽屏下侧边栏与内容卡片之间的空白断层。

## [0.2.74] - 2026-12-28

### Changed
- 移除左侧侧边栏底部的语言切换入口，保持侧边栏精简清爽。

## [0.2.73] - 2026-12-28

### Added
- 新增全局快捷命令面板（`Ctrl+K` / `⌘K`），支持键盘搜索快速跳转页面、切换主题、重启 Xray 与退出登录。
- 主题新增「跟随系统（Auto / System）」模式；侧边栏底部新增快捷语言切换入口；概览页新增静默版本检测与新版本更新提示徽章。

### Changed
- 将 `AppSidebar` 与 `ConfigProvider` 上提至统一 `PanelLayout`，消除路由切换时的侧边栏卸载重建与闪烁。
- 前端构建启用 JS/CSS Gzip 预压缩（`web/dist` 嵌入体积从 3.68 MB 降至 1.38 MB），Axum 静态服务按 `Accept-Encoding: gzip` 零拷贝下发并对不支持压缩的客户端自动实时解压兜底。
- 移除未使用的 `swagger-ui-react` 及 181 个冗余依赖，将 React Query Devtools 改为仅开发环境按需懒加载，并清理 `package.json` 与 `vite.config.js` 中的 3x-ui 历史残留。

### Fixed
- 修复两处遗留的 TypeScript 单元测试类型错误，使 `npm run typecheck` 恢复全绿。

## [0.2.72] - 2026-12-28

### Changed
- 面板主色调切换为清新青蓝色（Cyan / Teal `#0891b2`），浅色模式采用极淡工程微网格底与青色细边框卡片，深色 / OLED 模式保持中性深炭底搭配同色系青蓝强调。

### Fixed
- 修复面板在线更新后部分 systemd 环境未自动重启的问题：增强 `running_under_systemd()`（支持 `INVOCATION_ID` + PID 1 判定），前端改为轮询 `/api/health` 等待新版本上线后自动刷新，并在非 systemd 环境下提供一键「重启面板」按钮兜底。

## [0.2.71] - 2026-12-28

### Fixed
- 修复 Xray 配置与面板设置页顶部操作栏因水平 `gap` 导致提示条被挤到下一行、顶部留白过多的问题，并收紧顶部操作栏卡片与页面顶部内边距。

### Changed
- CI 工作流取消 `main` 分支 push 自动构建，改为仅在 Pull Request 与手动触发（`workflow_dispatch`）时运行。

## [0.2.70] - 2026-12-28

### Changed
- 按国际现代云控制台标准重构面板前端与 UI 样式（彻底脱离 3x-ui 风格与旧版科幻样式）：采用 Neutral Zinc/Slate 表面色阶 + Indigo 主强调色 + WCAG 2.2 AA 对比度与焦点环，提供 Dark / Ultra-Dark（OLED）/ Light 三套主题。
- 重构侧边栏与移动端导航壳层：桌面端默认展开并支持点击折叠持久化（移除悬停抖动覆盖），新增几何 SVG 品牌标识与底部模式切换；移动端以 54px 毛玻璃顶栏替代悬浮圆球。
- 重塑登录页（极简点阵背景、品牌卡片、移除跳动标题动画）、概览仪表盘（Bento 卡片与语义状态胶囊）及独立 `/settings` 页面样式。

## [0.2.69] - 2026-12-28

### Changed
- 按现代控制台设计标准全面重塑面板 UI：升级 Dark（中性深炭）/ Ultra-Dark（OLED 纯黑）/ Light（澄净浅灰）三套主题 Token、现代字体栈与圆角层级，优化侧边栏胶囊选中态、卡片描边阴影、清爽表格头、双环聚焦输入框、高辨识度 Toast 结果胶囊，以及登录页与独立设置页视觉风格。
- 全链路补全操作结果返回：后端所有兼容写操作（入站、客户端、批量操作、Xray 配置、负载均衡、出站限额/流量、服务端控制、面板设置、2FA、数据库恢复等）统一返回明确的中文操作结果消息；前端去重并统一通过消息提示展示操作结果。

## [0.2.68] - 2026-12-26

### Added
- 出站连通性检测地址支持自定义配置（支持任意 `http://` 与 `https://` URL，留空默认使用 `http://www.gstatic.com/generate_204`），同时覆盖手动出站测试与后台定时出站检测。
- 在「面板设置 → 出站检测」新增「检测地址」配置项，并与「Xray 配置 → 基础设置」中的「出站测试 URL」共享同一持久化配置且自动校验格式。

## [0.2.67] - 2026-12-26

### Fixed
- 修复出站连通性检测偶发「HTTP 响应为空」导致误判的问题：对每个出站的 SOCKS + HTTP 探测增加最多 3 次重试机制（间隔 300ms），连续 3 次均不通才判定失败，同时覆盖手动测试与后台定时出站检测告警。
- 优化批量出站测试的本地临时端口分配逻辑，避免端口复用冲突，并加固 HTTP 探测请求刷新与响应状态行解析。

## [0.2.66] - 2026-12-23

### Changed
- 出站配置改用新版扁平结构：`vmess / vless / trojan / shadowsocks / socks / http / hysteria / masque` 统一输出扁平 `settings`（不再写入 `vnext/servers` 嵌套），多路复用迁移至 `settings.multiplex`（仅 vless / vmess，字段为 `maxInnerConns / xudpMaxInnerConns / maxReuseTimes / xudpMaxReuseTimes / xudpProxyUDP443`），兼容 xray-core 26.12.22+。
- 兼容读取旧嵌套出站配置；读取模板、保存模板及生成运行配置时自动将旧嵌套 `vnext/servers` 与顶层 `mux` 迁移为扁平结构 / `settings.multiplex`。
- 同步更新链接导入解析、订阅出站解析、出站测速地址解析、出站地址展示与出站表单 UI（Multiplex 开关及参数）。

## [0.2.65] - 2026-12-20

### Changed
- 访问审计 CSV 导出（`GET /api/audit/export`）升级为导出访问该网站的**所有客户端**列表（`clients` 列，按字母排序并以 `; ` 分隔），不再仅展示最近访问的单个客户端。

## [0.2.64] - 2026-12-20

### Added
- 访问审计新增 **CSV 报表导出**（`GET /api/audit/export` 与页面「导出 CSV」按钮），按当前筛选条件导出 UTF-8 BOM 格式文件，支持 Excel 直接打开并带公式注入转义。
- 访问审计新增**审计日志文件大小上限设置**（默认 20 MB，支持 1–10240 MB），达到上限时通过面板统一通知 Webhook 发送告警（托管日志自动截断释放空间，自定义日志带 30 分钟冷却防刷屏）。
- 访问审计新增**按客户端 IP 筛选**（支持输入框筛选及点击表格 IP 标签一键筛选），全局网站排行同步展示最近访问客户端归属以消除 IP 歧义。

### Changed
- 持久化审计日志消费游标（文件路径、字节偏移量与文件头 SHA-256 指纹），彻底避免面板重启后重读日志造成重复计数。
- 将「访问次数」文案优化为更准确的「连接次数」并添加说明提示，同时扩充内置多级公共后缀表。
- 「部分入站未开启流量嗅探（Sniffing）」警告横幅支持记住关闭状态，关闭后不再重复弹出。

## [0.2.63] - 2026-12-20

### Fixed
- 修复打开「访问审计」页面后左侧导航栏消失及主题壳层缺失的问题。

### Added
- 访问审计新增客户端来源 IP 采集与展示：解析 Xray 访问日志 `from` 来源地址（支持 IPv4 / IPv6），按天聚合存储客户端来源 IP，并在网站排行、客户端排行及域名反查客户端弹窗中展示「客户端 IP」。

## [0.2.62] - 2026-12-20

### Added
- 新增「访问审计」功能：统计每个客户端访问的网站，支持独立侧边栏页面（`/audit`）与客户端列表操作列快捷跳转入口。
- 面板自动托管 Xray `log.access` 日志（不污染持久化的 `xray_extra` 配置）：开启审计时自动写入 `<panel_log_dir>/xray-access-audit.log`，关闭时自动恢复；托管日志超过 20 MiB 并在读取完成后自动原地截断防爆盘。
- 按天聚合存储（`audit_domain_daily`），支持按主域名 / 完整域名切换、筛选是否包含纯 IP、按客户端或域名搜索、按域名反查访问客户端、自动检测未开启 Sniffing 的入站并提示，以及 1–365 天数据保留策略（默认 30 天）与一键清空。

## [0.2.61] - 2026-12-12

### Added
- 新增两步验证（2FA / RFC 6238 TOTP）：零外部依赖纯 Rust 实现，兼容 Google Authenticator / 1Password / Bitwarden 等验证器；支持在「设置 → 安全」扫码绑定与关闭，登录页自动检测并校验 6 位动态验证码。
- 支持两种服务器应急关闭 2FA 方式（防止丢失验证器无法登录）：命令行直接执行 `sudo /usr/local/bin/xray-panel-rs --disable-2fa` 立即关闭，或在 `/etc/xray-panel.env` 中设置 `PANEL_DISABLE_2FA=1` 重启绕过。

## [0.2.60] - 2026-12-12

### Changed
- 精简前端与内嵌国际化资源，仅保留简体中文（`zh-CN`）、繁体中文（`zh-TW`）与英文（`en-US`），同步移除未使用的 `logParse.ts` 残留模块，显著缩减前端产物与单二进制体积。
- 将 `AppState` 中 4 个分散的在线状态异步锁收敛为单一 `OnlineState` 同步互斥锁，减少锁竞争与开销。
- 重构拆分后端超大模块：`src/api/compat/server.rs` 拆分为 `server/{mod,settings,crypto}.rs` 并去重 `x25519` 生成逻辑；`src/api/compat/clients.rs` 拆分为 `clients/{mod,bulk,credentials,portable}.rs`。

## [0.2.59] - 2026-12-12

### Added
- 日志查看器新增关键字搜索、日志级别筛选（ERROR / WARN / INFO / DEBUG）及匹配行数统计，下载自动导出当前过滤结果。
- Xray 错误日志支持按日历史切换（新增 `GET /panel/api/server/xrayLogFiles` 与 `source=xray&history=...`），与面板历史日志体验一致。
- 面板在线更新与检查更新支持比对本机 `/etc/systemd/system/xray-panel.service` 与发行版服务配置差异，存在更新时在页面与日志中给出提示。

## [0.2.58] - 2026-12-12

### Changed
- 新版面板启动并成功监听后，自动清理同目录下历史升级残留的旧版二进制备份（`xray-panel-rs.bak` 与 `xray-panel-rs.bak-*`），避免长期累积占用磁盘空间。

## [0.2.57] - 2026-12-12

### Changed
- 按 Linux FHS 与 systemd 规范统一日志目录至 `/var/log/xray-panel/`：systemd 服务新增 `LogsDirectory=xray-panel`（优先读取 `PANEL_LOG_DIR` 与 systemd `LOGS_DIRECTORY`），并在 `ReadWritePaths` 放行 `-/var/log/xray` 以兼容将 Xray `log.error`/`log.access` 配置在标准日志目录。
- Xray 进程输出捕获默认接入统一日志目录按日轮转（`xray-YYYY-MM-DD.log`，UTC+8 保留 14 天且加锁防并发交错）；显式配置 `PANEL_XRAY_LOG` / `xrayLogFile` 单文件时自动在达到 20 MiB 后滚存为 `.1` 并截断，防止长期运行撑爆磁盘。

## [0.2.56] - 2026-12-12

### Fixed
- 修复配置了 Xray 错误日志文件（`log.error`）时，面板 Xray 错误日志视图仅读取文件而遗漏进程 `stdout`/`stderr` 输出的问题（如 Xray 启动加载阶段打印的 Shadowsocks 弃用警告 `common/errors: The feature Shadowsocks ... is deprecated` 及启动期错误）；现在自动按时间顺序合并进程输出与错误日志文件并去重，且在日志文件缺失时回退展示进程输出。

## [0.2.55] - 2026-12-11

### Reverted
- 恢复 `v0.2.53` 原有的深海蓝 + 青色主题视觉样式（Dark / Ultra Dark / Light）。

## [0.2.54] - 2026-12-11

### Changed
- 轻量精修面板主题视觉系统（Dark / Ultra Dark / Light 三套主题）：切换为中性石墨黑与克制靛蓝强调色，收敛组件圆角与边框层级。
- 移除页面背景网格线、霓虹发光与渐变主按钮，统一优化侧边栏、卡片、表格、输入框、弹窗、Tab 与登录页的视觉质感与对比度。

## [0.2.53] - 2026-12-09

### Fixed
- 修复将已有客户端（如 Trojan / Shadowsocks 等无 UUID 协议）关联到 VMess / VLESS 等入站时，未自动补全缺失凭据且静默吞掉 `service::apply` 错误导致无法使用的问题。
- 修复路由规则列表与表单中的“启用 / 停用”开关在后端未生效的问题：生成 Xray 运行时配置时自动剔除 `enabled: false` 的规则。
- 移除入站 TLS 表单中无用的“从面板设置证书”按钮。

## [0.2.52] - 2026-12-09

### Changed
- 移除出站列表与移动端卡片中无后端数据源的“出口”和“国家”两列，释放表格宽度使布局更紧凑清晰。

## [0.2.51] - 2026-12-09

### Changed
- 移除出站列表（模板出站、移动端卡片与订阅出站）中“月度总流量”处的编辑图标，保持界面简洁，点击数值仍可直接设置。

## [0.2.50] - 2026-12-09

### Changed
- 出站列表默认展示当月流量并移除顶部月份下拉框，在“流量”列旁新增同级“月度总流量”列支持点击直接设置，操作菜单仅保留“历史流量”入口。

### Fixed
- 修复出站历史流量弹窗中“上行”“下行”表头显示原始翻译键以及表格内容超出弹窗边框与折行的问题。

## [0.2.49] - 2026-12-09

### Added
- 出站节点总流量限额升级为月度限制（UTC+8 自然月）：每月 1 日 00:00 自动重置当月流量，因上月超限停用的节点自动恢复启用并发送企业微信 Webhook 通知，管理员手动停用的节点保持停用状态。
- 新增 `outbound_traffic_monthly` 月度历史流量表与查询接口（`getOutboundsTraffic?month=YYYY-MM`、`outboundTrafficMonths`、`outboundTrafficMonthly`），所有出站节点默认显示当月流量，支持页面顶部按月切换以及单节点历史月份明细弹窗查看。

## [0.2.48] - 2026-12-09

### Added
- 出站节点新增总流量上限设置与启停开关（支持模板出站与订阅出站）：新增 `outbound_traffics.total` / `enabled` 列及 `/panel/api/xray/setOutboundLimit` 接口，支持表单配置与列表快捷设置。
- 出站节点上行或下行任意方向达到总流量上限后，自动停用节点、重载 Xray 运行时配置（剔除已停用出站及指向它的路由规则），并通过企业微信 Webhook 发送停用通知。

### Fixed
- 修复出站流量重置接口传入 `-alltags-` 时未重置全部出站流量的问题。

## [0.2.47] - 2026-12-02

### Changed
- 补齐工程规范文件：新增 `.editorconfig`、`rustfmt.toml`、`SECURITY.md`、`CHANGELOG.md`，完善 `.gitattributes` 统一 LF 行尾符。
- 完善 `Cargo.toml` 标准元数据并将 clippy 配置统一收口至 `[lints.clippy]`。
- 在 `.github/workflows/ci.yml` 启用 `Swatinem/rust-cache@v2` 加速 CI 构建。
- 将测速排查脚本由 `deploy/panel_speed_check.py` 移至 `scripts/panel_speed_check.py`，清理已停用的 `.github/release-notes/` 零散文件。

## [0.2.46] - 2026-12-02

### Fixed
- 修复 `service::apply` 并发竞态与固定临时文件名冲突：全流程串行化，临时配置文件改用随机后缀，配置内容未变化时跳过重启。
- 修复 `xray run -test` 校验超时后可能残留孤儿进程的问题（启用 `kill_on_drop`）。

### Added
- 纯新增 VLESS / VMess / Trojan 客户端优先通过 Xray `HandlerService`（`AlterInbound`）热添加，不再中断现有连接；禁用、删除或修改凭据仍重启 Xray 以断开活动连接。

### Changed
- 拆分超大文件：`src/api/compat.rs` → `src/api/compat/{mod,server,inbounds,clients,xray,tests}.rs`，`src/jobs.rs` → `src/jobs/{mod,billing,display,tests}.rs`。
- 清理残留备份文件并同步文档。

## [0.2.45] - 2026-11-09

### Added
- 客户端详情新增按月流量统计（`client_traffic_monthly` 表，UTC+8 自然月），支持历史月份下拉查看，备份/恢复同步包含。

### Changed
- 降低 2 秒流量/计费热循环开销：缓存轮询与禁用重启设置、roster 10 秒刷新、空闲跳过计费事务、在线心跳节流、出站检测设置缓存（0.2.44）。
- 将全局内存分配器从 musl mallocng 切换为 `mimalloc`，修复长期运行 RSS 高水位增长（0.2.43）。
- 静态资源响应改用零拷贝（0.2.42），新增请求级与后台任务 RSS 追踪（0.2.40–0.2.41）与内存快照日志（0.2.39）。

## [0.2.38] - 2026-11-06

### Fixed
- 修复 systemd 部署下 Geofile 写入 `/usr/local/share/xray` 报只读文件系统的问题。

### Added
- 补全 Geodata 浏览/校验后端与远端证书哈希查询（0.2.37）。

## [0.2.32] - 2026-11-06

### Changed
- `/ws` 实时流量帧改为原生绝对速率快照，仅在存在订阅者时计算速度；显示节拍与计费节拍分离（0.2.31），计费落库通过 `BillingSink` 异步串行化（0.2.30），gRPC 接收上限提至 64 MiB 并分族查询（0.2.29）。

## [0.2.26] - 2026-11-05

### Changed
- 优化实时 WebSocket 流量帧内存占用：无订阅者时不建帧、直接序列化、缓冲 2 帧，并增加 Ping/空闲/发送超时控制。

## [0.2.25] - 2026-11-05

### Added
- 恢复 3x-ui 兼容的实时流量 WebSocket 推送（`/ws`），按后端真实采集间隔计算速度，保留 REST 轮询兜底。

## [0.2.24] - 2026-11-04

### Fixed
- 流量统计与重置对齐 3x-ui 模型：重置仅清数据库累计值，保留计数器基准；速率改由后端按真实采样间隔计算。

## [0.2.23] - 2026-11-04

### Changed
- IP数据云移入「高级」页，与「出站检测」共用标签切换。

## [0.2.22] - 2026-11-04

### Added
- IP 归属地查询主数据源改为纯真库（zxinc），新增可选「IP数据云」高精归属地查询。
