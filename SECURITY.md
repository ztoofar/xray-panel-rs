# Security Policy

## 部署安全建议

Lumen (`xray-panel-rs`) 面向单机、单管理员场景，**不内置 TLS / 证书管理**，仅监听 HTTP。公网部署时请务必：

1. 将面板置于可信的 HTTPS 反向代理（如 Nginx / Caddy）之后，并启用 `PANEL_SECURE_COOKIE=true`。
2. 首次启动后立即修改默认账号 `admin / admin` 的密码。
3. 使用防火墙限制面板端口来源，或仅监听 `127.0.0.1` 并通过 SSH 隧道访问。
4. 妥善保护 `/etc/xray-panel.env`（`chmod 600`）与 SQLite 数据库文件权限。

## 安全漏洞反馈

如发现认证绕过、注入、路径遍历、SSRF 或提权等安全问题，请勿在公开 Issue 中直接披露利用细节，请通过 GitHub Security Advisories 提交私密报告：

- <https://github.com/ztoofar/xray-panel-rs/security/advisories/new>

报告时请尽量附上复现步骤、影响版本与环境信息，我们会在确认后尽快修复并发布安全版本。
