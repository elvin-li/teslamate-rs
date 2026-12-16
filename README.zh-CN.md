<div align="center">

<img src="web/public/favicon.svg" width="64" height="64" alt="TeslaMate-RS" />

# TeslaMate-RS

**基于原生 PostgreSQL 的极限效率单二进制 [TeslaMate](https://github.com/teslamate-org/teslamate) Rust 重构版** —— 彻底淘汰 Elixir BEAM 虚拟机、Phoenix LiveView 与外部 Grafana 容器，同时保持与官方库结构（`public.schema_migrations`）及加密令牌（`private.tokens` / `AES.GCM.V1`）的 **100% 双向兼容**。

[English](README.md) | **简体中文**

[![CI](https://github.com/elvin-li/teslamate-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/elvin-li/teslamate-rs/actions/workflows/ci.yml)
[![Release Containers & HA Add-on](https://github.com/elvin-li/teslamate-rs/actions/workflows/release-addon.yml/badge.svg)](https://github.com/elvin-li/teslamate-rs/actions/workflows/release-addon.yml)
[![Version](https://img.shields.io/badge/version-v0.7.3-blue)](https://github.com/elvin-li/teslamate-rs/releases/tag/v0.7.3)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-orange)](LICENSE)
[![Rust Edition 2024](https://img.shields.io/badge/rust-edition%202024-000000?logo=rust)](Cargo.toml)

[![Add Home Assistant Add-on Repository](https://my.home-assistant.io/badges/supervisor_add_addon_repository.svg)](https://my.home-assistant.io/redirect/supervisor_add_addon_repository/?repository_url=https%3A%2F%2Fgithub.com%2Felvin-li%2Fteslamate-rs)

<br />

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/overview-dark-ocean.webp" />
  <img src="docs/screenshots/overview-light.webp" alt="TeslaMate-RS 车辆总览界面" width="100%" />
</picture>

</div>

---

## 官方原版 vs. TeslaMate-RS 核心指标对比

基于真实生产级 PostgreSQL 17 数据库实测（`positions` 表 **`1,118 万+`** 行，1 年跨度 **`440 万+`** 行）：

| 对比维度 | 官方原版 (Elixir + Grafana) | TeslaMate-RS (`v0.7.3`) |
| --- | --- | --- |
| **二进制与技术栈** | Elixir BEAM + Phoenix + 独立 Grafana 容器 | **`7.6 MB`** 单一 Rust 可执行文件（纯 `rustls` 零 OpenSSL，2 线程受限 Tokio 运行时，`512 KiB` 栈） |
| **前端包体积** | Phoenix LiveView + Grafana（`~300 MB+`） | 编译期 Brotli-11 预压缩内嵌 **Preact 10 + Bulma 1.0 + ECharts 6 + Leaflet 1.9** SPA（**`~420 KB`**，`430,254 bytes`，ECharts 纯按需异步加载） |
| **内存占用** | 多容器常驻 `~550–650 MB` RSS | `vmmap` 实测空闲仅 **`4.1 MB`** / 连续跑 5 个 1 年重报表后 **`11.0 MB`** |
| **车辆休眠 DB 连接** | BEAM / Grafana 长连接池常驻 | **归零连接池**（`min_connections = 0`、`idle_timeout = 60s`，车辆休眠后 PG 活跃连接自动归 **`0`**） |
| **磁盘写事务次数** | 逐帧写入 `positions` | `PositionBatcher` **`UNNEST` 微批原子写入**（满 15 帧 / 5 秒 / 状态切换 / `SIGTERM` 强制落盘，减少 **`85%+`** 写事务） |
| **1 年跨度分析耗时** | Grafana 逐面板串行 SQL（1y `行程详情` `12,358 ms`） | 内置 `BEGIN TRANSACTION READ ONLY` + gzip 缓存引擎（1y `行程详情` **`124 ms`**、`行程统计` **`135 ms`**、`满电续航估算` **`136 ms`**、`电量分布` **`286 ms`**，缓存命中 **`1.1 ms`**） |
| **数据库与密钥共生** | 官方 Ecto 迁移与 `Cloak.Ciphers.AES.GCM` | **100% 双向兼容**：直接读写 `public.schema_migrations`（共 `109` 条迁移，绝不新建 `_sqlx_migrations`），原 `ENCRYPTION_KEY` 直接解密 `private.tokens`，**免重新登录** |
| **本地化与界面体验** | 仅英文界面、割裂双端口 | 单端口一体化驾驶舱，支持 **简体中文 / English**、**5 套浅色/深色精选主题**、移动端 `390×844` 零横向溢出 |

---

## 界面展示与主题矩阵

除顶部预览展示的 **经典默认（Classic Blue）** 明/暗双色外，还内置 **4 套重新设计的明/暗双色主题**（旧版主题 ID 会自动平滑迁移）：

<table>
  <tr>
    <td align="center" width="50%">
      <strong>极简石墨 · 深色（简体中文）</strong><br /><br />
      <img src="docs/screenshots/overview-dark-graphite.webp" alt="极简石墨 深色中文总览" width="100%" />
    </td>
    <td align="center" width="50%">
      <strong>深海钴蓝 · 深色（English）</strong><br /><br />
      <img src="docs/screenshots/overview-dark-ocean.webp" alt="深海钴蓝 深色英文总览" width="100%" />
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <strong>森林松绿 · 深色（English）</strong><br /><br />
      <img src="docs/screenshots/overview-dark-forest.webp" alt="森林松绿 深色英文总览" width="100%" />
    </td>
    <td align="center" width="50%">
      <strong>落日暖陶 · 浅色（简体中文）</strong><br /><br />
      <img src="docs/screenshots/overview-light-sunset.webp" alt="落日暖陶 浅色中文总览" width="100%" />
    </td>
  </tr>
</table>

<table>
  <tr>
    <td align="center" width="72%">
      <strong>电池健康与衰减分析（180 ms 服务端全库估算）</strong><br /><br />
      <img src="docs/screenshots/battery-health.webp" alt="电池健康仪表盘" width="100%" />
    </td>
    <td align="center" width="28%">
      <strong>移动端座舱（390×844 · 零溢出）</strong><br /><br />
      <img src="docs/screenshots/mobile-overview.webp" alt="移动端车辆总览" width="100%" />
    </td>
  </tr>
</table>

---

## 核心功能一览

### 1. 内置 24 套官方 Grafana 仪表盘与一体化驾驶舱
- **彻底告别 Grafana 容器**：在 Rust 后端直接解析并执行全部 **24 套官方 Grafana JSON 仪表盘** 以及内置 **月度出行报告**，同时支持在 **设置 → 高级** 导入自定义 Grafana JSON 模板。
- **双导航布局切换**：支持高效的 **可折叠左侧边栏**（24 套看板一键直达）与 **经典顶部栏** 模式自由切换。
- **车机级交互体验**：WebSocket（`ws/live`）毫秒级实时推送状态、居中四轮胎压监测、ECharts 6 + Leaflet Canvas 联动轨迹回放（支持 **单次行程** 与 **时段合并合计** 双模式）、充电明细页支持原地修改单次电费与单价。

<details>
<summary><strong>点击展开全部 24 套内置官方仪表盘 + 月度报告列表</strong></summary>

| 分组 | 仪表盘文件名（`dashboards_builtin/`） | UID |
| --- | --- | --- |
| **总览与报告** | 月度出行报告（内置）、首页看板（`internal/home.json`） | `monthly-report`、`be2m9kga7b8qoc` |
| **实时与行程** | 车辆总览（`overview.json`） | `kOuP_Fggz` |
| | 行程记录（`drives.json`） | `Y8upc6ZRk` |
| | 行程统计（`drive-stats.json`） | `_7WkNSyWk` |
| | 长途旅行合集（`trip.json`） | `FkUpJpQZk` |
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
| | 停放地点（`locations.json`） | `ZzhF-aRWz` |
| | 到访地点统计（`visited.json`） | `RG_DxSmgk` |
| **车队与系统** | 里程里程表（`mileage.json`） | `NjtMTFggz` |
| | 全局统计（`statistics.json`） | `1EZnXszMk` |
| | 固件更新历史（`updates.json`） | `IiC07mgWz` |
| | 税务里程报表（`reports/dutch-tax.json`） | `lBIoQIggk` |
| | 数据库信息（`database-info.json`） | `jchmDbInfo` |

</details>

### 2. 零吸血防唤醒与断电无损续接
- **纯函数防唤醒状态机（`tm-core`）**：在 `TryingToSleep`（尝试休眠）、`Asleep` 和 `Offline` 状态下严禁调用会唤醒车辆网关的 `vehicle_data` 接口，精确识别哨兵模式、空调预热、车门未锁、OTA 更新等豁免状态。
- **平滑接管与零内存海拔**：进程重启或崩溃恢复时自动接管未关闭的 `drives` / `charging_processes`，`SIGINT` / `SIGTERM` 退出前强制 Flush 内存缓冲点位；SRTM `.hgt` 海拔直读器仅按 **8 字节 `read_exact_at`** 偏移读取，常驻堆内存严格为 **0 字节**。

### 3. 本地备份、FastCDC 加密增量云备份与历史记录合并
集成于 **设置 → 高级 · 数据与云备份**：
- **内容分块增量云备份**：基于 FastCDC 滚动哈希分块（`SHA-256` 去重 + gzip + 可选 `ENCRYPTION_KEY` AES-256-GCM 端到端加密），每次仅上传变更数据块，支持 **Google Cloud Storage**、**Google Drive**、**S3 兼容存储** 与 **WebDAV**。
- **本地 `pg_dump` 快照管理**：支持按需手动备份、Gzip CRC 完整性校验与保留份数自动清理（定时自动备份默认**关闭**，`BACKUP_SCHEDULE_HOURS=0`）。
- **碎片行程/充电合并与孤儿清理**：支持将相邻分段行程或分段充电一键合并并按官方公式重算能耗/效率，清理极短无效碎片，或执行跨车辆档案合并。

### 4. Home Assistant 生态深度支持与多账号管理
- **100% MQTT 契约兼容**：支持全部 `teslamate/cars/{id}/...` 主题、字段级别脏检查发布（杜绝无效广播风暴）、`command/logging` 指令控制与 HA MQTT 自动发现。
- **多账号 + 免密钥地图 + 写实车型外观**：支持同时管理多个 Tesla 账号凭证，零密钥 OpenStreetMap（`WGS-84`）底图 + 一键高德纠偏（`GCJ-02`）切换，自动匹配 Model Y 焕新版（Juniper）/ Model Y L / Model 3 焕新版 / Model S / X / Cybertruck 外观与车身配色。

---

## 30 秒老库无损接管（随时无损回退官方版）

由于表结构、迁移版本表（`public.schema_migrations`）与密文算法（`AES.GCM.V1`）100% 沿用官方规范，老用户切换**无需重新登录 Tesla 账号，也无需导出导入数据**：

1. **停止**官方的 `teslamate` 与 `grafana` 容器（保持原有的 `database` 容器或本机 PostgreSQL 运行）。
2. **使用原有环境变量启动 `teslamate-rs`**：保持原有的 `DATABASE_*` 参数和 `ENCRYPTION_KEY` 不变（可使用 [deploy/docker-compose.external-db.yml](deploy/docker-compose.external-db.yml)、HA Add-on `external` 模式或原生二进制）。
3. **浏览器打开 `4000` 端口**：所有历史行程、充电账单、地理围栏立即加载可用，并直接续接实时采集。
4. **随时切回官方版**：只需停止 `teslamate-rs` 并重新拉起官方容器即可，全程不产生 `_sqlx_migrations` 等私有污染表。

---

## 四种部署方式

运行环境需 PostgreSQL 15–17 及 `contrib` 扩展 **`cube`** 与 **`earthdistance`**：

### 方式 A：Home Assistant Add-on（支持内置低内存 PG17 或外接数据库）
1. 点击顶部 **Add Repository** 徽章，或在 HA **设置 → 加载项 → 加载项商店 → 仓库** 中添加：`https://github.com/elvin-li/teslamate-rs`。
2. 安装 **TeslaMate-RS** 并按需选择 `database_mode`：
   - **`embedded`**（默认免折腾）：容器内自动拉起极简调优的 PostgreSQL 17（`shared_buffers=32MB`、`max_connections=20`、`jit=off`），数据持久化在 `/data/pgdata`（随 HA 快照自动备份），未填密钥时自动生成 `/data/.encryption_key`。
   - **`external`**（零额外数据库开销）：跳过启动内置 PostgreSQL，直接连接 `core-postgres`、NAS 或已有 TeslaMate 数据库（填入原 `encryption_key` 即可免登录接管）。

完整配置说明见 [teslamate-rs/DOCS.md](teslamate-rs/DOCS.md)。

### 方式 B：极简 Docker Compose（多架构 `amd64` / `arm64`）
```bash
cp .env.example .env
# 编辑 .env 中的 ENCRYPTION_KEY 与 POSTGRES_PASSWORD / DATABASE_PASS
docker compose up -d

# 如需附带轻量 Mosquitto MQTT Broker：
docker compose --profile mqtt up -d
```
- 默认 [docker-compose.yml](docker-compose.yml) 启动低内存调优的 `postgres:17-alpine`（`mem_limit: 192m`、`shared_buffers=32MB`、`jit=off`）与 `ghcr.io/elvin-li/teslamate-rs:latest`（`mem_limit: 64m`、`read_only: true`）。
- 对接既有宿主机 / NAS PostgreSQL，使用外部数据库编排文件：
  ```bash
  docker compose -f deploy/docker-compose.external-db.yml up -d
  ```

### 方式 C：一键 PostgreSQL 安装与低内存调优脚本（Linux / 树莓派 / Armbian / macOS）
一键完成 `postgresql` + `postgresql-contrib` 安装、低内存档位调优（`ultra-lean` 适合 `<= 2 GB` 内存；`balanced` 适合 `> 2 GB`）、建库授权、启用 `cube`/`earthdistance` 与 `.env` 生成：

```bash
chmod +x scripts/setup-postgres.sh
./scripts/setup-postgres.sh

# 树莓派 / Armbian 无人值守极简模式：
./scripts/setup-postgres.sh --profile ultra-lean --non-interactive

# 已有 PostgreSQL（跳过软件安装，仅建库授权与低内存调优）：
./scripts/setup-postgres.sh --skip-install --non-interactive
```

独立调优与 SQL 参考模板见：[deploy/postgres-lowmem.conf](deploy/postgres-lowmem.conf)、[deploy/init-teslamate-db.sql](deploy/init-teslamate-db.sql)、[.env.example](.env.example)。

> **关于初始 `SUPERUSER` 权限的说明**：官方迁移文件 `20240929084639_recreate_geo_extensions.sql` 会执行 `DROP EXTENSION IF EXISTS cube CASCADE; CREATE EXTENSION earthdistance`，而 PostgreSQL 17 默认禁止非超级用户重建 `earthdistance`。首次迁移完成后如需收紧权限，可执行 `sudo -u postgres psql -c "ALTER ROLE teslamate NOSUPERUSER;"`。

### 方式 D：源码原生编译（macOS `launchd` / Linux `systemd`）
```bash
cd web && npm ci && npm run build && cd ..
cargo build --release --bin teslamate-rs

# macOS Apple Silicon 后台守护启动包装脚本：
./deploy/run-macos.sh
```
服务模板见 [deploy/com.teslamate.rs.plist](deploy/com.teslamate.rs.plist)（macOS）与 [deploy/teslamate-rs.service](deploy/teslamate-rs.service)（Linux `systemd`，含 `MemoryMax=64M` 护栏）。

---

## 环境变量速查表

完整配置定义位于 [`crates/tm-bin/src/config.rs`](crates/tm-bin/src/config.rs)，100% 沿用官方命名：

| 类别 | 变量名 | 默认值 | 说明 |
| --- | --- | --- | --- |
| **数据库** | `DATABASE_URL` | *未设置* | 完整 Postgres 连接串（设置后覆盖下方分拆项） |
| | `DATABASE_USER` | `postgres` | PostgreSQL 用户名 |
| | `DATABASE_PASS` | `postgres` | PostgreSQL 密码 |
| | `DATABASE_HOST` | `localhost` | PostgreSQL 主机名 |
| | `DATABASE_PORT` | `5432` | PostgreSQL 端口 |
| | `DATABASE_NAME` | `teslamate` | PostgreSQL 数据库名 |
| | `DATABASE_SOCKET_DIR` | *未设置* | Unix Domain Socket 目录（可选） |
| | `DATABASE_POOL_SIZE` | `3` | 最大连接数（空闲 60 秒后仍自动缩容至 `0`） |
| | `DATABASE_TIMEOUT` | `60000` | SQL 查询超时时间（毫秒） |
| | `DATABASE_SSL` | `false` | TLS 模式（`false`、`true` 或 `noverify`） |
| | `DATABASE_SSL_CA_CERT_FILE` | *未设置* | PostgreSQL 自定义 CA 证书路径 |
| **加密与服务** | `ENCRYPTION_KEY` | *未设置* | `AES.GCM.V1` 令牌与云备份端到端加密密钥（迁移老库时须与原版一致） |
| | `PORT` | `4000` | HTTP / WebSocket 监听端口 |
| | `HTTP_BINDING_ADDRESS` | `0.0.0.0` | HTTP 服务监听地址 |
| | `TZ` | `UTC` | 运行时区（容器/HA 推荐 `Asia/Shanghai`） |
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

## 系统架构与 Workspace 模块

```mermaid
flowchart LR
  Tesla["Tesla Owner API / Streaming WS"] --> API["tm-crypto-api<br/>(Vault AES-GCM 与 OAuth)"]
  API --> Core["tm-core<br/>(纯函数防唤醒状态机)"]
  Core --> DB["tm-db<br/>(零空闲连接池 / 批写入 / 分析引擎)"]
  Core --> IO["tm-io<br/>(MQTT / SRTM 8B直读 / 地理围栏)"]
  DB --> PG["PostgreSQL 15-17<br/>(完全兼容官方 Ecto 库结构)"]
  IO --> Broker["MQTT Broker / Home Assistant"]
  Bin["tm-bin<br/>(2线程 Tokio / Axum / Brotli 前端 / 云备份)"] --> Core
  Bin --> DB
  Bin --> IO
```

| Crate | 核心职责 | 主要源码模块 |
| --- | --- | --- |
| [`crates/tm-db`](crates/tm-db) | 官方 Ecto 迁移执行器（`migrations_ecto/` 共 `109` 条 SQL）、`min_connections=0` 连接池、`UNNEST` 微批写入、`close_drive`、Grafana SQL 引擎与列式分析查询 | `migrate.rs`、`pool.rs`、`batcher.rs`、`grafana_engine.rs`、`maintenance.rs` |
| [`crates/tm-crypto-api`](crates/tm-crypto-api) | `Cloak.Ciphers.AES.GCM`（`AES.GCM.V1`）加解密、多账号 OAuth Token 自动刷新、Owner API 与 Streaming WS | `vault.rs`、`oauth.rs`、`owner_api.rs`、`streaming.rs` |
| [`crates/tm-core`](crates/tm-core) | 零 I/O 纯函数防唤醒车辆状态机、单位换算与实时遥测摘要 | `machine.rs`、`summary.rs`、`units.rs`、`types.rs` |
| [`crates/tm-io`](crates/tm-io) | `rumqttc` 脏检查 MQTT 发布器、HA 自动发现、零堆内存 8 字节 SRTM 高程直读、OSM 逆地理缓存与地理围栏 | `mqtt.rs`、`home_assistant.rs`、`srtm.rs`、`geocoder.rs`、`geofence.rs`、`importer.rs` |
| [`crates/tm-bin`](crates/tm-bin) | 受限 2-Worker Tokio 入口、Axum REST/WS 服务、Brotli-11 静态资源路由、本地 `pg_dump` 与 FastCDC 增量云备份 | `main.rs`、`web.rs`、`assets.rs`、`grafana_store.rs`、`backup.rs`、`cloud_backup.rs`、`config.rs` |

### 跟进上游官方演进
根目录 [UPSTREAM_COMMIT](UPSTREAM_COMMIT) 记录了当前对齐的官方基准版本（`v4.5.0` 以及官方 Rust 参考 PR `pr-5881-sqlx` / `pr-5955-mqtt`）。可通过 `./scripts/sync_upstream_check.sh` 配合 [UPSTREAM_UPGRADE_GUIDE.md](UPSTREAM_UPGRADE_GUIDE.md) 自动比对上游新增数据库迁移、车辆状态阈值、MQTT Topic 与仪表盘 SQL 差异。

---

## 开源协议

遵循 **AGPL-3.0-or-later**（[LICENSE](LICENSE)），与上游 [teslamate-org/teslamate](https://github.com/teslamate-org/teslamate) 保持一致。
