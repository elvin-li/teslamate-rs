# Security & Zero-Trust Verification

**English** | [简体中文](#安全自证与漏洞披露指南)

TeslaMate-RS is designed on a **"Don't trust, verify"** principle. Every user can independently verify the source code, dependency graph, build provenance, and runtime network behavior without trusting the maintainer.

- **Zero telemetry, zero analytics, zero author-operated servers.**
- **Zero external CDN scripts or fonts.** All frontend assets are compiled into the binary and served under a strict `script-src 'self'` Content-Security-Policy (no inline scripts, no `eval`).
- **Every release artifact** built by GitHub Actions carries cryptographic **SLSA Build Provenance** attestations and (from the next tagged release onward) a **CycloneDX 1.5 SBOM**.

---

## Supported Versions

| Version | Security Fixes |
| --- | --- |
| `0.9.x` | Supported |
| `< 0.9.0` | Upgrade to latest release |

---

## 10-Second Self-Verification Checklist

### 1. Verify Official Build Provenance (SLSA / GitHub OIDC)
Prove that the container image or binary you downloaded was built directly from this public repository on GitHub-hosted runners and was never tampered with:

```bash
# Verify multi-arch GHCR container image
gh attestation verify oci://ghcr.io/elvin-li/teslamate-rs:latest --owner elvin-li

# Verify Home Assistant Add-on image (amd64 / aarch64)
gh attestation verify oci://ghcr.io/elvin-li/teslamate-rs-amd64:latest --owner elvin-li

# Verify downloaded native binary (for releases containing SLSA attestations)
gh attestation verify teslamate-rs-<TAG>-linux-amd64 --repo elvin-li/teslamate-rs
```

### 2. Audit Every Outbound URL & Inline Script Rule
Run the exact CI gate locally (pure Python 3 stdlib, zero installs):

```bash
python3 scripts/audit-outbound.py
```

Or inspect raw URL literals yourself without trusting any helper script:

```bash
grep -rnE "https?://|wss?://" crates/ web/src/ web/public/ web/index.html
```

### 3. Generate & Inspect the SBOM (CycloneDX 1.5)
```bash
python3 scripts/generate-sbom.py --version 0.9.6 --output sbom.cdx.json
```

### 4. Try Read-Only Mode First (Zero Tesla Token Required)
Existing TeslaMate users can benchmark and inspect the entire UI against their database **without providing any Tesla OAuth token**:

```env
DISABLE_TESLA_API=true
```

### 5. Build Locally from Locked Dependencies & Inspect Runtime Sockets
```bash
cd web && npm ci && npm run build && cd ..
cargo build --release --locked --bin teslamate-rs
```

At runtime, inspect active outbound connections on Linux/macOS:

```bash
lsof -i -P -n -p $(pgrep teslamate-rs)
```

---

## Complete Outbound Network Inventory

The CI workflow `.github/workflows/ci.yml` (`security-audit` job) fails automatically if any URL outside this allowlist enters `crates/`, `web/src/`, `web/public/`, or `web/index.html`:

| Category | Host(s) | Purpose | Opt-Out / Control |
| --- | --- | --- | --- |
| **Tesla Official** | `auth.tesla.com`, `auth.tesla.cn`, `owner-api.teslamotors.com`, `owner-api.vn.cloud.tesla.cn`, `streaming.vn.teslamotors.com`, `streaming.vn.cloud.tesla.cn` | OAuth refresh, non-waking Owner API & Streaming WS (auto-routed by JWT) | `DISABLE_TESLA_API=true` |
| **Reverse Geocoding** | `nominatim.openstreetmap.org` | Address lookup for parked/drive endpoints | Optional; cached in PostgreSQL `addresses` |
| **SRTM Terrain** | `s3.amazonaws.com/elevation-tiles-prod/skadi` | Download `.hgt.gz` elevation tiles into local `SRTM_CACHE_DIR` | `DISABLE_TERRAIN=true` |
| **Weather Cache** | `api.open-meteo.com`, `archive-api.open-meteo.com` | Hourly weather rounded to `0.1°` grid (never sends exact GPS) | Feature toggle `weather_enabled` |
| **Upstream Dashboard Sync** | `api.github.com/repos/teslamate-org/teslamate/contents/grafana/dashboards` | Manual sync of official Grafana JSON definitions | Only when user clicks Sync |
| **Cloud Backup (User-Configured)** | `oauth2.googleapis.com`, `www.googleapis.com`, `storage.googleapis.com`, `s3.<region>.amazonaws.com`, custom S3/WebDAV URL | Encrypted FastCDC incremental backup (`AES-256-GCM`) | Never contacted unless configured |
| **Web Push (User-Configured)** | Browser-supplied HTTPS push endpoint (SSRF-blocked for loopback/RFC1918/link-local) | Pure-Rust `ring 0.17` VAPID ES256 + `aes128gcm` push | Default **OFF** (`web_push_enabled=false`) |
| **Browser Map Tiles** | `tile.openstreetmap.org`, `*.tile.openstreetmap.org`, `webrd01–04.is.autonavi.com` | Client-side Leaflet map tiles (direct from browser, never proxied by backend) | Controlled by browser CSP `img-src` |
| **Static Docs / XML Namespaces** | `docs.teslamate.org`, `www.notateslaapp.com`, `www.openstreetmap.org`, `www.w3.org`, `www.topografix.com`, `github.com/elvin-li/teslamate-rs/gpx/1` | Hyperlinks & SVG/GPX XML namespace identifiers | Never fetched automatically |

---

## Credential & Runtime Hardening

- **No Tesla Passwords Ever**: Users generate OAuth tokens locally using offline open-source tools (e.g., [Tesla Auth](https://github.com/adriankumpf/tesla_auth)). Tokens are encrypted at rest with official `Cloak.Ciphers.AES.GCM` (`AES.GCM.V1`) inside `private.tokens`.
- **Safe-by-Default Extensions**: Both **Read-Only MCP (`POST /mcp`)** and **Web Push** default to **OFF** (`false`). When enabled, MCP is strictly read-only, enforces authentication, caps lists at 50 items, and strips VIN and exact GPS coordinates.
- **Scoped Device Tokens**: Stored strictly as `SHA-256` hashes with per-device revocation and expiring single-use pairing codes.
- **Strict HTTP Security Headers**: Served on every non-WebSocket response:
  - `Content-Security-Policy`: `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: <map tiles>; font-src 'self' data:; connect-src 'self'; worker-src 'self'; manifest-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'`
  - `X-Content-Type-Options: nosniff`
  - `Referrer-Policy: strict-origin-when-cross-origin`
  - `Permissions-Policy: camera=(), microphone=(), geolocation=(), payment=()`
  - Intentionally omits `frame-ancestors 'none'` / `X-Frame-Options: DENY` so Home Assistant Ingress and Lovelace iframe panels keep working.
- **Least-Privilege Container & Host Setup**: Default Docker Compose runs with `read_only: true`, `cap_drop: ALL`, `mem_limit: 64m`, and supports `--http-unix-socket` / `HTTP_UNIX_SOCKET` to avoid opening any local TCP port.
- **Dependency Hygiene (`rumqttc 0.25` / `rustls 0.23` & `cargo audit`)**: MQTT TLS uses `rumqttc 0.25` (`use-rustls-no-provider`, pure `ring`, zero `aws-lc-rs`) so all TLS traffic runs exclusively on patched `rustls 0.23.49` + `rustls-webpki 0.103.17`. CI enforces `cargo tree` invariants proving `rsa` (`RUSTSEC-2023-0071`, unused optional `sqlx-mysql`), `libsqlite3-sys` (`RUSTSEC-2026-0459`, unused optional `sqlx-sqlite`), `rustls 0.22`, and `aws-lc-rs` are absent from the compiled graph, and that `rustls` never links `rustls-webpki 0.102` (which only remains in `rumqttc`'s unused `Error::WebPki` enum variant, `RUSTSEC-2026-0049/0098/0099/0104/0382`).

---

## Reporting a Vulnerability

Please report suspected vulnerabilities privately via **GitHub Security Advisories** (`Security → Advisories → Report a vulnerability` on this repository).

- **Never** post `.env` files, `ENCRYPTION_KEY`, Tesla OAuth tokens, or private GPS/VIN data in public issues or discussions.
- We aim to acknowledge reports within 72 hours and publish fixes with clear regression tests and upgraded release artifacts.

---

## 安全自证与漏洞披露指南

TeslaMate-RS 遵循 **“零信任，可验证（Don't trust, verify）”** 原则。无需信任作者口头承诺，任何用户都可以自行核验源码、依赖、构建出处和运行期网络行为：

- **零遥测、零统计、零作者自建服务器**：不收集任何使用数据。
- **零外部 CDN 脚本或字体**：前端资源全量编译内嵌，并通过严格 CSP（`script-src 'self'`、`connect-src 'self'`、`object-src 'none'`，无内联脚本、无 `eval`）在浏览器端物理锁死外联。
- **构建出处密码学证明（SLSA Build Provenance）**：GitHub Actions 构建的多架构容器镜像与后续正式版二进制均附带 OIDC 签名的来源证明与 **CycloneDX 1.5 SBOM**。

### 5 步快速自检
1. **核验镜像 / 二进制构建出处**：
   ```bash
   gh attestation verify oci://ghcr.io/elvin-li/teslamate-rs:latest --owner elvin-li
   gh attestation verify teslamate-rs-<TAG>-linux-amd64 --repo elvin-li/teslamate-rs
   ```
2. **本地一键审计全库外链白名单与零内联脚本**（与 CI 完全一致）：
   ```bash
   python3 scripts/audit-outbound.py
   ```
3. **手动全文检索所有 URL 字面量**：
   ```bash
   grep -rnE "https?://|wss?://" crates/ web/src/ web/public/ web/index.html
   ```
4. **先用零 Token 只读模式试用**：配置 `DISABLE_TESLA_API=true`，连 Tesla Token 都无需填入即可完整体验所有看板与性能。
5. **查看运行期真实网络连接**：`lsof -i -P -n -p $(pgrep teslamate-rs)`，或通过 Docker 网络规则仅放行 Tesla 官方域名。

### 关键安全设计
- 永不触碰特斯拉密码，沿用官方 `Cloak AES.GCM.V1` 加密存储 `private.tokens`。
- `MCP`（默认关闭、强制只读、自动剥离 VIN 与精确 GPS）与 `Web Push`（默认关闭、防内网 SSRF）均为独立可选开关。
- 多设备令牌仅存 `SHA-256` 哈希，支持按设备吊销与一次性限时配对码。
- 默认容器启用 `read_only: true` 与 `cap_drop: ALL`，并支持 `HTTP_UNIX_SOCKET` 无本地 TCP 端口部署。
- **依赖卫生与 `cargo audit`**：MQTT TLS 已升级至 `rumqttc 0.25`（`use-rustls-no-provider`，纯 `ring` 零 `aws-lc-rs`），所有 TLS 流量统一走已修复的 `rustls 0.23.49` + `rustls-webpki 0.103.17`；CI 强制校验活跃依赖树不包含 `rsa`（`RUSTSEC-2023-0071` 仅在未启用的可选 `sqlx-mysql` 中）、`libsqlite3-sys`（`RUSTSEC-2026-0459` 仅在未启用的可选 `sqlx-sqlite` 中）、`rustls 0.22` 或 `aws-lc-rs`，且 `rustls` 绝不依赖 `rustls-webpki 0.102`（仅作为 `rumqttc` 未使用的 `Error::WebPki` 枚举变体存在）。

如发现潜在安全漏洞，请通过仓库 **GitHub Security Advisories** 私密提交，切勿在公开 Issue 中附带 `.env`、`ENCRYPTION_KEY`、OAuth Token 或个人行程坐标。
