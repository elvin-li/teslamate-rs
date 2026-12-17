<div align="center">

<img src="web/public/favicon.svg" width="64" height="64" alt="TeslaMate-RS" />

# TeslaMate-RS

**基于原生 PostgreSQL 的极限效率单二进制 [TeslaMate](https://github.com/teslamate-org/teslamate) Rust 重构版** —— 彻底淘汰 Elixir BEAM 虚拟机、Phoenix LiveView 与外部 Grafana 容器（空闲仅 **`4.1 MB` 内存**、单二进制 **`~7.8–10 MB`**），同时保持与官方库结构（`public.schema_migrations`）及加密令牌（`private.tokens` / `AES.GCM.V1`）的 **100% 双向兼容**。

[English](README.md) | **简体中文**

[核心优势](#核心优势) · [界面与主题](#界面展示与主题矩阵) · [功能特性](#核心功能一览) · [30秒无损迁移](#30-秒无损平滑迁移随时回滚) · [安装部署](#部署方式选择) · [接口与环境变量](#常用-http-api-接口) · [常见问题](#常见问题) · [架构说明](#系统架构与-workspace-模块)

[![CI](https://github.com/elvin-li/teslamate-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/elvin-li/teslamate-rs/actions/workflows/ci.yml)
[![Release Containers & HA Add-on](https://github.com/elvin-li/teslamate-rs/actions/workflows/release-addon.yml/badge.svg)](https://github.com/elvin-li/teslamate-rs/actions/workflows/release-addon.yml)
[![Release](https://img.shields.io/github/v/release/elvin-li/teslamate-rs?color=blue)](https://github.com/elvin-li/teslamate-rs/releases/latest)
[![Stars](https://img.shields.io/github/stars/elvin-li/teslamate-rs?style=flat)](https://github.com/elvin-li/teslamate-rs/stargazers)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-orange)](LICENSE)
[![Rust Edition 2024](https://img.shields.io/badge/rust-edition%202024-000000?logo=rust)](Cargo.toml)

[![Add Home Assistant Add-on Repository](https://my.home-assistant.io/badges/supervisor_add_addon_repository.svg)](https://my.home-assistant.io/redirect/supervisor_add_addon_repository/?repository_url=https%3A%2F%2Fgithub.com%2Felvin-li%2Fteslamate-rs)

<br />

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/overview-dark-ocean.webp" />
  <img src="docs/screenshots/overview-zh-lavender.webp" alt="TeslaMate-RS 车辆总览界面" width="100%" />
</picture>

</div>

---

## 核心优势

- **极低资源，随处可跑（空闲 `4.1 MB` 内存）**：淘汰 BEAM + Grafana 约 `550–650 MB` 常驻开销，在树莓派 Zero 2 W、`512 MB` 小内存云主机、HA Green 或家用 NAS 上都能轻松与 `PostgreSQL 15–19` 同机共存。
- **内置 25 套官方看板，告别 Grafana**：原生内置全部 **25 套官方 TeslaMate 仪表盘**（含 **四轮胎压走势**）与 **月度出行报告**，支持 **GPX 1.1 / CSV 导出** 与 **围栏峰谷分时电价**。
- **30 秒无损迁移，免重新登录**：直连现有官方数据库并沿用原 `ENCRYPTION_KEY`，原有 `109` 条 Ecto 迁移与 `AES.GCM.V1` 令牌即刻生效，且可随时切换回官方容器。
- **零吸血防唤醒 + 实时流高程全覆盖**：纯函数状态机严守防唤醒约束，完整解码 **Text 与 Binary** 特斯拉实时流 WebSocket 帧，支持本地 SRTM `.hgt` `8 字节`零堆内存直读与行程结束即时回填。

---

## 官方原版 vs. TeslaMate-RS（`v0.8.1`）

基于真实生产级 PostgreSQL 数据库实测（`positions` 表 **`1,118 万+`** 行，1 年跨度 **`440 万+`** 行）：

| 对比维度 | 官方原版 (Elixir + Grafana) | TeslaMate-RS（`v0.8.1`） |
| --- | --- | --- |
| **二进制与技术栈** | Elixir BEAM + Phoenix + 独立 Grafana 容器 | **`~7.8 MB`** macOS / **`~8.4–10.0 MiB`** 静态 Linux 单文件（纯 `rustls` 零 OpenSSL，2 线程 Tokio 运行时，`512 KiB` 栈） |
| **前端包体积** | Phoenix LiveView + Grafana（`~300 MB+`） | 编译期 Brotli-11 预压缩内嵌 **Preact 10 + Bulma 1.0 (PurgeCSS) + ECharts 6 + Leaflet 1.9**（**`420.2 KB`**，ECharts 纯按需异步加载） |
| **内存占用** | 多容器常驻 `~550–650 MB` RSS | `vmmap` 实测空闲仅 **`4.1 MB`** / 重负载 1 年多表查询后 **`11.0 MB`** |
| **车辆休眠 DB 连接** | BEAM / Grafana 长连接池常驻 | **归零连接池**（`min_connections = 0`、`idle_timeout = 60s`，车辆休眠后 PG 活跃连接自动归 **`0`**） |
| **磁盘写事务次数** | 逐帧写入 `positions` | `PositionBatcher` **`UNNEST` 微批原子写入**（满 15 帧 / 5 秒 / 状态切换 / `SIGTERM` 强制落盘，减少 **`85%+`** 写事务） |
| **1 年跨度分析耗时** | Grafana 逐面板串行 SQL（1y `行程详情` `12,358 ms`） | 内置只读事务 + `ETag`/gzip 缓存引擎（1y `行程详情` **`124 ms`**、`行程统计` **`135 ms`**、`满电续航估算` **`136 ms`**，缓存命中 **`1.1 ms`**） |
| **PostgreSQL 与结构** | PG 15–17（`public.schema_migrations` + `AES.GCM.V1`） | 支持 **PG 15–19**（直接执行 `109` 条 Ecto 迁移，不建 `_sqlx_migrations`，仅增 `3` 张 `tm_*` 辅助表，原库零改动、免重登） |
| **界面、主题与电价** | 仅英文界面、单一固定围栏电价 | **简体中文 / English**、**6 套明暗双色主题**、**3 档字号密度**（标准 / 紧凑 / 大字护眼）、**峰谷分时电价**、**MQTT/HA 实时状态**、**GPX/CSV 导出** |

---

## 界面展示与主题矩阵

除顶部预览展示的 **香芋奶紫 · 浅色中文** 与 **海盐冰蓝 · 深色** 外，内置 **6 套精选浅色/深色主题（共 12 种组合）** 与 **3 档字体密度**：

<table>
  <tr>
    <td align="center" width="50%">
      <strong>经典默认（Classic Blue）· 浅色</strong><br /><br />
      <img src="docs/screenshots/overview-light.webp" alt="经典默认 浅色总览" width="100%" />
    </td>
    <td align="center" width="50%">
      <strong>海盐冰蓝（Sea Salt Mist）· 深色</strong><br /><br />
      <img src="docs/screenshots/overview-dark-ocean.webp" alt="海盐冰蓝 深色总览" width="100%" />
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <strong>极简钛灰（Brushed Titanium）· 深色</strong><br /><br />
      <img src="docs/screenshots/overview-dark-graphite.webp" alt="极简钛灰 深色总览" width="100%" />
    </td>
    <td align="center" width="50%">
      <strong>抹茶薄荷（Matcha Mint）· 深色</strong><br /><br />
      <img src="docs/screenshots/overview-dark-forest.webp" alt="抹茶薄荷 深色总览" width="100%" />
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <strong>蜜桃奶杏（Peach Macaron）· 浅色</strong><br /><br />
      <img src="docs/screenshots/overview-light-sunset.webp" alt="蜜桃奶杏 浅色总览" width="100%" />
    </td>
    <td align="center" width="50%">
      <strong>四轮胎压走势（第 25 套官方看板）</strong><br /><br />
      <img src="docs/screenshots/tire-pressure.webp" alt="四轮胎压走势" width="100%" />
    </td>
  </tr>
</table>

<table>
  <tr>
    <td align="center" width="50%">
      <strong>电池健康与衰减估算</strong><br /><br />
      <img src="docs/screenshots/battery-health.webp" alt="电池健康仪表盘" width="100%" />
    </td>
    <td align="center" width="50%">
      <strong>数据库状态信息（表体积、行数与索引监控）</strong><br /><br />
      <img src="docs/screenshots/database-info.webp" alt="数据库状态信息" width="100%" />
    </td>
  </tr>
  <tr>
    <td align="center" width="72%">
      <strong>6 套主题配色与 3 档字号密度配置</strong><br /><br />
      <img src="docs/screenshots/settings-themes.webp" alt="主题配色与字号密度设置" width="100%" />
    </td>
    <td align="center" width="28%">
      <strong>移动端座舱（390×844）</strong><br /><br />
      <img src="docs/screenshots/mobile-overview.webp" alt="移动端车辆总览" width="100%" />
    </td>
  </tr>
</table>

---

## 核心功能一览

### 1. 内置 25 套官方 Grafana 仪表盘与一体化驾驶舱
- **彻底告别 Grafana 容器**：后端直接执行全部 **25 套官方 Grafana JSON 仪表盘**（含新增 **四轮胎压走势**）以及原生 **月度出行报告**，支持在 **设置 → 高级** 导入自定义 Grafana JSON。
- **双导航与三档字号密度**：支持 **可折叠左侧边栏** 与 **经典顶部栏**，并提供 **标准舒适**、**紧凑高效**、**大字护眼** 三档字号与间距切换。
- **车机级交互与长途充电停靠点**：WebSocket（`ws/live`）实时推送、居中四轮胎压、ECharts 6 + Leaflet Canvas 联动行程回放（**单次行程** / **时段合并合计**）、**长途旅行合集**地图自动标出 `⚡` 中途充电站，充电记录支持原地改价。

<details>
<summary><strong>点击展开全部 25 套内置官方仪表盘 + 月度报告列表</strong></summary>

| 分组 | 仪表盘文件名（`dashboards_builtin/`） | UID |
| --- | --- | --- |
| **总览与报告** | 月度出行报告（内置）、首页看板（`internal/home.json`） | `monthly-report`、`be2m9kga7b8qoc` |
| **实时与行程** | 车辆总览（`overview.json`） | `kOuP_Fggz` |
| | 行程记录（`drives.json`） | `Y8upc6ZRk` |
| | 行程统计（`drive-stats.json`） | `_7WkNSyWk` |
| | 长途旅行合集（`trip.json`，叠加 `⚡` 充电停靠标记） | `FkUpJpQZk` |
| | 全事件时间轴（`timeline.json`） | `SUBgwtigz` |
| | 车辆状态统计（`states.json`） | `xo4BNRkZz` |
| | 行程详情（`internal/drive-details.json`） | `zm7wN6Zgz` |
| **充电与电池** | 电池健康与衰减（`battery-health.json`） | `jchmRiqUfXgTM` |
| | 电量分布与走势（`charge-level.json`） | `WopVO_mgz` |
| | 充电记录（`charges.json`） | `TSmNYvRRk` |
| | 充电统计（`charging-stats.json`） | `-pkIkhmRz` |
| | 停放静置掉电（`vampire-drain.json`） | `zhHx2Fggk` |
| | 满电续航估算（`projected-range.json`） | `riqUfXgRz` |
| | 充电详情（`internal/charge-details.json`） | `BHhxFeZRz` |
| **效率与足迹** | 温度与能效分析（`efficiency.json`） | `fu4SiQgWz` |
| | 温度分布统计（`temperatures.json`） | `teslamate-temperatures` |
| | 四轮胎压走势（`tire-pressure.json`） | `teslamate-tire-pressure` |
| | 停放地点（`locations.json`） | `ZzhF-aRWz` |
| | 到访地点统计（`visited.json`） | `RG_DxSmgk` |
| **车队与系统** | 里程表（`mileage.json`） | `NjtMTFggz` |
| | 全局统计（`statistics.json`） | `1EZnXszMk` |
| | 固件更新历史（`updates.json`） | `IiC07mgWz` |
| | 税务里程报表（`reports/dutch-tax.json`） | `lBIoQIggk` |
| | 数据库信息（`database-info.json`） | `jchmDbInfo` |

</details>

### 2. 地理围栏峰谷分时电价（TOU Tariffs）
- 在 **地理围栏** 编辑界面直接配置多段峰谷电价（支持如 `22:00–08:00` 跨夜谷电），非侵入式存储于 `tm_geofence_tariffs`（`ON DELETE CASCADE`）。
- 充电结束自动按本地时区采样时间分段计费，支持 **一键填充国内峰谷预设** 与 **保存并重算该围栏历史充电费用**（`PUT /api/geofences/{id}/tariffs`）。

### 3. 零吸血防唤醒、二进制流解析与即时海拔回填
- **纯函数防唤醒状态机（`tm-core`）**：在 `TryingToSleep`、`Asleep`、`Offline` 期间严禁调用唤醒接口（包括 `Suspended` 状态下的 `StreamInactive` 严格遵守 `retry_after` 退避），精准识别哨兵、预热、未锁车与 OTA 状态。
- **Text + Binary 实时流 & SRTM 自动兜底**：同时解析特斯拉流接口的 `Text` 与 `Binary` WebSocket 帧（`tm-crypto-api`）；流静默超过 60 秒时自动启用本地 `.hgt` `8 字节`偏移直读（零堆内存占用）；行程结束立即唤醒后台地形回填任务并自动清理看板缓存。
- **平滑停机保障**：重启续接进行中行程/充电，`SIGINT` / `SIGTERM` 强制落盘缓存坐标并优雅关闭 WebSocket。

### 4. GPX/CSV 导出、健康探针与 Basic Auth 访问保护
- **数据导出**：支持单次行程 **GPX 1.1** 轨迹导出（含海拔 `<ele>`、UTC 时间、速度/功率/SOC 扩展字段），以及行程与充电记录 UTF-8 BOM **CSV 导出**（Excel 打开不乱码）。
- **运维与安全**：提供 `/health` 与检查数据库连通性的 `/health/ready` 探针、看板 `ETag` / `304` 协商缓存、`/api/*` 自动 Gzip 压缩，以及可选 HTTP Basic Auth（`AUTH_USERNAME` / `AUTH_PASSWORD`，健康探针豁免）。

### 5. 增量加密云备份与历史拼接清理
所有数据工具集成在 **设置 → 高级 · 数据与云备份**：
- **FastCDC 内容切片加密云备份**：滚动哈希切片（`SHA-256` 去重 + Gzip + `ENCRYPTION_KEY` 端到端 `AES-256-GCM` 加密），仅上传变化块至 **Google Cloud Storage**、**Google Drive**、**S3 兼容存储** 或 **WebDAV**。
- **本地 PostgreSQL 备份**：按需 `pg_dump` 压缩快照、Gzip 完整性校验与保留份数裁剪（自动定时默认关闭 `BACKUP_SCHEDULE_HOURS=0`）。
- **历史拼接与残片清理**：合并被网络中断拆分的行程或充电记录并重算电耗曲线，清理微小碎片或合并跨 `car_id` 档案。

### 6. MQTT / Home Assistant 实时状态与多账号联动
- **MQTT 与实时状态徽章**：完整兼容 `teslamate/cars/{id}/...` 主题与 Home Assistant 自动发现，`FxHashMap` 脏检查省流省电；侧边栏底部与设置页实时展示 MQTT/HA 连接状态、Broker、最近上报时间与报错信息。
- **多账号与国区/海外自适应**：多特斯拉 OAuth 账号独立管理与容灾路由（`tm_accounts` + `private.tokens`），支持免密钥 OpenStreetMap（`WGS-84`）及国内高德纠偏（`GCJ-02`）开关，内置 Model Y 焕新版 Juniper / Y L / Model 3 Highland / S / X / Cybertruck 等写实车型立绘。

---

## 30 秒无损平滑迁移（随时回滚）

由于 TeslaMate-RS 共享官方 Ecto 库结构（`public.schema_migrations`）与 `Cloak.Ciphers.AES.GCM` 密钥体系（仅额外增加 `tm_accounts`、`tm_car_accounts`、`tm_geofence_tariffs` 三张隔离辅助表，绝不修改任何官方表），现有用户迁移 **无需重新登录或转换数据库**：

1. **停止** 官方 `teslamate` 与 `grafana` 容器（保持现有 PostgreSQL 运行）。
2. **启动 `teslamate-rs`**：使用相同的 `DATABASE_*` 参数与完全一致的 `ENCRYPTION_KEY`（可用 [deploy/docker-compose.external-db.yml](deploy/docker-compose.external-db.yml)、Home Assistant Add-on `external` 模式或原生二进制）。
3. **打开 `4000` 端口**：历史行程、充电记录、地理围栏与 OAuth 令牌即刻完整呈现并继续无损采集。
4. **随时无损回滚**：停掉 `teslamate-rs`、重新启动官方容器即可瞬间切回。

---

## 部署方式选择

运行依赖 PostgreSQL **15–19**（需启用 `cube` 与 `earthdistance` 扩展）。按需选择以下任意方式：

### 方式 A：一键 Docker 安装脚本（Linux / VPS / NAS）
```bash
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh
```
支持 `--dir <目录>`、`--port <端口>`、`--version <版本>` 与 `--no-start`（自动生成安全随机 `.env` 密钥并启动容器）。

### 方式 B：Home Assistant Add-on 加载项（内置 PG17 或连接外部库）
1. 点击顶部 **Add Repository** 徽章，或在 HA **设置 → 加载项 → 加载项商店 → 仓库** 中添加 `https://github.com/elvin-li/teslamate-rs`。
2. 安装 **TeslaMate-RS** 并选择数据库模式：
   - **`database_mode: embedded`**（默认）：容器内自带极省内存的 PostgreSQL 17（`shared_buffers=32MB`、`max_connections=20`、`jit=off`），数据存入 `/data/pgdata` 随 HA 快照备份。
   - **`database_mode: external`**：完全不启动内置数据库（**0 MB** 额外 DB 内存），直接连接 `core-postgres`、NAS 或现有 `PG 15–19`（填入原 `encryption_key`）。

详见 [teslamate-rs/DOCS.md](teslamate-rs/DOCS.md)。

### 方式 C：Docker Compose（多架构 `amd64` / `arm64`）
```bash
cp .env.example .env
# 编辑 ENCRYPTION_KEY、POSTGRES_PASSWORD / DATABASE_PASS 与 TZ（如 Asia/Shanghai）
docker compose up -d

# 如需同时拉起内置 Mosquitto MQTT 服务：
docker compose --profile mqtt up -d
```
- 默认 [docker-compose.yml](docker-compose.yml) 启动调优版 `postgres:17-alpine`（`mem_limit: 192m`）与 `ghcr.io/elvin-li/teslamate-rs:latest`（`mem_limit: 64m`、`read_only: true`）。
- 连接宿主机/NAS 已有数据库请使用：
  ```bash
  docker compose -f deploy/docker-compose.external-db.yml up -d
  ```

### 方式 D：预编译静态二进制 & 一键部署 PostgreSQL 脚本
可直接在 [最新 Release 页面](https://github.com/elvin-li/teslamate-rs/releases/latest) 下载开箱即用的 `linux-amd64` / `linux-arm64` 静态二进制文件及 `.sha256` 校验。

如需在 Linux / 树莓派 / Armbian / macOS 上快速初始化低内存 PostgreSQL：
```bash
chmod +x scripts/setup-postgres.sh
./scripts/setup-postgres.sh

# 树莓派 / Armbian 非交互式超低内存档：
./scripts/setup-postgres.sh --profile ultra-lean --non-interactive

# 已有 PostgreSQL（跳过软件安装，仅建库与调优）：
./scripts/setup-postgres.sh --skip-install --non-interactive
```
配套配置与 SQL 模板见 [deploy/postgres-lowmem.conf](deploy/postgres-lowmem.conf)、[deploy/init-teslamate-db.sql](deploy/init-teslamate-db.sql) 与 [.env.example](.env.example)。

> **关于 `SUPERUSER` 说明**：官方迁移 `20240929084639_recreate_geo_extensions.sql` 会重建 `cube` 与非受信任扩展 `earthdistance`。首次迁移完成后可根据需要收回权限：`sudo -u postgres psql -c "ALTER ROLE teslamate NOSUPERUSER;"`。

### 方式 E：源码原生编译（macOS `launchd` / Linux `systemd`）
```bash
cd web && npm ci && npm run build && cd ..
cargo build --release --bin teslamate-rs

# macOS Apple Silicon 一键启动（自动优先匹配 Homebrew PG 19 / 18 / 17）：
./deploy/run-macos.sh
```
后台托管模板见 [deploy/com.teslamate.rs.plist](deploy/com.teslamate.rs.plist)（macOS）和 [deploy/teslamate-rs.service](deploy/teslamate-rs.service)（Linux `systemd`，限制 `MemoryMax=64M`）。

---

## 常用 HTTP API 接口

| 接口 | 用途 |
| --- | --- |
| `GET /health` · `GET /health/ready` | 存活与数据库就绪检查探针（始终免 Basic Auth） |
| `GET /api/bootstrap` · `GET /ws/live` | 前端初始化数据（含 `mqtt_status`、多账号摘要）与实时 WebSocket 推送 |
| `GET /api/grafana/dashboards`（`/{uid}`） | 仪表盘列表与定义，支持单调 `ETag` / `304 Not Modified` |
| `GET/PUT /api/geofences/{id}/tariffs` | 读写地理围栏分时电价规则并触发历史充电费用重算 |
| `GET /api/drives/{id}/gpx` | 导出单次行程 WGS-84 GPX 1.1 轨迹（含海拔、UTC 时间、速度/功率/SOC） |
| `GET /api/drives/export.csv` · `/api/charges/export.csv` | 导出行程或充电记录为 UTF-8 BOM RFC-4180 CSV |

---

## 环境变量说明

所有环境变量由 [`crates/tm-bin/src/config.rs`](crates/tm-bin/src/config.rs) 解析，完全兼容官方 TeslaMate 命名：

| 分类 | 变量名 | 默认值 | 说明 |
| --- | --- | --- | --- |
| **数据库** | `DATABASE_URL` | *未设置* | 完整 Postgres URL（优先于拆分字段） |
| | `DATABASE_USER` | `postgres` | PostgreSQL 用户名 |
| | `DATABASE_PASS` | `postgres` | PostgreSQL 密码 |
| | `DATABASE_HOST` | `localhost` | PostgreSQL 主机地址 |
| | `DATABASE_PORT` | `5432` | PostgreSQL 端口 |
| | `DATABASE_NAME` | `teslamate` | 数据库名 |
| | `DATABASE_SOCKET_DIR` | *未设置* | Unix Domain Socket 目录（可选） |
| | `DATABASE_POOL_SIZE` | `3` | 最大连接数（空闲 60 秒后仍自动缩容至 `0`） |
| | `DATABASE_TIMEOUT` | `60000` | SQL 查询超时时间（毫秒） |
| | `DATABASE_SSL` | `false` | TLS 模式（`false`、`true` 或 `noverify`） |
| | `DATABASE_SSL_CA_CERT_FILE` | *未设置* | PostgreSQL 自定义 CA 证书路径 |
| **加密与服务** | `ENCRYPTION_KEY` | *未设置* | `AES.GCM.V1` 令牌与云备份端到端加密密钥（迁移老库时须与原版一致） |
| | `PORT` | `4000` | HTTP / WebSocket 监听端口 |
| | `HTTP_BINDING_ADDRESS` | `0.0.0.0` | HTTP 服务监听地址 |
| | `AUTH_USERNAME` | `admin` | HTTP Basic Auth 用户名（配置了 `AUTH_PASSWORD` 后生效） |
| | `AUTH_PASSWORD` | *未设置* | 可选网页访问密码（`/health` 与 `/health/ready` 探针豁免） |
| | `TZ` | `UTC` | 运行时区（如 `UTC`、`America/New_York`、`Europe/Berlin`、`Asia/Shanghai`） |
| **采集与数据** | `IMPORT_DIR` | *未设置* | TeslaFi / CSV 历史导入目录 |
| | `SRTM_CACHE_DIR` | *未设置* | 本地 `.hgt` 高程缓存目录 |
| | `DEFAULT_GEOFENCE` | *未设置* | 未命中地理围栏时的默认位置名称 |
| | `DISABLE_TERRAIN` | `false` | 禁用 SRTM 地形高程直读 |
| | `DISABLE_TESLA_API` | `false` | 仅看板只读模式（关闭 Tesla API 轮询与流式推送） |
| | `TESLA_WSS_USE_VIN` | `false` | Tesla Streaming WebSocket 握手强制使用 VIN |
| | `GRAFANA_DASHBOARDS_DIR` | *未设置* | 自定义外部 Grafana JSON 仪表盘覆盖目录 |
| **MQTT 与 HA** | `DISABLE_MQTT` | `false` | 禁用 MQTT 客户端 |
| | `MQTT_HOST` | `localhost` | MQTT Broker 地址 |
| | `MQTT_PORT` | `1883` | MQTT Broker 端口 |
| | `MQTT_USERNAME` / `MQTT_PASSWORD` | *未设置* | MQTT 鉴权用户名与密码 |
| | `MQTT_NAMESPACE` | *未设置* | 可选 MQTT 主题前缀 |
| | `MQTT_TLS` | `false` | 启用 MQTT TLS（`rustls`） |
| | `MQTT_TLS_ACCEPT_INVALID_CERTS` | `false` | 跳过 MQTT 自签名证书校验 |
| | `MQTT_HOME_ASSISTANT_DISCOVERY` | `false` | 开启 Home Assistant MQTT 自动发现 |
| | `MQTT_HOME_ASSISTANT_DISCOVERY_PREFIX` | `homeassistant` | HA Discovery 发现前缀 |
| **备份管理** | `BACKUP_DIR` | *未设置* | 本地 `.sql.gz` 备份及云同步暂存目录 |
| | `BACKUP_SCHEDULE_HOURS` | `0` | 本地自动定时备份间隔小时数（`0` 为关闭自动备份） |
| | `BACKUP_RETENTION_COUNT` | `14` | 本地备份最大保留份数（`0` 为保留全部） |
| | `PG_DUMP_BIN` | *未设置* | 自定义 `pg_dump` 可执行文件路径 |

---

## 常见问题

- **会误唤醒休眠中的车辆吗？**
  不会。`tm-core` 状态机在 `TryingToSleep`、`Asleep`、`Offline` 下仅做不会唤醒车机的状态检查，睡眠或离线时主动断开 Streaming，并在收到限流/静默事件时严格遵守 `retry_after`。
- **从官方 TeslaMate 切过来之后还能切回去吗？**
  可以。`teslamate-rs` 直接运行官方 109 条 Ecto 迁移且不修改任何官方表结构（仅使用 3 张 `tm_*` 前缀辅助表），停止后即可随时切回官方容器。
- **同时支持国际版和中国区特斯拉账号吗？**
  支持。程序会根据令牌自动路由国际区与国区 Owner API / Streaming 地址，并支持多账号并行管理与故障转移。
- **地图显示需要申请第三方地图 Key 吗？**
  不需要。内置 Leaflet 1.9 地图默认使用免密钥 `WGS-84` OpenStreetMap 底图，在设置页也可一键切换高德纠偏（`GCJ-02`）坐标。

---

## 系统架构与 Workspace 模块

```mermaid
flowchart LR
  Tesla["Tesla Owner API / Streaming WS"] --> API["tm-crypto-api<br/>(Vault AES-GCM 与 OAuth)"]
  API --> Core["tm-core<br/>(纯函数防唤醒状态机)"]
  Core --> DB["tm-db<br/>(零空闲连接池 / 批写入 / 分析引擎)"]
  Core --> IO["tm-io<br/>(MQTT / SRTM 8B直读 / 地理围栏)"]
  DB --> PG["PostgreSQL 15-19<br/>(完全兼容官方 Ecto 库结构)"]
  IO --> Broker["MQTT Broker / Home Assistant"]
  Bin["tm-bin<br/>(2线程 Tokio / Axum / Brotli 前端 / 云备份)"] --> Core
  Bin --> DB
  Bin --> IO
```

| Crate | 核心职责 | 主要源码模块 |
| --- | --- | --- |
| [`crates/tm-db`](crates/tm-db) | 官方 Ecto 迁移执行器（`migrations_ecto/` 共 `109` 条 SQL）、`min_connections=0` 连接池、`UNNEST` 微批写入、`close_drive`、分时电价、Grafana SQL 引擎与列式分析查询 | `migrate.rs`、`pool.rs`、`batcher.rs`、`grafana_engine.rs`、`tariffs.rs`、`maintenance.rs` |
| [`crates/tm-crypto-api`](crates/tm-crypto-api) | `Cloak.Ciphers.AES.GCM`（`AES.GCM.V1`）加解密、多账号 OAuth Token 自动刷新、Owner API 与 Streaming WS（Text + Binary JSON 帧解码） | `vault.rs`、`oauth.rs`、`owner_api.rs`、`streaming.rs` |
| [`crates/tm-core`](crates/tm-core) | 零 I/O 纯函数防唤醒车辆状态机、单位换算与实时遥测摘要 | `machine.rs`、`summary.rs`、`units.rs`、`types.rs` |
| [`crates/tm-io`](crates/tm-io) | `rumqttc` 脏检查 MQTT 发布器 + 实时连接状态监控、HA 自动发现、零堆内存 8 字节 SRTM 高程直读、OSM 逆地理缓存与地理围栏 | `mqtt.rs`、`home_assistant.rs`、`srtm.rs`、`geocoder.rs`、`geofence.rs`、`importer.rs` |
| [`crates/tm-bin`](crates/tm-bin) | 受限 2-Worker Tokio 入口、Axum REST/WS/GPX/CSV 服务、Basic Auth、Brotli-11 静态资源路由、本地 `pg_dump` 与 FastCDC 增量云备份 | `main.rs`, `web.rs`, `assets.rs`, `grafana_store.rs`, `backup.rs`, `cloud_backup.rs`, `config.rs` |

### 跟进上游官方演进
根目录 [UPSTREAM_COMMIT](UPSTREAM_COMMIT) 记录了当前对齐的官方基准版本（`v4.5.0`，并跟进融合了上游 `#6092`、`#5867`、`#5637` 等修复与功能）。可通过 `./scripts/sync_upstream_check.sh` 配合 [UPSTREAM_UPGRADE_GUIDE.md](UPSTREAM_UPGRADE_GUIDE.md) 比对上游迁移、阈值、MQTT 主题与仪表盘 SQL 变更。

---

## 开源协议

遵循 **AGPL-3.0-or-later**（[LICENSE](LICENSE)），与上游 [teslamate-org/teslamate](https://github.com/teslamate-org/teslamate) 保持一致。
