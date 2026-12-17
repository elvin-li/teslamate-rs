# 云服务器（VPS）与公网部署指南（自动 HTTPS / Cloudflare 隧道 / 零接触初始化）

[English](CLOUD_DEPLOY.md) | **简体中文** · [返回 README](../README.zh-CN.md) · [常见问题](FAQ.zh-CN.md)

TeslaMate-RS 空闲内存仅 **`4.1 MB`**（1 年重负载约 `11 MB`），搭配超低内存版 `PostgreSQL 17-alpine`（`32 MB` `shared_buffers`），即使在最入门的免费/低配海外云主机或家用小主机上也能长期稳定运行。

---

## 1. 常见海外云主机与设备建议

| 平台 / 机型 | 配置参考 | 说明 |
| --- | --- | --- |
| **Oracle Cloud Always Free** | ARM（`aarch64`）或 AMD | `$0/月` — 记得同时在 **OCI 控制台 VCN 安全列表** 与系统防火墙放行 TCP `80` / `443` |
| **Hetzner Cloud**（`CAX11` / `CX22`） | 2–4 vCPU · 4 GB 内存 | 欧美性价比极高，Ubuntu / Debian + Docker 体验极佳 |
| **DigitalOcean / Vultr / Linode / AWS Lightsail** | 1 vCPU · 512 MB–1 GB 内存 | 开箱流畅运行（`512 MB` 小内存机器建议顺手开启 `1 GB` Swap） |
| **家用 Mac mini / Mini-PC / NAS / 树莓派** | 家用宽带内网常开 | 无需公网 IP，使用 **Cloudflare Zero Trust 隧道** 或 **Tailscale** 即可稳定公网/外网访问 |

<details>
<summary><strong>可选：为 512 MB 小内存云主机添加 1 GB Swap（Ubuntu / Debian）</strong></summary>

```bash
sudo fallocate -l 1G /swapfile && sudo chmod 600 /swapfile && sudo mkswap /swapfile && sudo swapon /swapfile
echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab
```

</details>

---

## 2. 选择访问与 HTTPS 接入方式

任选 **1 种** 接入方式即可。只要启用任一公网入口，`install.sh` 会默认把底层端口绑定收紧为 `HTTP_BIND_ADDR=127.0.0.1`（避免 `4000` 端口裸露在公网），并自动生成网页 Basic Auth 密码（除非显式加 `--no-auth`）：

| 方式 | 是否需要域名 | 需要开放的入站端口 | 适用场景 |
| --- | --- | --- | --- |
| **Caddy 自动 HTTPS**（`--domain`） | 需要 | `80/tcp`、`443/tcp`、`443/udp` | 带公网 IP 的云服务器，全自动申请/续期 Let's Encrypt 证书并支持 `/ws/live` |
| **Cloudflare Zero Trust 隧道**（`--cf-token`） | 需要（托管在 Cloudflare） | **无需开放任何端口** | 家用 NAS、Mac mini、无公网 IP 主机或严格防火墙 VPS |
| **Tailscale 私有组网** | 不需要 | **无需开放任何端口** | 极致隐私，仅自己手机/电脑私密互连访问 |
| **Cloudflare 临时打洞**（`--quick-tunnel`） | 不需要 | **无需开放任何端口** | 零域名快速临时体验（生成 `https://*.trycloudflare.com`，重启会变化） |

### 方案 1：空白 Linux 云服务器 + 自有域名 + 自动 HTTPS（推荐）

1. 在域名 DNS 中添加一条 **A**（及可选 **AAAA**）记录，将 `teslamate.example.com` 指向云服务器 IP。
2. 在云厂商安全组放行 `22`、`80`、`443`，并在服务器开启系统防火墙：
   ```bash
   sudo ufw allow 22/tcp && sudo ufw allow 80/tcp && sudo ufw allow 443/tcp && sudo ufw allow 443/udp && sudo ufw --force enable
   ```
3. 在刚买好的空白 Ubuntu / Debian / Rocky / Fedora 服务器直接粘贴执行（`--install-docker` 会在未装 Docker 时自动安装；若使用 Alpine Linux 请先手动执行 `apk add docker docker-cli-compose`）：
   ```bash
   curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- \
     --install-docker \
     --dir /opt/teslamate-rs \
     --domain teslamate.example.com \
     --email you@example.com \
     --with-watchtower
   ```
4. 妥善保存终端输出的一次性 **Basic Auth 登录密码** 与 `/opt/teslamate-rs/.env` 中的 `ENCRYPTION_KEY`，随后直接访问 `https://teslamate.example.com/`。

*（如果之前按本地模式部署过、后续想补绑或更换域名，只需原地执行 `--dir /opt/teslamate-rs --domain teslamate.example.com --upgrade`，原有 `.env` 密钥与数据库卷完全保留。注：Cloudflare Tunnel 仅适用于 `amd64`/`arm64` 主机。）*

### 方案 2：Cloudflare Zero Trust 固定域名隧道（免公网 IP / 家用 Mac mini / NAS）

1. 登录 [Cloudflare Zero Trust](https://one.dash.cloudflare.com/) → **Networks → Tunnels** 创建隧道并复制 **Tunnel Token**。
2. 添加 **1 条** Public Hostname 路由，把 `teslamate.example.com` 指向 `http://teslamate-rs:4000`（REST API、看板与 `/ws/live` WebSocket 全部走同一端口）。
3. 执行一键部署：
   ```bash
   curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- \
     --install-docker \
     --dir /opt/teslamate-rs \
     --cf-token "你的_CLOUDFLARE_TUNNEL_TOKEN"
   ```

### 方案 3：Tailscale 纯私有访问（零公网暴露）

将服务严格绑定在回环地址（`--bind 127.0.0.1`），通过 Tailscale 仅向个人设备暴露 HTTPS：
```bash
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- --bind 127.0.0.1
sudo tailscale serve --bg 4000
```

### 方案 4：零域名一键临时体验（`--quick-tunnel`）

```bash
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- --quick-tunnel
```
脚本会自动等待隧道拉起并打印临时 `https://<随机前缀>.trycloudflare.com` 公网地址及生成的网页访问密码。

---

## 3. 买完 VPS 自动装好：`cloud-init` 零接触初始化

主流海外云厂商（Hetzner、DigitalOcean、Vultr、Oracle Cloud 等）创建主机时都支持填写 User Data（`cloud-init`）。复制 [`deploy/cloud-init.yaml`](../deploy/cloud-init.yaml)，将示例中的域名、邮箱、密码和时区替换为你自己的值，主机首次开机即自动完成 UFW、Docker、Caddy 自动 HTTPS 与 TeslaMate-RS 部署。

---

## 4. 交给 AI Coding Agent 全自动部署

习惯用 Claude Code / Cursor / Codex / Antigravity 帮你打理服务器时，可直接把以下提示词发给它：

```text
参考 https://github.com/elvin-li/teslamate-rs，使用 Docker Compose（`scripts/install.sh --install-docker`）在本台 Linux 服务器部署 TeslaMate-RS，为域名 <teslamate.example.com> 启用 Caddy 自动 HTTPS（或使用 `--cf-token` 对接 Cloudflare Tunnel），开启 Basic Auth 访问保护，仅在 ufw 放行 22/80/443，运行 `scripts/doctor.sh` 验证就绪状态后把访问地址告诉我（不要打印密钥）。
```

---

## 5. 定时热备份、可选自动更新与长期运行建议

- **定时热备份（`scripts/backup.sh`）**：`install.sh` 会自动将 `backup.sh` 下载到 `<dir>/scripts/backup.sh`。**切勿**用 Google Drive / iCloud / Dropbox 直接同步运行中的 PostgreSQL 数据目录（极易损坏）。请配合 [`scripts/backup.sh`](../scripts/backup.sh) 与 `cron` 定时导出经过 `gzip -t` 校验的 `pg_dump` 压缩包并自动轮替旧备份（默认不复制 `.env` 防止把明文密钥同步到第三方网盘）：
  ```cron
  15 3 * * * /opt/teslamate-rs/scripts/backup.sh --dir /opt/teslamate-rs --out /var/backups/teslamate --keep 14 >/var/log/teslamate-backup.log 2>&1
  ```
- **可选应用自动更新（`--with-watchtower`）**：[`deploy/docker-compose.watchtower.yml`](../deploy/docker-compose.watchtower.yml) 使用积极维护的 `nickfedor/watchtower:latest` 每天 `04:30` 检查更新。因配置了 `--label-enable` 且仅 `teslamate-rs` 带有该标签，**绝对不会静默升级 PostgreSQL（`database`）**。
- **Mac mini 长期运行提示**：在「系统设置 → 节能」中关闭自动休眠，并开启「断电后自动启动」。
- **安全检查**：建议 VPS 使用 SSH 密钥登录、保持 `AUTH_PASSWORD`（或 Cloudflare Access / Tailscale）开启，并把 `.env` 中的 `ENCRYPTION_KEY` 异地保存至密码管理器。
