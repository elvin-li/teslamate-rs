<div align="center">

<img src="web/public/favicon.svg" width="64" height="64" alt="TeslaMate-RS" />

# TeslaMate-RS

**基于原生 PostgreSQL 的极限效率单二进制 [TeslaMate](https://github.com/teslamate-org/teslamate) Rust 重构版** —— 彻底淘汰 Elixir BEAM 虚拟机、Phoenix LiveView 与外部 Grafana 容器（空闲仅 **`4.1 MB` 内存**、单二进制 **`~7.8–10 MB`**），同时保持与官方库结构（`public.schema_migrations`）及加密令牌（`private.tokens` / `AES.GCM.V1`）的 **100% 双向兼容**。

[English](README.md) | **简体中文**

[核心优势](#核心优势) · [为什么这么快](#为什么这么快) · [界面与主题](#界面展示与主题矩阵) · [功能特性](#核心功能一览) · [30秒无损迁移](#30-秒无损平滑迁移随时回滚) · [安装部署](#部署方式选择) · [接口与环境变量](#常用-http-api-接口) · [常见问题](#常见问题) · [安全自证](#安全自证与零信任核验) · [架构原理](#架构原理与-workspace-模块)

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

## 官方原版 vs. TeslaMate-RS（`v0.9.6`）

基于真实生产级 PostgreSQL 数据库实测（`positions` 表 **`1,127 万+`** 行，1 年跨度 **`440 万+`** 行）：

| 对比维度 | 官方原版 (Elixir + Grafana) | TeslaMate-RS（`v0.9.6`） |
| --- | --- | --- |
| **二进制与技术栈** | Elixir BEAM + Phoenix + 独立 Grafana 容器 | **`~7.8 MB`** macOS / **`~8.4–10.0 MiB`** 静态 Linux 单文件（纯 `rustls` 零 OpenSSL，2 线程 Tokio 运行时，`512 KiB` 栈） |
| **前端包体积** | Phoenix LiveView + Grafana（`~300 MB+`） | 编译期 Brotli-11 预压缩内嵌 **Preact 10 + Bulma 1.0 (PurgeCSS) + ECharts 6 + Leaflet 1.9**（**`452.9 KiB`**，`463,787 bytes`，ECharts 6 与代码拆分的 Leaflet 1.9 均视口按需加载） |
| **内存占用** | 多容器常驻 `~550–650 MB` RSS | `vmmap` 实测空闲仅 **`4.1 MB`** / 重负载 1 年多表查询后 **`11.0 MB`** |
| **车辆休眠 DB 连接** | BEAM / Grafana 长连接池常驻 | **归零连接池**（`min_connections = 0`、`idle_timeout = 60s`，车辆休眠后 PG 活跃连接自动归 **`0`**） |
| **磁盘写事务次数** | 逐帧写入 `positions` | `PositionBatcher` **`UNNEST` 微批原子写入**（满 15 帧 / 5 秒 / 状态切换 / `SIGTERM` 强制落盘，减少 **`85%+`** 写事务） |
| **1 年跨度分析耗时** | Grafana 逐面板串行 SQL（1y `行程详情` `12,358 ms`） | 内置只读事务 + `ETag`/gzip 缓存引擎（1y `行程详情` **`124 ms`**、`行程统计` **`135 ms`**、`满电续航估算` **`136 ms`**，缓存命中 **`1.1 ms`**） |
| **PostgreSQL 与结构** | PG 15–17（`public.schema_migrations` + `AES.GCM.V1`） | 支持 **PG 15–19**（直接执行 `109` 条 Ecto 迁移，不建 `_sqlx_migrations`，仅增 `14` 张 `tm_*` 辅助表：`public` 7 张 + `private` 7 张，原库零改动、免重登） |
| **界面、主题与电价** | 仅英文界面、单一固定围栏电价 | **简体中文 / English**、**6 套明暗双色主题**、**3 档字号密度**（标准 / 紧凑 / 大字护眼）、**峰谷分时电价**、**MQTT/HA 实时状态**、**GPX/CSV 导出**、**全模块化独立开关**（24h 时间轴、多段旅程、年度回顾、PNG 战报卡、挪车折叠、只读 MCP、纯 Rust Web Push、多设备只读令牌） |

### 为什么这么快

| **`~100×`** 1 年查询提速 | **`~130×+`** 空闲内存降幅 | **`85%+`** 磁盘写事务减少 | **`0`** 休眠期 DB 连接 |
| :---: | :---: | :---: | :---: |
| **`124 ms`** 冷查询（缓存 **`1.1 ms`**）<br />对比原版 `12,358 ms`（`440 万+` 点） | **`4.1 MB`** 空闲 · **`11.0 MB`** 1 年重负载<br />对比原版 `~550–650 MB` BEAM + Grafana | `PositionBatcher` **`UNNEST`** 微批写入<br />（满 15 帧 / 5 秒 / 切状态 / `SIGTERM`） | `min_connections = 0`、`idle_timeout = 60s`<br />+ **`0 B`** SRTM 堆内存（`8B` 磁盘偏移直读） |

```text
1 年跨度「行程详情」查询耗时（440 万+ 行 positions 实测）
  官方原版 (Elixir + Grafana)   ████████████████████  12,358 ms
  TeslaMate-RS（冷查询）        ▏                       124 ms  （提速 ~100 倍；行程统计 135 ms / 续航估算 136 ms）
  TeslaMate-RS（ETag 缓存命中） ▏                       1.1 ms  （304 Not Modified）

应用常驻物理内存（不含 PostgreSQL）
  官方 BEAM + Grafana           ████████████████████   ~600 MB  （~550–650 MB）
  TeslaMate-RS（1 年重负载后）  ▍                      11.0 MB  （降低 ~50–60 倍）
  TeslaMate-RS（车辆休眠空闲）  ▏                       4.1 MB  （降低 ~130 倍+）

前端资源体量（预压缩）
  Grafana + Phoenix 前端        ████████████████████  ~300 MB+
  TeslaMate-RS Brotli-11 SPA    ▏                     452.9 KiB  （ECharts 6 与代码拆分 Leaflet 1.9 均视口懒加载）
```

没有任何玄学——核心在于消除了每一层的无效开销：
- **零跨进程序列化跳转**：看板 SQL 直接在进程内通过 `BEGIN TRANSACTION READ ONLY`、单次排序移动分位数与服务端降采样执行，告别 Phoenix → HTTP → Grafana → 浏览器多跳转发。
- **毫秒级缓存与极简前端**：单调 `ETag` + `304` + 原地零拷贝 `GrafanaStore` 单飞缓存让二次打开低至 **`1.1 ms`**；内嵌 **`452.9 KiB`** Brotli-11 SPA 对 Leaflet CSS/JS 独立分块并基于视口按需加载，首屏秒开。
- **`UNNEST` 批量原子落盘（写事务 `-85%+`）**：`PositionBatcher` 把高频坐标打包为数组一次写入，显著减少 WAL 写入放大，延长树莓派 SD 卡与 SSD 寿命。
- **连接池休眠归零与受限运行时**：2-Worker Tokio（`512 KiB` 栈）搭配 `rustls`（零 OpenSSL），车辆休眠 60 秒后连接池自动缩容至 **`0`**。
- **零堆内存地形直读**：SRTM `.hgt` 瓦片通过 `8 字节` `read_exact_at` 偏移直读，不把整块高程网格加载进内存。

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
- **彻底告别 Grafana 容器**：后端直接执行全部 **25 套官方 Grafana JSON 仪表盘**（含新增 **四轮胎压走势**）以及原生 **月度出行报告**，支持在 **设置 → 高级** 粘贴自定义 Grafana 原始 JSON 导入。
- **双导航与三档字号密度**：支持 **可折叠左侧边栏**（侧边栏直达 **23** 套看板 + **2** 套内部/税务报表看板，共 25 套官方看板）与 **经典顶部栏**，并提供 **标准舒适**、**紧凑高效**、**大字护眼** 三档字号与间距切换。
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

由于 TeslaMate-RS 共享官方 Ecto 库结构（`public.schema_migrations`）与 `Cloak.Ciphers.AES.GCM` 密钥体系（仅额外增加 `14` 张 `tm_*` 前缀隔离辅助表：`public` 下 7 张 `tm_manual_charge_costs`、`tm_geofence_tariffs`、`tm_feature_prefs`、`tm_journeys`、`tm_journey_drives`、`tm_place_overrides`、`tm_weather_cache`；`private` 下 7 张 `tm_accounts`、`tm_car_accounts`、`tm_device_tokens`、`tm_pairing_codes`、`tm_web_push_vapid`、`tm_web_push_subs`、`tm_web_push_log`，绝不修改任何官方表），现有用户迁移 **无需重新登录或转换数据库**：

1. **停止** 官方 `teslamate` 与 `grafana` 容器（保持现有 PostgreSQL 运行）。
2. **启动 `teslamate-rs`**：使用相同的 `DATABASE_*` 参数与完全一致的 `ENCRYPTION_KEY`（可用 [deploy/docker-compose.external-db.yml](deploy/docker-compose.external-db.yml)、Home Assistant Add-on `external` 模式或原生二进制）。
3. **打开 `4000` 端口**：历史行程、充电记录、地理围栏与 OAuth 令牌即刻完整呈现并继续无损采集。
4. **随时无损回滚**：停掉 `teslamate-rs`、重新启动官方容器即可瞬间切回。

---

## 部署方式选择

运行依赖 PostgreSQL **15–19**（需启用 `cube` 与 `earthdistance` 扩展）。按需选择以下任意方式：

### 方式 A：一键 Docker & 云服务器（VPS）安装脚本
```bash
# 本地 / NAS 一键安装（自动识别时区、生成随机密钥并拉起低内存 PG17 栈）：
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh

# 空白海外 VPS 一步到位（自动装 Docker、绑定域名 Caddy 自动 HTTPS、Basic Auth 密码与自动更新）：
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- \
  --install-docker --dir /opt/teslamate-rs --domain teslamate.example.com --email you@example.com --with-watchtower

# 零开放端口 Cloudflare 隧道（无域名也可加 --quick-tunnel 生成临时 HTTPS）：
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- \
  --install-docker --cf-token "你的_CLOUDFLARE_TUNNEL_TOKEN"

# 原地升级镜像与叠加配置（自动保留现有 .env 与数据卷）：
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- --upgrade
```
同时支持 `--dir <目录>`（默认 `./teslamate-rs`；若已在仓库根目录执行可传 `--dir .`）、`--port <端口>`、`--version <版本>`（`0.8.1` 或 `v0.8.1`）、`--tz <时区>`、`--bind <监听IP>`、`--with-mqtt`、`--external-db`（`--db-host`）、`--email <邮箱>`、`--with-auth`、`--auth-user <用户名>`、`--auth-password <密码>`、`--no-auth`、`--status`、`--logs`、`--uninstall`（`--purge`）与 `--no-start`（注：`cloudflare/cloudflared` 隧道仅提供 `amd64`/`arm64` 镜像）。

> 使用 Hetzner、DigitalOcean、Vultr、Lightsail、Oracle Cloud 等新购云主机？详见 [**云服务器与公网部署指南**](docs/CLOUD_DEPLOY.zh-CN.md) 及零接触模板 [deploy/cloud-init.yaml](deploy/cloud-init.yaml)。

### 方式 B：Home Assistant Add-on 加载项（内置 PG17 或连接外部库）
1. 点击顶部 **Add Repository** 徽章，或在 HA **设置 → 加载项 → 加载项商店 → 仓库** 中添加 `https://github.com/elvin-li/teslamate-rs`。
2. 安装 **TeslaMate-RS** 并选择数据库模式：
   - **`database_mode: embedded`**（默认）：容器内自带极省内存的 PostgreSQL 17（`shared_buffers=32MB`、`max_connections=20`、`jit=off`），数据存入 `/data/pgdata` 随 HA 快照备份。
   - **`database_mode: external`**：完全不启动内置数据库（**0 MB** 额外 DB 内存），直接连接 `core-postgres`、NAS 或现有 `PG 15–19`（填入原 `encryption_key`）。

详见 [teslamate-rs/DOCS.md](teslamate-rs/DOCS.md)。

### 方式 C：Docker Compose（多架构 `amd64` / `arm64` / `armv7`）
```bash
cp .env.example .env
# 编辑 ENCRYPTION_KEY、POSTGRES_PASSWORD / DATABASE_PASS 与 TZ（默认为 UTC，如改为 Asia/Shanghai）
docker compose up -d

# 如需同时拉起内置 Mosquitto MQTT 服务（需先在 .env 中设置 DISABLE_MQTT=false，默认仅绑定 127.0.0.1:1883）：
docker compose --profile mqtt up -d
```
- 默认 [docker-compose.yml](docker-compose.yml) 启动调优版 `postgres:17-alpine`（`mem_limit: 192m`）与 `ghcr.io/elvin-li/teslamate-rs:latest`（`mem_limit: 64m`、`read_only: true`，并自动挂载 `./backups`、`./import` 与 `./srtm` 高程缓存目录）。
- 可选云部署叠加模板（位于 `deploy/`）：[Caddy 自动 HTTPS](deploy/docker-compose.caddy.yml)（[`Caddyfile.example`](deploy/Caddyfile.example)）、[Cloudflare 固定隧道](deploy/docker-compose.cf-tunnel.yml)、[Cloudflare 临时打洞](deploy/docker-compose.quick-tunnel.yml) 与 [Watchtower 仅升级应用容器](deploy/docker-compose.watchtower.yml)（公网场景建议在 `.env` 中设 `HTTP_BIND_ADDR=127.0.0.1`；注：`cloudflare/cloudflared` 仅支持 `amd64`/`arm64`）。
- 连接宿主机/NAS 已有数据库请使用：
  ```bash
  docker compose --env-file .env -f deploy/docker-compose.external-db.yml up -d
  ```

### 方式 D：预编译单文件二进制（`Linux` / `macOS` / `Windows`）& 数据库初始化脚本
可从 [GitHub Releases](https://github.com/elvin-li/teslamate-rs/releases/latest) 一键下载并校验 SHA-256 安装包，支持 **Linux（`amd64` / `arm64` / `armv7`）** 与 **macOS（Apple Silicon `arm64` / Intel `amd64`）**（Windows `windows-amd64.exe` 可直接在 Release 页面下载）：
```bash
# Linux（含自动创建系统用户、环境模板与 systemd 托管）：
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install-binary.sh | sh -s -- --with-systemd

# macOS Apple Silicon（/opt/homebrew/bin）；Intel Mac 请改用 --bin-dir /usr/local/bin：
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install-binary.sh | sh -s -- --bin-dir /opt/homebrew/bin
```

| 分发渠道 / 平台 | 架构标识 | 包格式 | 说明 |
| --- | --- | --- | --- |
| **GHCR 容器镜像 (Packages)** | `linux/amd64`、`linux/arm64`、`linux/arm/v7` | 多架构 OCI 镜像 | 适用于 Linux、macOS（Docker Desktop / OrbStack）、Windows WSL2；`cloudflared` 叠加层需 `amd64`/`arm64`；HA 加载项支持 `amd64`/`aarch64` |
| **Linux 原生静态二进制** | `linux-amd64`、`linux-arm64`、`linux-armv7` | 免依赖单文件 + `.sha256` | 零动态库依赖（VPS、NAS、树莓派全系；`armv7` 自 `v0.8.1+` 起提供） |
| **macOS 原生二进制** | `darwin-arm64`、`darwin-amd64` | 单文件 + `.sha256` | 原生支持 Apple Silicon 与 Intel（`v0.8.1+`；若浏览器手动下载，需执行 `xattr -d com.apple.quarantine` 移除隔离标记） |
| **Windows 原生二进制** | `windows-amd64.exe` | 单文件 `.exe` + `.sha256` | 64 位 Windows（`v0.8.1+`；可配合本地 PostgreSQL 15–19 或 Docker 数据库运行） |

如需在 Linux / 树莓派 / Armbian / macOS 上快速初始化低内存 PostgreSQL：
```bash
chmod +x scripts/setup-postgres.sh
./scripts/setup-postgres.sh

# 树莓派 / Armbian 非交互式超低内存档：
./scripts/setup-postgres.sh --profile ultra-lean --non-interactive

# 已有 / 共享 PostgreSQL（如与 Immich / Nextcloud 同库，只建库授权、不修改全局参数）：
./scripts/setup-postgres.sh --skip-install --no-tune --non-interactive

# 首次启动完成迁移后（>= 109 条），按需一键收回 SUPERUSER 权限：
./scripts/setup-postgres.sh --revoke-superuser --user teslamate --db teslamate
```
配套配置与 SQL 模板见 [deploy/postgres-lowmem.conf](deploy/postgres-lowmem.conf)、[deploy/init-teslamate-db.sql](deploy/init-teslamate-db.sql) 与 [.env.example](.env.example)。

#### 独立部署 PostgreSQL 18 / 19（专库或与多应用合一共享）
Docker Compose 与 HA 加载项内置版默认选用 **`PostgreSQL 17`**，兼顾开箱即用稳定性与容器内 `pg_dump 17` 匹配。如果你采用 **独立/原生部署**（物理机、VPS、macOS 或 NAS），完全可以直接搭配最新的 **PostgreSQL 18 或 19**，获得零容器文件系统损耗、共享操作系统页缓存、可选 Unix Domain Socket 直连（`DATABASE_SOCKET_DIR`）、同版本 `pg_dump 19` 备份以及 PG 18/19 在异步 I/O、Vacuum 与存储压缩上的全部红利：

- **macOS（Homebrew）**：一条命令自动安装并初始化 PG 19（加 `--skip-install` 时也会优先自动识别本机已装的 PG `19 / 18 / 17`）：
  ```bash
  ./scripts/setup-postgres.sh --pg-version 19
  ```
- **Debian / Ubuntu（PGDG 官方源）**：先从 PostgreSQL 官方源（`apt.postgresql.org`）安装 `postgresql-19 postgresql-contrib-19`，再执行一键建库（若该 PG 19 实例同时给 **Immich、Nextcloud 等其他服务共用**，务必加上 `--no-tune` 避免覆盖全局连接数与内存设置）：
  ```bash
  ./scripts/setup-postgres.sh --skip-install --no-tune --non-interactive
  ```
- **Docker 连接宿主机外部 PG 19**：执行 `scripts/install.sh --external-db --db-host <宿主机地址>` 指向本地 PG 19 或外部 `postgres:19-alpine` 容器。

> **PG 18/19 注意事项**：① 切勿把 PG 19 直接挂载到旧版 PG 17 数据目录上，跨大版本升级请使用 `pg_dump` 导出恢复或 `pg_upgrade`。② Docker 版 `teslamate-rs` 内置的是 `pg_dump 17`，若连接外部 PG 18/19，请使用宿主机 `pg_dump 18/19` 备份，或改用原生二进制运行并通过 `PG_DUMP_BIN` 指定对应版本。

#### 配套辅助脚本一览

| 脚本 | 作用 |
| --- | --- |
| [`scripts/install.sh`](scripts/install.sh) | Docker & 云主机一键安装（`--dir`、`--install-docker`、`--domain`、`--email`、`--cf-token`、`--quick-tunnel`、`--with-watchtower`、`--upgrade`、`--external-db`、`--db-host`、`--with-mqtt`、`--with-auth`、`--auth-user`、`--auth-password`、`--no-auth`、`--no-start`、`--status`、`--logs`、`--uninstall`） |
| [`scripts/install-binary.sh`](scripts/install-binary.sh) | 一键下载 **Linux 与 macOS**（`amd64`/`arm64`/`armv7`）预编译二进制 + SHA-256 校验，可选自动配置 `systemd` 服务 |
| [`scripts/setup-postgres.sh`](scripts/setup-postgres.sh) | 安装 PostgreSQL 15–19 + `contrib`、低内存调优（共享实例可加 `--no-tune`）、建库生成 `.env` 及 `--revoke-superuser` |
| [`scripts/backup.sh`](scripts/backup.sh) | 通用数据库热备份脚本（`pg_dump` 导出 + `gzip -t` 校验 + `--keep` 保留份数轮替，兼容 Docker 与原生 PG） |
| [`scripts/doctor.sh`](scripts/doctor.sh) | 全程只读自检工具（检查 `.env`、`/health/ready`、`/api/bootstrap`、MQTT、PG 扩展与迁移数、`pg_dump` 版本及目录可写性） |
| [`scripts/audit-outbound.py`](scripts/audit-outbound.py) | CI 外联白名单审计脚本，扫描 `crates/` 与 `web/` 全部 URL 字面量并校验零内联 `<script>` |
| [`scripts/generate-sbom.py`](scripts/generate-sbom.py) | 基于 `Cargo.lock` 与 `web/package-lock.json` 生成 CycloneDX 1.5 JSON SBOM（纯标准库零依赖） |
| [`scripts/sync_upstream_check.sh`](scripts/sync_upstream_check.sh) | 对比上游 [teslamate-org/teslamate](https://github.com/teslamate-org/teslamate) 的迁移脚本、阈值与看板变更 |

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
| | `DATABASE_POOL_SIZE` | `6` | 最大连接数（Docker Compose / `.env.example` 覆盖为 `3`；空闲 60 秒后仍自动缩容至 `0`） |
| | `DATABASE_TIMEOUT` | `60000` | SQL 查询超时时间（毫秒） |
| | `DATABASE_SSL` | `false` | TLS 模式（`false`、`noverify`，或需配套 `DATABASE_SSL_CA_CERT_FILE` 的 `true`） |
| | `DATABASE_SSL_CA_CERT_FILE` | *未设置* | PostgreSQL 自定义 CA 证书路径（启用 `DATABASE_SSL=true` 时必填） |
| **加密与服务** | `ENCRYPTION_KEY` | *未设置* | `AES.GCM.V1` 令牌与云备份端到端加密密钥（迁移老库时须与原版一致） |
| | `PORT` | `4000` | HTTP / WebSocket 监听端口 |
| | `HTTP_BINDING_ADDRESS` | `0.0.0.0` | HTTP 服务监听地址 |
| | `HTTP_UNIX_SOCKET` | *未设置* | 可选本地反代 Unix Domain Socket 监听路径 |
| | `TRUST_PROXY_HEADERS` | `false` | 信任反代追加的 `X-Forwarded-*` / `X-Real-IP` 头（配置 `HTTP_UNIX_SOCKET` 时自动用于 CSRF 校验，Home Assistant 插件默认开启） |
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
  可以。`teslamate-rs` 直接运行官方 109 条 Ecto 迁移且不修改任何官方表结构（仅使用 14 张 `tm_*` 前缀辅助表：`public` 7 张 + `private` 7 张），停止后即可随时切回官方容器。
- **如何安全获取特斯拉 OAuth 登录令牌？**
  切勿向陌生网站提交特斯拉账号密码！建议在本地用开源工具 [Tesla Auth](https://github.com/adriankumpf/tesla_auth) 生成 Access / Refresh Token 后粘贴到 **设置 → 账号管理**。
- **同时支持国际版和中国区特斯拉账号吗？**
  支持。程序会根据令牌自动路由国际区与国区 Owner API / Streaming 地址，并支持多账号并行管理与故障转移。
- **地图显示需要申请第三方地图 Key 吗？**
  不需要。内置 Leaflet 1.9 地图默认使用免密钥 `WGS-84` OpenStreetMap 底图，在设置页也可一键切换高德纠偏（`GCJ-02`）坐标。
- **为什么行程海拔曲线空白或缺失？**
  系统同时解析 `Text` / `Binary` 实时流高程并回退读取本地 `.hgt`（`SRTM_CACHE_DIR=/srtm`）。Docker 用户请确认已挂载 `./srtm:/srtm`（新版 Compose 与 `install.sh` 已默认开启）。
- **为什么页面显示黄色「MQTT 未连接」状态？**
  如果暂不使用 MQTT / Home Assistant 推送，只需在 `.env` 添加 `DISABLE_MQTT=true` 并重启容器即可（通过 `install.sh` 安装时如未加 `--with-mqtt` 已默认禁用）。
- **能与 Immich 等服务共用 PostgreSQL 15–19 并收回 `SUPERUSER` 吗？**
  可以。共享实例初始化请加 `--no-tune`，首次启动完成 109 条迁移后执行 `./scripts/setup-postgres.sh --revoke-superuser`。注意：Docker 容器内置 `pg_dump` 17，连接外部 PG 18/19 备份时请在宿主机执行 `pg_dump` 或配置原生 `PG_DUMP_BIN`。

> 查看完整手册：[**FAQ、Nginx/Caddy/Traefik 反向代理、备份恢复与故障排查指南**](docs/FAQ.zh-CN.md)（[English FAQ](docs/FAQ.md)）。

---

## 安全自证与零信任核验

**不要相信作者口头承诺，直接自己验证。** TeslaMate-RS 零遥测、零统计、零作者自建服务器、零外部 CDN 脚本。后端默认下发严格 `script-src 'self'` / `connect-src 'self'` CSP（无内联脚本、无 `eval`），CI 自动执行外联域名白名单审计与 `cargo audit`，官方镜像与后续版本二进制均附带 GitHub **SLSA Build Provenance** 来源证明。

```bash
# 1. 密码学核验 GHCR 镜像确实由本公开仓库在 GitHub Runner 上构建
gh attestation verify oci://ghcr.io/elvin-li/teslamate-rs:latest --owner elvin-li

# 2. 本地一键审计全库外链白名单与零内联脚本
python3 scripts/audit-outbound.py

# 3. 零 Token 只读试用（无需填入任何 Tesla OAuth Token 即可先体验全部看板）
DISABLE_TESLA_API=true
```

完整外联白名单、CycloneDX 1.5 SBOM 生成、安全架构（`AES.GCM.V1`、`SHA-256` 分权令牌、默认关闭 MCP/Web Push、`read_only: true` + `cap_drop: ALL`）与漏洞私密披露流程详见 [**SECURITY.md**](SECURITY.md)。

---

## 架构原理与 Workspace 模块

### 1. 运行时架构与高速读写链路

<img src="docs/architecture.zh-CN.svg" alt="TeslaMate-RS 架构总览" width="100%" />

### 2. 数据库部署拓扑（内置 PG 17 vs. 独立/多应用共享 PG 19）

```mermaid
flowchart TB
  subgraph M1["模式一：全栈一体（Docker / HA 加载项）"]
    A1["teslamate-rs 容器<br/>mem_limit: 64m · 只读根文件系统"] -->|"Docker 内网桥接"| D1["内置 PostgreSQL 17-alpine<br/>32 MB buffers · jit=off · 自带 pg_dump 17"]
  end

  subgraph M2["模式二：独立专享 PG 18 / 19（极致性能）"]
    A2["teslamate-rs 原生单文件<br/>systemd / launchd (约 4.1-11 MB 内存)"] -->|"本机 TCP 或 Unix Domain Socket<br/>零容器虚拟层损耗"| D2["宿主机原生 PostgreSQL 18 / 19<br/>充分释放 PG 19 I/O 与存储优化 · 匹配 pg_dump 19"]
  end

  subgraph M3["模式三：单库多应用合一 PG 19（共享最省内存）"]
    A3["teslamate-rs<br/>(--no-tune + --revoke-superuser)"] --> D3["单一共享 PostgreSQL 19 实例<br/>库1: teslamate · 库2: immich · 库3: 其他应用"]
    B3["Immich / VectorChord"] --> D3
    C3["Nextcloud / 其他业务"] --> D3
  end
```

| 部署拓扑模式 | PostgreSQL 版本 | 适用场景 | 核心收益 | 部署与备份命令 |
| --- | --- | --- | --- | --- |
| **全栈一体（Docker / HA 加载项）** | 内置 PG 17 | 树莓派、Home Assistant、快速 VPS 部署 | 零手工建库，数据卷或 `/data/pgdata` 开箱随快照备份 | `install.sh` 或 HA 加载项 `embedded` |
| **独立专享宿主 PG 18 / 19** | 宿主 PG 18 或 19 | 追求极致 I/O 吞吐与最低延迟的进阶玩家 | 无容器层开销、支持 Unix Socket、原生同版本 `pg_dump 19` | `setup-postgres.sh --pg-version 19` + `install-binary.sh` |
| **多应用共享同一 PG 19** | 共享宿主 PG 19 | 同机运行 Immich、Nextcloud 等多服务的家用服务器 | 只需一套 PG 共享 OS 页缓存，大幅省去多套数据库常驻内存 | `setup-postgres.sh --skip-install --no-tune` + `--revoke-superuser` |

### 3. Rust Workspace 核心模块一览

| Crate | 核心职责 | 主要源码模块 |
| --- | --- | --- |
| [`crates/tm-db`](crates/tm-db) | 官方 Ecto 迁移执行器（`migrations_ecto/` 共 `109` 条 SQL）、`min_connections=0` 连接池、`UNNEST` 微批写入、`close_drive`、分时电价、功能开关/旅程/天气/令牌持久化、Grafana SQL 引擎与查询重写及列式分析查询 | `migrate.rs`、`pool.rs`、`batcher.rs`、`grafana_engine.rs`、`grafana_rewrites.rs`、`grafana_security.rs`、`tariffs.rs`、`extensions.rs`、`analytics.rs`、`maintenance.rs` |
| [`crates/tm-crypto-api`](crates/tm-crypto-api) | `Cloak.Ciphers.AES.GCM`（`AES.GCM.V1`）加解密、多账号 OAuth Token 自动刷新、Owner API 与 Streaming WS（Text + Binary JSON 帧解码） | `vault.rs`、`oauth.rs`、`owner_api.rs`、`streaming.rs` |
| [`crates/tm-core`](crates/tm-core) | 零 I/O 纯函数防唤醒车辆状态机、单位换算与实时遥测摘要 | `machine.rs`、`summary.rs`、`units.rs`、`types.rs` |
| [`crates/tm-io`](crates/tm-io) | `rumqttc` 脏检查 MQTT 发布器 + 实时连接状态监控、HA 自动发现、零堆内存 8 字节 SRTM 高程直读、OSM 逆地理缓存与地理围栏 | `mqtt.rs`、`home_assistant.rs`、`srtm.rs`、`geocoder.rs`、`geofence.rs`、`importer.rs` |
| [`crates/tm-bin`](crates/tm-bin) | 受限 2-Worker Tokio 入口、车辆监督 Actor、Axum REST/WS/GPX/CSV 服务、Basic Auth 与设备分权令牌、只读 MCP、纯 Rust Web Push（`ring 0.17`）、天气缓存、Brotli-11 静态资源路由、本地 `pg_dump` 与 FastCDC 增量云备份 | `main.rs`、`actor.rs`、`web.rs`、`web_middleware.rs`、`web_storage.rs`、`mcp.rs`、`web_push.rs`、`device_auth.rs`、`weather.rs`、`assets.rs`、`grafana_store.rs`、`backup.rs`、`cloud_backup.rs`、`config.rs` |

### 跟进上游官方演进
根目录 [UPSTREAM_COMMIT](UPSTREAM_COMMIT) 记录了当前对齐的官方基准版本（`v4.6.0`，完整涵盖上游 `#6126`、`#6106`、`#6100`、`#5928`、`#5742` 等修复与看板对齐）。可通过 `./scripts/sync_upstream_check.sh` 配合 [UPSTREAM_UPGRADE_GUIDE.md](UPSTREAM_UPGRADE_GUIDE.md) 比对上游迁移、阈值、MQTT 主题与仪表盘 SQL 变更。

---

## 故障排查与反馈

- 遇到启动、数据库或连车异常时，优先运行只读诊断脚本（绝不会打印密钥）：
  ```bash
  ./scripts/doctor.sh --dir ./teslamate-rs
  ```
- 完整配置模板与恢复命令详见 [常见问题与故障排查指南](docs/FAQ.zh-CN.md)。
- 提交 [GitHub Issue](https://github.com/elvin-li/teslamate-rs/issues) 反馈问题时，可附上 `doctor.sh` 与容器日志，但请**务必屏蔽 `.env`、`ENCRYPTION_KEY` 与个人 OAuth Token**。

---

## 开源协议

遵循 **AGPL-3.0-or-later**（[LICENSE](LICENSE)），与上游 [teslamate-org/teslamate](https://github.com/teslamate-org/teslamate) 保持一致。
