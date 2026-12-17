# Cloud & VPS Deployment Guide (Auto-HTTPS, Cloudflare Tunnel & Zero-Touch Bootstrapping)

**English** | [简体中文](CLOUD_DEPLOY.zh-CN.md) · [Back to README](../README.md) · [FAQ](FAQ.md)

Because TeslaMate-RS uses **`4.1 MB` idle RAM** (about `11 MB` under heavy 1-year analytics) and deploys with an ultra-lean `PostgreSQL 17-alpine` container (`32 MB` `shared_buffers`), it runs smoothly on the smallest `$0–$5/mo` cloud VMs, headless mini-PCs, or home servers.

---

## 1. Suitable Cloud Hosts & Hardware

| Host / Tier | Specs | Notes |
| --- | --- | --- |
| **Oracle Cloud Always Free** | Ampere ARM (`aarch64`) or AMD | `$0/mo` — remember to open TCP `80` / `443` in **both** the OCI VCN Security List and host firewall |
| **Hetzner Cloud** (`CAX11` / `CX22`) | 2–4 vCPU · 4 GB RAM | Strong EU/US value; great for Ubuntu/Debian + Docker |
| **DigitalOcean / Vultr / Linode / AWS Lightsail** | 1 vCPU · 512 MB–1 GB RAM | Works smoothly out of the box (on `512 MB` nodes, add a `1 GB` swap file for peace of mind) |
| **Home Mac mini / Mini-PC / NAS / Raspberry Pi** | Always-on behind home NAT | No public IP needed when using **Cloudflare Zero Trust Tunnel** or **Tailscale** |

<details>
<summary><strong>Optional: add a 1 GB swap file on a 512 MB VPS (Ubuntu / Debian)</strong></summary>

```bash
sudo fallocate -l 1G /swapfile && sudo chmod 600 /swapfile && sudo mkswap /swapfile && sudo swapon /swapfile
echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab
```

</details>

---

## 2. Choose Your Public / Private Access Mode

Pick **one** ingress mode below — every public mode automatically sets `HTTP_BIND_ADDR=127.0.0.1` (so raw port `4000` stays closed to the internet) and enables HTTP Basic Auth automatically unless `--no-auth` is passed:

| Mode | Domain Needed? | Inbound Ports Needed | Best For |
| --- | --- | --- | --- |
| **Caddy Auto-HTTPS** (`--domain`) | Yes | `80/tcp`, `443/tcp`, `443/udp` | Cloud VPS with public IP + automatic Let's Encrypt TLS & `/ws/live` WebSockets |
| **Cloudflare Zero Trust** (`--cf-token`) | Yes (on Cloudflare) | **None** | Home servers, NAS, Mac mini behind NAT, or locked-down VPSs |
| **Tailscale VPN** | No | **None** (private mesh) | Maximum privacy — access only from your own phones & laptops |
| **Cloudflare Quick Tunnel** (`--quick-tunnel`) | No | **None** | Instant temporary `https://*.trycloudflare.com` preview (URL resets on restart) |

### Option 1: Blank Linux VPS + Own Domain + Automatic HTTPS (Recommended)

1. Create an **A** (and optional **AAAA**) DNS record pointing `teslamate.example.com` to your VPS IP.
2. Open SSH (`22/tcp`) and web (`80/tcp`, `443/tcp`, `443/udp`) in your cloud security group and host firewall:
   ```bash
   sudo ufw allow 22/tcp && sudo ufw allow 80/tcp && sudo ufw allow 443/tcp && sudo ufw allow 443/udp && sudo ufw --force enable
   ```
3. Run one command on a fresh Ubuntu / Debian / Rocky / Fedora VM (`--install-docker` installs Docker Engine + Compose automatically if missing; on Alpine Linux install Docker first via `apk add docker docker-cli-compose`):
   ```bash
   curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- \
     --install-docker \
     --dir /opt/teslamate-rs \
     --domain teslamate.example.com \
     --email you@example.com \
     --with-watchtower
   ```
4. Save the printed **Basic Auth password** and `/opt/teslamate-rs/.env` (`ENCRYPTION_KEY`) in your password manager, then open `https://teslamate.example.com/`.

*(Already installed locally earlier and want to bind a domain later? Re-run with `--dir /opt/teslamate-rs --domain teslamate.example.com --upgrade` — your `.env` credentials and database volume stay intact. Note: Cloudflare Tunnel options require an `amd64` or `arm64` host for `cloudflare/cloudflared`.)*

### Option 2: Cloudflare Zero Trust Named Tunnel (Zero Open Ports / Home Server / NAT)

1. In [Cloudflare Zero Trust](https://one.dash.cloudflare.com/) → **Networks → Tunnels**, create a tunnel and copy the **Tunnel Token**.
2. Add **one** Public Hostname route pointing `teslamate.example.com` → Service `http://teslamate-rs:4000` (TeslaMate-RS serves both REST APIs, dashboards, and `/ws/live` WebSockets on that single origin).
3. Deploy on your VPS, Mac mini, Linux box, or NAS:
   ```bash
   curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- \
     --install-docker \
     --dir /opt/teslamate-rs \
     --cf-token "YOUR_CLOUDFLARE_TUNNEL_TOKEN"
   ```

### Option 3: Tailscale Private Access (Zero Public Exposure)

Run TeslaMate-RS bound strictly to localhost (`--bind 127.0.0.1`), then expose HTTPS inside your tailnet:
```bash
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- --bind 127.0.0.1
sudo tailscale serve --bg 4000
```

### Option 4: Instant Zero-Domain Preview (`--quick-tunnel`)

```bash
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- --quick-tunnel
```
`install.sh` waits briefly and prints the temporary `https://<random>.trycloudflare.com` link together with a generated Basic Auth password.

---

## 3. Zero-Touch Cloud-Init Bootstrapping (Hetzner / DigitalOcean / Vultr / OCI)

Most cloud consoles accept a User Data / `cloud-init` snippet when creating a VM. Copy [`deploy/cloud-init.yaml`](../deploy/cloud-init.yaml), replace `teslamate.example.com`, `you@example.com`, `replace_with_strong_password`, and `UTC`, and paste it during VM creation — your VPS boots with UFW, Docker, Caddy auto-HTTPS, and TeslaMate-RS ready automatically.

---

## 4. Deploy Using an AI Coding Agent

Prefer letting an AI coding agent (Claude Code, Cursor, Codex, Antigravity) handle SSH setup, DNS/firewall checks, and migration? Paste this prompt:

```text
Inspect https://github.com/elvin-li/teslamate-rs and deploy TeslaMate-RS on this Linux server using Docker Compose (`scripts/install.sh --install-docker`) with Caddy automatic HTTPS for my domain <teslamate.example.com> (or `--cf-token` if using Cloudflare Tunnel), enable Basic Auth, open only ports 22/80/443 in ufw, verify health with `scripts/doctor.sh`, and print the final URL without leaking secrets.
```

---

## 5. Scheduled Hot Backups, Auto-Updates & Home Hosts

- **Scheduled hot backups (`scripts/backup.sh`)**: `install.sh` automatically places `backup.sh` in `<dir>/scripts/backup.sh`. Never point Dropbox / iCloud / Google Drive directly at a running PostgreSQL data directory (`pgdata`). Instead, use [`scripts/backup.sh`](../scripts/backup.sh) via `cron` or `systemd` (exports a verified `gzip -t` `pg_dump` snapshot and prunes older snapshots automatically; omits `.env` by default so plaintext secrets aren't synced to third-party drives):
  ```cron
  15 3 * * * /opt/teslamate-rs/scripts/backup.sh --dir /opt/teslamate-rs --out /var/backups/teslamate --keep 14 >/var/log/teslamate-backup.log 2>&1
  ```
- **Optional automatic app updates (`--with-watchtower`)**: [`deploy/docker-compose.watchtower.yml`](../deploy/docker-compose.watchtower.yml) runs `nickfedor/watchtower:latest` daily at `04:30` with `--label-enable`. Only `teslamate-rs` carries `com.centurylinklabs.watchtower.enable=true` — **PostgreSQL (`database`) is never auto-upgraded**.
- **24/7 Mac mini host tip**: In **System Settings → Energy**, disable automatic sleep and enable **Start up automatically after a power failure**.
- **Cloud firewall & off-site `.env` safety**: Use SSH key authentication (`PasswordAuthentication no`), keep `AUTH_PASSWORD` enabled (or Cloudflare Access / Tailscale), and back up `ENCRYPTION_KEY` in a password manager off-server.
