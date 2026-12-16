# TeslaMate-RS 上游同步升级指南 (Upstream Upgrade Guide)

`teslamate-rs` 与官方原生 PostgreSQL 数据库 **100% 双向兼容**：
- 直接共享官方 `public.schema_migrations (version BIGINT PRIMARY KEY, inserted_at TIMESTAMP(0))`，**绝不创建 `_sqlx_migrations`**。
- 随时可停止 `teslamate-rs` 并直接启动官方 TeslaMate Docker/Elixir 版本，零数据损失、零表结构冲突。

---

## 1. 日常检查上游更新

```bash
./scripts/sync_upstream_check.sh
```

该脚本会自动同步 `.upstream_ref/` 的最新 `origin/main` 与 Release Tag，并高亮列出以下 5 个关键维度的差异：
1. `elixir/priv/repo/migrations/*.exs`：新增数据库迁移版本号与结构变更
2. `elixir/lib/teslamate/vehicles/` 与 `elixir/lib/tesla_api/`：状态机阈值/豁免条件/Tesla API 字段变化
3. `elixir/lib/teslamate/mqtt/`：Home Assistant MQTT Topic / Payload / Retain 契约变更
4. `grafana/dashboards/`：电池衰减、效率、行程与吸血掉电等分析 SQL 变动
5. `rust/`：官方仓库自身 Rust 模块（如 `pr-5881`、`pr-5955`、Issue #5921 Detection Core）的最新演进

---

## 2. 增量同步原则（铁律）

1. **Migrations 严格按官方 14 位时间戳版本号编号**：
   - 将新增的 `.upstream_ref/elixir/priv/repo/migrations/{14位版本号}_{name}.exs` 翻译为 `migrations_ecto/{14位版本号}_{name}.sql`。
   - **禁止合并或重编号版本号**，确保 `public.schema_migrations` 的每一行 `version` 与官方完全一致。
2. **只吸收核心逻辑，不引入冗余依赖**：
   - 保持 `tokio` 双 Worker、`PgPool` Scale-to-Zero（`min_connections = 0`）、`PositionBatcher` `UNNEST` 微批、Brotli 编译期预压缩前端与无 OTel/Nix 原则。

---

## 3. 未来一键喂给 AI Agent 的标准升级指令模板

当 `./scripts/sync_upstream_check.sh` 发现上游新版本或新迁移时，直接复制以下 Prompt 给 AI Agent：

```text
请对 teslamate-rs 执行上游增量同步：
1. 先运行 `./scripts/sync_upstream_check.sh` 查看 `UPSTREAM_COMMIT` 到最新上游 Tag/main 的全部差异。
2. 将新增的 `elixir/priv/repo/migrations/*.exs` 严格按原 14 位版本号转换为 `migrations_ecto/{version}_{name}.sql`，并在临时测试库执行验证幂等性与字段类型完全一致。
3. 同步 `elixir/lib/teslamate/vehicles/`、`elixir/lib/teslamate/mqtt/`、`grafana/dashboards/` 以及 `rust/` 目录中的有效改动到 `tm-core`、`tm-db`、`tm-io`、`tm-crypto-api`，保持以下硬指标与架构约束不变：
   - 严禁创建 `_sqlx_migrations`，只读写 `public.schema_migrations`
   - 严禁引入 OpenTelemetry / Nix Flake / OpenSSL 依赖
   - 保持空载 RSS <= 12 MB、前端 Brotli <= 180 KB、休眠期 PG 连接归 0
4. 更新 `UPSTREAM_COMMIT` 并运行 `cargo test --workspace` 与 `cd web && npm run build` 确认全绿。
```
