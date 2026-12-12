# Lumen Panel (xray-panel-rs)

轻量级单节点 Xray-core 控制面板（Linux amd64）。后端基于 Rust / Axum / SQLite，前端编译期嵌入静态 musl 单二进制，低内存占用、无运行时依赖。

- 仓库：<https://github.com/ztoofar/xray-panel-rs> · 发布：<https://github.com/ztoofar/xray-panel-rs/releases> · 变更日志：[CHANGELOG.md](CHANGELOG.md)

## 核心特性

- **协议与配置托管**：支持 11 种 Xray 原生入站协议与 13 种出站协议；生成配置经 `xray run -test` 校验后原子替换；纯新增 VLESS/VMess/Trojan 客户端支持 gRPC 热添加。
- **流量与监控**：gRPC StatsService 流量统计与 `/ws` 实时速率推送、客户端与出站月度限额/历史账单、出站定时连通检测与企业微信告警、在线 IP 与归属地查询。
- **运维工具**：面板在线更新（重启成功后自动清理旧版备份）、Xray 与 Geofiles 校验更新、REALITY / ML-DSA-65 / ML-KEM-768 / ECH 密钥生成、SQLite 备份恢复、UTC+8 按日轮转日志。

## 安装与更新

> 环境要求：Linux x86_64、root 权限、systemd。首次登录默认账号 **`admin / admin`**，请立即修改。

### 一键安装 / 更新

```sh
curl -fsSL https://raw.githubusercontent.com/ztoofar/xray-panel-rs/main/install.sh \
  | sudo bash
```

- 已有安装时自动进入更新模式，保留数据库与 `/etc/xray-panel.env`；缺失 `/usr/local/bin/xray` 时自动安装官方 Xray。
- 也可在面板「设置 → 面板更新」中一键在线更新。

### 代理安装 / 指定版本

支持 `PANEL_PROXY`（`http://` / `https://` / `socks5h://`，未设置时回退 `HTTPS_PROXY` / `ALL_PROXY`）：

```sh
curl -fsSL -x http://127.0.0.1:10812 \
  https://raw.githubusercontent.com/ztoofar/xray-panel-rs/main/install.sh \
  | sudo PANEL_PROXY=http://127.0.0.1:10812 bash
```

常用安装变量：`PANEL_VERSION=0.2.58`（指定版本）、`PANEL_FORCE=1`（强制重装）、`SKIP_XRAY=1`（跳过 Xray 安装）、`XRAY_VERSION`（指定 Xray 版本）。

### 一键卸载

默认停止并移除面板服务、主程序、日志与数据目录，**保留 Xray 核心与配置**：

```sh
curl -fsSL https://raw.githubusercontent.com/ztoofar/xray-panel-rs/main/install.sh \
  | sudo bash -s -- uninstall
```

可选参数：`--keep-data`（保留 `/etc/xray-panel` 与 `.env`）、`--purge-xray`（连同 Xray 核心、配置与 geofiles 一并删除）。

## 目录结构

```text
/etc/systemd/system/xray-panel.service  # systemd 服务
/etc/xray-panel.env                     # 面板环境变量（权限 600）
/etc/xray-panel/panel.db                # SQLite 数据库
/var/log/xray-panel/                    # 按日轮转日志（panel-*.log / xray-*.log，保留 14 天）
/usr/local/bin/xray-panel-rs            # 面板主程序
/usr/local/bin/xray                     # Xray 核心
/usr/local/etc/xray/config.json         # 面板托管的 Xray 配置
/usr/local/share/xray/                  # geoip.dat / geosite.dat
```

## 常用环境变量（`/etc/xray-panel.env`）

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `PANEL_LISTEN` | `0.0.0.0:2053` | 首次启动监听地址（之后以面板设置为准） |
| `PANEL_DB` | `/etc/xray-panel/panel.db` | SQLite 数据库路径 |
| `PANEL_LOG_DIR` | `/var/log/xray-panel` | 统一按日日志目录（保留 14 天） |
| `PANEL_LOG` | `info` | 面板日志级别 |
| `PANEL_SECURE_COOKIE` | `false` | 经 HTTPS 反向代理访问时设为 `true` |
| `PANEL_WORKERS` | `2` | Tokio 工作线程数 |
| `PANEL_MEMLOG_SECS` | `300` | 内存快照间隔（秒），`0` 关闭 |
| `PANEL_DISABLE_2FA` | `false` | 设为 `1` / `true` 时应急跳过两步验证（也可运行 `xray-panel-rs --disable-2fa` 永久关闭） |
| `XRAY_BIN` / `XRAY_CONFIG` | `/usr/local/bin/xray` 等 | Xray 路径与托管配置路径 |

## 安全提示

- 面板本身仅提供 HTTP，公网访问请置于 HTTPS 反向代理之后并开启 `PANEL_SECURE_COOKIE=true`，或通过 SSH 隧道访问。
- Xray 由面板作为子进程托管，请勿同时启用系统自带 `xray.service`，也勿手改 `/usr/local/etc/xray/config.json`。

## 源码构建

```sh
cd frontend-3xui && npm ci && npm run build
cd .. && cargo build --release
# Linux musl 交叉编译：cargo zigbuild --release --target x86_64-unknown-linux-musl
```

同步 `Cargo.toml` 版本并推送 `v*` 标签即可由 GitHub Actions 自动构建发布。

## 许可证

MIT，见 [LICENSE](LICENSE)。
