# TeslaMate-RS 常见问题与故障排查指南

[English](FAQ.md) | **简体中文** · [返回 README](../README.zh-CN.md)

快速导航：[通用与兼容性](#1-通用与兼容性) · [防唤醒、睡眠与遥测高程](#2-防唤醒睡眠与遥测高程) · [仪表盘、地图与分时电价](#3-仪表盘地图与分时电价) · [安全认证、反向代理与网络](#4-安全认证反向代理与网络) · [备份、恢复与迁移](#5-备份恢复与迁移) · [故障排查](#6-故障排查)

---

## 1. 通用与兼容性

<details>
<summary><strong>TeslaMate-RS 与官方原版 TeslaMate 有什么核心区别？</strong></summary>

- **单二进制（`~7.8–10 MB`），零 BEAM / 零 Grafana 容器**：彻底移除 Elixir BEAM 虚拟机、Phoenix LiveView 与独立 Grafana 容器，由原生 Rust 后端搭配内嵌 Preact + ECharts + Leaflet 驾驶舱实现（空闲内存仅 `4.1 MB`、重负载 `11.0 MB`）。
- **数据库完全双向兼容**：直接执行官方 `109` 条 Ecto 迁移（`public.schema_migrations`），使用完全一致的 `Cloak.Ciphers.AES.GCM`（`AES.GCM.V1`）加解密 `private.tokens`。
- **开箱即用增强功能**：内置全部 25 套官方看板（含 **四轮胎压走势**）与 **月度出行报告**、地理围栏 **峰谷分时电价**、**GPX 1.1 / CSV 导出**、FastCDC 增量加密云备份、历史拼接修复与 **MQTT/HA 实时状态监控**。

</details>

<details>
<summary><strong>会修改官方原版库结构吗？切过来之后还能安全回滚吗？</strong></summary>

**可以随时 100% 无损回滚**。TeslaMate-RS 绝不修改任何官方表结构，也不会建立 `_sqlx_migrations`。它仅增加 14 张带 `tm_` 前缀的隔离辅助表（`public` 下 7 张 + `private` 下 7 张），官方容器完全不受影响。停掉 `teslamate-rs` 并重新启动官方 `teslamate` + `grafana`（使用同一个数据库与 `ENCRYPTION_KEY`）即可无缝切回。

</details>

<details>
<summary><strong>如何安全获取特斯拉 OAuth 访问令牌（Access / Refresh Token）？</strong></summary>

切勿在不可信的第三方网站输入特斯拉账号密码！建议在本地电脑使用开源离线工具（例如 [Tesla Auth](https://github.com/adriankumpf/tesla_auth)，支持 macOS / Linux / Windows）登录生成 **Access Token** 与 **Refresh Token**，然后粘贴到 TeslaMate-RS 的登录 / 账号管理页面。令牌会立即使用你的 `ENCRYPTION_KEY` 按 `AES.GCM.V1` 加密存入 `private.tokens`。

</details>

<details>
<summary><strong>支持中国区（国区）与国际区账号吗？支持多车辆/多账号吗？</strong></summary>

支持。程序会自动识别 Token JWT 内容并在国际区（`owner-api.teslamotors.com` / `streaming.vn.teslamotors.com`）与国区（`owner-api.vn.cloud.tesla.cn` / `streaming.vn.cloud.tesla.cn`）之间自动路由，无需手动切换。在 **设置 → 账号管理** 中还可同时绑定多个特斯拉账号并自动故障转移。

</details>

<details>
<summary><strong>支持哪些 PostgreSQL 版本？可以和 Immich / Nextcloud 共用一个 PostgreSQL 实例吗？</strong></summary>

支持 **PostgreSQL 15–19**（需安装 `contrib` 中的 `cube` 和 `earthdistance` 扩展）。

如果宿主机上的 PostgreSQL 同时服务于 **Immich、Nextcloud** 等其他程序，请务必在初始化时加上 `--no-tune` 参数，避免修改全局 `max_connections` 或 `shared_buffers`：

```bash
./scripts/setup-postgres.sh --skip-install --no-tune --non-interactive
```

</details>

<details>
<summary><strong>如何单独部署 PostgreSQL 19（专库独享或多应用合一共享）？</strong></summary>

一体式 Docker 栈与 HA 加载项默认使用 `PostgreSQL 17` 以兼顾开箱即用与内置 `pg_dump 17`。若希望在宿主机 **单独部署 PostgreSQL 18 或 19**，可消除容器叠加层损耗、用单一 PG 19 实例通过隔离数据库同时托管多款应用（如 `teslamate` 与 `immich`）共享操作系统页缓存，并支持原生 Unix Domain Socket（`DATABASE_SOCKET_DIR`）：

- **macOS（Homebrew）**：执行 `./scripts/setup-postgres.sh --pg-version 19`（若已安装 PG `19 / 18 / 17`，也可加 `--skip-install` 自动探测）。
- **Debian / Ubuntu（PGDG 官方源）**：先从 `apt.postgresql.org` 安装 `postgresql-19 postgresql-contrib-19`，再执行 `./scripts/setup-postgres.sh --skip-install --non-interactive`（与其他服务合用请加 `--no-tune`，首次启动完成后可加 `--revoke-superuser`）。
- **Alpine / 外部 Docker**：Alpine 可直接传 `--pg-version 19`；外部容器或宿主机库可用 `scripts/install.sh --external-db --db-host <地址>` 连接。
- **跨大版本重要提醒**：切勿将 PG 17 的原始数据目录直接挂载给 PG 19 启动——请通过 `pg_dump`/恢复 或 `pg_upgrade` 迁移；且 PG 19 备份需使用同版本 `pg_dump 19`（可通过 `PG_DUMP_BIN` 指定）。

</details>

<details>
<summary><strong>Home Assistant 加载项应选 embedded 还是 external 模式？</strong></summary>

- **`database_mode: embedded`（默认）**：适合全新安装。加载项内部自带超低内存 PostgreSQL 17（`shared_buffers=32MB`、`jit=off`），数据保存在 `/data/pgdata`，随 HA 快照一并备份。
- **`database_mode: external`**：适合已有 `core-postgres`、NAS 数据库或迁移老库的用户，容器内 **0 MB 额外数据库内存开销**，通过相对路径路由（`base: './'` 并保持尾部 `/`）支持 HA Ingress 免密无缝嵌入。

</details>

<details>
<summary><strong>预编译安装包支持哪些系统架构？为什么 GitHub Packages (GHCR) 只显示 Linux？</strong></summary>

- **GitHub Packages (`ghcr.io/elvin-li/teslamate-rs`)** 分发的是 **Docker / OCI 容器镜像（`linux/amd64`、`linux/arm64`、`linux/arm/v7`）**——所有标准容器镜像均基于 Linux 构建，在 macOS（Docker Desktop / OrbStack）与 Windows（Docker Desktop / WSL2）下均可直接拉取运行，同时配套提供 Home Assistant 加载项镜像（`amd64` 与 `aarch64`）。注：可选 `cloudflare/cloudflared` 隧道仅支持 `amd64`/`arm64`。
- **GitHub Releases** 则提供覆盖 **6 大常见平台** 的原生免配置单文件二进制及 `.sha256` / `SHA256SUMS` 校验：
  - **Linux 静态二进制（`musl`）**：`linux-amd64`、`linux-arm64`、`linux-armv7`
  - **macOS**：`darwin-arm64`（Apple Silicon M 系列）、`darwin-amd64`（Intel）
  - **Windows**：`windows-amd64.exe`
- 在 macOS 上使用 `./scripts/install-binary.sh` 会自动清理 Gatekeeper 隔离属性；若通过浏览器手动下载，首次运行前需执行 `xattr -d com.apple.quarantine teslamate-rs-* && chmod +x teslamate-rs-*`。

</details>

---

## 2. 防唤醒、睡眠与遥测高程

<details>
<summary><strong>会误唤醒休眠中的特斯拉车辆（产生吸血耗电）吗？</strong></summary>

不会。`crates/tm-core/src/machine.rs` 在类型系统层面严格约束防唤醒逻辑：
1. 在 `TryingToSleep`、`Asleep`、`Offline` 状态下严禁调用会唤醒车机的 `vehicle_data` 接口，仅查询不会唤醒车辆的摘要状态。
2. 车辆休眠或离线时立即断开特斯拉 Streaming WebSocket。
3. 在 `Suspended` 状态下收到 `StreamInactive` 事件会严格遵守 `retry_after` 退避冷却，同时精准判断哨兵模式、预热空调、车门未锁与 OTA 更新状态。

</details>

<details>
<summary><strong>为什么某次行程的海拔高度曲线空白或缺失？SRTM 本地缓存如何工作？</strong></summary>

TeslaMate-RS 同时通过 **特斯拉实时流（已完整支持 Text 与 Binary WebSocket 帧解码）** 与 **本地 SRTM `.hgt` 高程瓦片（`SRTM_CACHE_DIR`）** 采集海拔：
- 当实时流未携带海拔或静默超过 60 秒时，系统会以零堆内存、仅 `8 字节` 磁盘偏移直读本地 `.hgt` 瓦片。
- 每次行程结束时会自动触发后台地形回填任务补全缺失点位，并在完成后立即清理仪表盘缓存。
- **Docker 用户注意**：请确认 Compose 已挂载 `./srtm:/srtm` 并设置 `SRTM_CACHE_DIR=/srtm`（最新版 `docker-compose.yml` 与 `install.sh` 已默认开启）。如需关闭地形查询可设 `DISABLE_TERRAIN=true`。

</details>

<details>
<summary><strong>断网、重启或断电会丢失正在进行的行程或充电记录吗？</strong></summary>

- **优雅停机**：收到 `SIGINT` / `SIGTERM` 时，`PositionBatcher` 会把内存缓冲区内所有待写入位置一次性刷盘，并优雅断开 WebSocket。
- **重启续接**：重启时自动续接未关闭的 `drives` 与 `charging_processes`，并在离线充电恢复时修正边界值避免负电量。
- **历史拼接**：如因极端断网导致同一趟行程被拆成多段，可在 **设置 → 高级 · 历史数据拼接** 中一键合并相邻行程或充电记录并重算曲线。

</details>

<details>
<summary><strong>如何减少对 SSD 或树莓派 SD 卡的写入磨损？</strong></summary>

- **`PositionBatcher` 批量写入**：采用 PostgreSQL `UNNEST` 批量插入，每满 15 帧、5 秒或状态切换时提交一次，写入事务次数减少 **`85%+`**。
- **连接池休眠归零**：`min_connections = 0` + `60s` 空闲回收，车辆休眠时数据库活跃连接数为 **`0`**。
- 推荐模板启用了 `wal_compression = on` 与 `checkpoint_completion_target = 0.9`，大幅降低 WAL 写入放大。

</details>

---

## 3. 仪表盘、地图与分时电价

<details>
<summary><strong>如何导入自定义 Grafana JSON 仪表盘？内置看板有几套？</strong></summary>

内置全部 **25 套官方看板**（含第 25 套 **四轮胎压走势**）与 **月度出行报告**，均带单调 `ETag` / `304` 协商缓存。自定义看板支持两种方式：
1. 在网页端 **设置 → 高级** 直接粘贴 Grafana 原始 JSON 内容导入。
2. 设置环境变量 `GRAFANA_DASHBOARDS_DIR` 指向自定义 `.json` 目录。

</details>

<details>
<summary><strong>如何配置跨夜谷电（例如 22:00–08:00 峰谷分时电价）并重算历史电费？</strong></summary>

进入 **地理围栏**，点击编辑某个围栏（如 `家`），可添加多个时段规则（支持 `22:00–08:00` 跨夜时间段，也可一键套用峰谷预设），点击 **保存并重算**（`PUT /api/geofences/{id}/tariffs`）。之后每次在该围栏充电结束都会按本地 `TZ` 时区精准分段计费。

</details>

<details>
<summary><strong>为什么国内地图轨迹与底图有一点偏移？</strong></summary>

内置 Leaflet 1.9 默认使用免密钥 `WGS-84` OpenStreetMap 底图；在国内切换到高德等国内底图时，请在 **设置** 中开启 **`GCJ-02` 坐标纠偏** 开关即可精准贴合道路。

</details>

<details>
<summary><strong>如何导出 GPX 轨迹、CSV 表格或清理碎片记录？</strong></summary>

- **GPX 1.1**：在 **行程详情** 顶部点击 **GPX**（`GET /api/drives/{id}/gpx`），包含海拔、UTC 时间以及速度/功率/SOC 扩展属性。
- **CSV**：在 **行程记录** / **充电记录** 工具栏点击 **CSV**，输出带 `UTF-8 BOM` 的标准表格（Excel 打开中文地址不乱码）。
- **合并与清理**：在 **设置 → 高级** 可合并拆分行程/充电、清理无效零里程微碎片或合并跨 `car_id` 档案。

</details>

---

## 4. 安全认证、反向代理与网络

<details>
<summary><strong>如何开启网页密码保护，同时不影响 Docker 与 Uptime Kuma 健康监控？</strong></summary>

在 `.env` 中设置 `AUTH_USERNAME`（默认 `admin`）与强密码 `AUTH_PASSWORD`（或安装时传 `--with-auth`）。开启后所有页面、API 与 WebSocket 均受 HTTP Basic Auth 保护，仅 **4 个健康探针豁免免密访问**：
- `/health`、`/health/ready`、`/api/health`、`/api/health/ready`

公网访问前请务必通过 Nginx、Caddy、Traefik、Cloudflare Tunnel 或 Tailscale 启用 HTTPS 加密！关于海外云主机一键自动 HTTPS、Cloudflare 隧道与 `cloud-init` 零接触部署，详见 [云服务器与公网部署指南](CLOUD_DEPLOY.zh-CN.md)。

</details>

<details>
<summary><strong>Nginx / Caddy / Traefik 反向代理配置模板（含 /ws/live WebSocket）</strong></summary>

以下示例假设本机 `4000` 端口运行 TeslaMate-RS，域名为 `teslamate.example.com`：

**Caddy（`Caddyfile`）**：
```caddyfile
teslamate.example.com {
    reverse_proxy 127.0.0.1:4000
}
```
*（Caddy 会自动透传 `/ws/live` 所需的 WebSocket 升级头。）*

**Nginx（`/etc/nginx/sites-available/teslamate.conf`）**：
```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}

server {
    listen 443 ssl http2;
    server_name teslamate.example.com;

    # ssl_certificate / ssl_certificate_key ...

    location / {
        proxy_pass http://127.0.0.1:4000;
        proxy_http_version 1.1;
        proxy_set_header Host $http_host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Forwarded-Host $http_host;
        proxy_set_header X-Forwarded-Port $server_port;

        # /ws/live 实时遥测 WebSocket 必需配置
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_read_timeout 300s;
    }
}
```

**Traefik（加在 `teslamate-rs` 容器 `labels:` 下）**：
```yaml
labels:
  - "traefik.enable=true"
  - "traefik.http.routers.teslamate.rule=Host(`teslamate.example.com`)"
  - "traefik.http.routers.teslamate.entrypoints=websecure"
  - "traefik.http.routers.teslamate.tls.certresolver=letsencrypt"
  - "traefik.http.services.teslamate.loadbalancer.server.port=4000"
```

</details>

<details>
<summary><strong>内置 Mosquitto MQTT Broker 直接暴露在公网安全吗？</strong></summary>

不建议暴露到公网。`docker-compose.yml` 中的可选 `mosquitto` 使用免密配置，默认仅绑定 `127.0.0.1:1883`（`MQTT_BIND_ADDR=127.0.0.1`），宿主机外无法直连，而同一 Compose 网络内的 `teslamate-rs` 可通过 `mosquitto:1883` 正常通信。如确需局域网客户端连接，请设为内网 IP 或自建带账密 TLS 的 Broker。

</details>

---

## 5. 备份、恢复与迁移

<details>
<summary><strong>如何从官方 Docker 版 TeslaMate 平滑迁移过来？</strong></summary>

1. 记下原官方 `.env` 中的 `ENCRYPTION_KEY`、`DATABASE_USER`、`DATABASE_PASS`（或 `POSTGRES_PASSWORD`）与 `DATABASE_NAME`。
2. 停止官方 `teslamate` 和 `grafana` 容器（保持原 PostgreSQL 运行）。
3. 执行外部库模式安装模板：
   ```bash
   curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- --external-db
   ```
4. 将原 `ENCRYPTION_KEY` 与数据库参数填入新 `.env`（如需跨容器连通请配置好同一 Docker 网络或 `DATABASE_HOST`），然后执行 `docker compose up -d`。

</details>

<details>
<summary><strong>如何手动备份与恢复 .sql.gz 数据库快照？</strong></summary>

**内置本地与云备份（推荐）**：
- 在 **设置 → 高级 · 数据与云备份** 中可手动触发或配置 FastCDC 增量加密云备份（支持 **Google Cloud Storage**、**Google Drive**、**S3 兼容存储**、**WebDAV**）。
- **外部 PostgreSQL 18/19 注意事项**：Docker 版镜像内自带 `pg_dump` 17，如果连接外部 PG 18 或 PG 19，容器内 `pg_dump` 17 会因主版本较低而拒绝导出。请改用宿主机同版本 `pg_dump` 备份，或使用静态二进制方式部署并配置 `PG_DUMP_BIN` 指向对应版本的 `pg_dump`。

**Docker Compose 手动备份与恢复**：
```bash
# 导出压缩备份
docker compose exec -T database pg_dump -U teslamate -d teslamate | gzip > ./backups/manual-backup.sql.gz

# 恢复备份（务必先停止 teslamate-rs，避免连接占用）
docker compose stop teslamate-rs
docker compose exec -T database psql -U teslamate -d postgres -c "DROP DATABASE IF EXISTS teslamate; CREATE DATABASE teslamate OWNER teslamate;"
gunzip -c ./backups/manual-backup.sql.gz | docker compose exec -T database psql -v ON_ERROR_STOP=1 -U teslamate -d teslamate
docker compose start teslamate-rs
```

**原生系统 PostgreSQL 手动恢复**：
```bash
sudo systemctl stop teslamate-rs
sudo -u postgres psql -c "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = 'teslamate' AND pid <> pg_backend_pid();"
sudo -u postgres psql -c "DROP DATABASE IF EXISTS teslamate; CREATE DATABASE teslamate OWNER teslamate;"
gunzip -c /var/lib/teslamate/backups/manual-backup.sql.gz | sudo -u postgres psql -v ON_ERROR_STOP=1 -d teslamate
sudo systemctl start teslamate-rs
```

</details>

<details>
<summary><strong>如果不小心丢失了 ENCRYPTION_KEY 会怎样？</strong></summary>

`ENCRYPTION_KEY` 用于加密 `private.tokens` 中的特斯拉凭证及云备份的客户端加密块，**丢失后无法找回**：
- 你历史采集的所有行程、充电、地理围栏数据 **全部完好无损**，只需用新密钥启动后在 **设置 → 账号管理** 重新粘贴一次新生成的 OAuth 令牌即可。
- 但此前启用端到端加密上传的云端备份切片将无法解密。请务必异地妥善备份 `.env`！

</details>

---

## 6. 故障排查

<details>
<summary><strong>第一步：运行只读自检脚本 doctor.sh</strong></summary>

任何异常都建议先运行 `./scripts/doctor.sh` 一键排查配置权限、占位符密钥、`/health/ready`、`/api/bootstrap`、MQTT 状态、PostgreSQL 扩展与迁移数量、`pg_dump` 版本匹配度及目录可写性（**全程只读且绝不回显任何密码密钥**）：

```bash
./scripts/doctor.sh --dir ./teslamate-rs
# 若为 systemd 原生部署或自定义端口：
./scripts/doctor.sh --env-file /etc/teslamate/teslamate.env --url http://127.0.0.1:4000
```

</details>

<details>
<summary><strong>首次启动报错："must be superuser to create extension earthdistance"</strong></summary>

官方 Ecto 迁移 `20240929084639_recreate_geo_extensions.sql` 会执行 `DROP EXTENSION IF EXISTS cube CASCADE; CREATE EXTENSION earthdistance;`，在 PostgreSQL 15–19 中该扩展要求初始化用户具备 `SUPERUSER` 权限。

确认宿主机已安装 `postgresql-contrib` 后执行：
```bash
sudo -u postgres psql -c "ALTER ROLE teslamate WITH SUPERUSER;"
```
等待 TeslaMate-RS 首次启动完成迁移（`/health/ready` 返回正常）后，如处于多业务共享库环境，可执行以下命令收回超级用户权限：
```bash
./scripts/setup-postgres.sh --revoke-superuser --user teslamate --db teslamate
```

</details>

<details>
<summary><strong>页面显示黄色 "MQTT 未连接" 或日志不停刷 MQTT 连接失败</strong></summary>

未显式关闭时系统默认开启 MQTT 发布。如果你不打算接入 MQTT Broker 或 Home Assistant：
1. 在 `.env` 中添加 `DISABLE_MQTT=true`。
2. 重启生效（`docker compose up -d` 或 `sudo systemctl restart teslamate-rs`）。

如果需要使用 Compose 自带 Mosquitto，请保持 `DISABLE_MQTT=false`、`MQTT_HOST=mosquitto`，并使用 `docker compose --profile mqtt up -d`（或安装脚本加 `--with-mqtt`）。

</details>

<details>
<summary><strong>Docker 容器无法写入 backups / import / srtm 目录（Permission denied）</strong></summary>

镜像默认以最小权限加固运行（`read_only: true`、`cap_drop: [ALL]`），宿主机需提前存在 `./backups`、`./import`、`./srtm` 目录。若在 Linux 上由 Docker 守护进程自动创建成了属主异常的目录，或受 SELinux 拦截，请检查 `ls -ld backups import srtm`。

</details>

<details>
<summary><strong>忘记网页 Basic Auth 密码 / 特斯拉接口返回 401</strong></summary>

- **重置网页密码**：修改 `.env` 中的 `AUTH_PASSWORD=...`（或留空 `AUTH_PASSWORD=` 关闭认证），然后重启服务生效。
- **特斯拉 API 401 / Token 失效**：前往 **设置 → 账号管理** 查看过期状态，使用 [Tesla Auth](https://github.com/adriankumpf/tesla_auth) 重新生成令牌后粘贴更新即可。

</details>

<details>
<summary><strong>容器无法启动：提示 "Set ENCRYPTION_KEY in .env" 或 "Set POSTGRES_PASSWORD or DATABASE_PASS in .env"</strong></summary>

`docker-compose.yml` 与 `deploy/docker-compose.external-db.yml` 均要求在 `.env` 中配置非空密钥。可直接运行 `./scripts/install.sh` 自动生成 `.env`，或复制 `.env.example` 为 `.env` 后手动填入 `ENCRYPTION_KEY` 与 `DATABASE_PASS` / `POSTGRES_PASSWORD`。

</details>

<details>
<summary><strong>4000 端口被占用怎么办？</strong></summary>

将 `.env` 中的 `PORT=4000` 改为任意空闲端口（如 `4001`）并重启即可，Compose 端口映射与程序监听端口都会自动联动。一键安装脚本也可直接传 `--port 4001`。

</details>
