# Lumen Panel Android (100% Pure Rust / Dioxus Mobile)

面向 Lumen Panel (`xray-panel-rs`) 的纯 Rust 安卓端控制面板，基于 **Dioxus 0.7 Mobile**、**reqwest (rustls)**、**tokio-tungstenite (rustls)** 与 **qrcode** 构建，无需 Node.js / JS 运行时。

## 功能覆盖（与 Web 面板 7 大模块全功能对等）

1. **单服务器登录与会话管理**：支持自定义 `webBasePath`、跳过自签名 HTTPS 证书校验、连通性健康检查、自动持久化和恢复 `xpanel_session` + `X-CSRF-Token`。
2. **仪表盘**：CPU / 内存 / Swap / 磁盘 / 网卡 / 负载 / 公网 IP 监控、Xray 状态启停重启、`/ws` 实时上下行速率折线图、面板与 Xray 日志查看（含近 14 天历史文件）。
3. **入站管理**：列表/搜索/启停/流量重置/批量删/导入/分享二维码/Fallbacks 管理，以及覆盖 11 种协议（VLESS、VMess、Trojan、Shadowsocks、HTTP、Mixed、WireGuard、Hysteria、Tunnel、TUN、MASQUE）与传输/TLS/REALITY/Sniffing/Sockopt 的可视化与 JSON 表单。
4. **客户端管理**：分页/筛选/分组/实时在线状态、在线 IP 与按需归属地查询、UTC+8 月度流量查询、新建/编辑/批量操作（启停/删除/调额/清理耗尽与孤立）、导入导出与订阅二维码。
5. **出站管理**：13 种协议完整表单、流量统计与重置、真实连接一键测速、定时检测状态查看、出站订阅管理（增删改/刷新/排序）。
6. **路由与基础**：路由规则可视化增删改与排序、负载均衡器实时状态与手动覆盖清除、DNS 与日志配置、Geodata（`geosite.dat` / `geoip.dat`）分类条目浏览与 Token 校验。
7. **Xray 工具箱与系统设置**：Xray 版本在线切换安装、Geofile 更新、完整配置 JSON 查看与 `-test` 校验、密钥与证书哈希工具箱（UUID / x25519 / ML-DSA-65 / ML-KEM-768 / VLESS Enc / ECH / 本地与远端证书 SHA-256）、面板常规/高级/运行环境/安全设置、在线更新与 SQLite 数据库备份。

## 本地调试（桌面预览模式）

本工程默认开启 `desktop` feature，无需安装 Android SDK 即可在 Windows/macOS/Linux 直接运行和调试界面：

```powershell
cd mobile-android
cargo test
cargo run
```

## 本地打包 Android APK

需先安装 **Java 17**、**Android SDK (API 34)**、**Android NDK** 与 **Dioxus CLI (`dx`)**，并配置 `ANDROID_HOME`、`NDK_HOME`、`JAVA_HOME` 环境变量：

```powershell
rustup target add aarch64-linux-android
cargo install dioxus-cli
cd mobile-android
dx bundle --platform android --release --features mobile --no-default-features
```

## GitHub Actions 自动构建 APK

已内置工作流 [`.github/workflows/android-apk.yml`](../.github/workflows/android-apk.yml)。推送 `mobile-android/` 改动或在 GitHub Actions 页面手动触发 `Build Android APK (Rust / Dioxus)`，即可在构建完成后直接下载 `lumen-panel-android-apk` 产物。
