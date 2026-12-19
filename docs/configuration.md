<p align="center"><img src="assets/icons/key.svg" width="56" alt=""></p>

<h1 align="center">Configuration</h1>

<p align="center">Every option, file, port and environment variable ProxHaven uses.</p>

---

## `config.toml`

`proxhaven-web` reads `/etc/proxhaven/config.toml` at start. Every option has a default, so the file can hold just the `listen` line that `proxhaven-setup` writes. **Unknown keys are an error**: a misspelled option stops the service instead of being ignored.

After editing, restart the web service:

```bash
systemctl restart proxhaven-web
```

### Reference

| Option | Type | Default | Description |
|---|---|---|---|
| `listen` | `"ADDRESS:PORT"` | `"127.0.0.1:8787"` | Address and port of the HTTPS server. Written by `proxhaven-setup`. |
| `origin` | URL | none | Public address of the panel when a reverse proxy serves it under another name. Console WebSockets accept this origin in addition to `https://<Host>`. |
| `tls_cert` | path | none | PEM certificate chain. Must be set together with `tls_key`. |
| `tls_key` | path | none | PEM private key. Without both, a self-signed certificate is generated in `data_dir` and reused. |
| `pve_url` | URL | `"https://127.0.0.1:8006"` | Proxmox VE API. Its certificate must match the one Proxmox uses on this host exactly; see [Security model](security-model.md#proxmox-certificate). |
| `helper_socket` | path | `"/run/proxhaven/helper.sock"` | Unix socket of `proxhaven-helper`. |
| `tools_socket` | path | `"/run/proxhaven-tools/tools.sock"` | Unix socket of `proxhaven-tools`. |
| `trusted_proxies` | list of IP addresses | `[]` | Addresses your reverse proxy or tunnel connects from. Must be set together with `client_ip_header`. |
| `client_ip_header` | header name | none | Header in which the proxy sends the visitor's address. It is read only on connections from `trusted_proxies`. |
| `check_updates` | boolean | `true` | Look for new ProxHaven versions on GitHub when an administrator opens the dashboard. `false` also turns off installing them from the panel. |
| `data_dir` | path | `"/var/lib/proxhaven"` | Panel database (language preferences and the audit log, no secrets) and the generated certificate. |

### Examples

<details open>
<summary><b>Tailscale only (recommended)</b></summary>

```toml
listen = "100.101.102.103:8787"
```
</details>

<details>
<summary><b>Own certificate</b></summary>

```toml
listen   = "192.168.1.10:8787"
tls_cert = "/etc/proxhaven/tls/fullchain.pem"
tls_key  = "/etc/proxhaven/tls/privkey.pem"
```

The web service has no capabilities, so it cannot bind ports below 1024. To serve on 443, put a reverse proxy in front.
</details>

<details>
<summary><b>Behind a reverse proxy</b></summary>

```toml
listen = "127.0.0.1:8787"
origin = "https://panel.example.com"
trusted_proxies  = ["127.0.0.1"]
client_ip_header = "x-real-ip"        # "cf-connecting-ip" for a Cloudflare tunnel
```

Without the last two options every visitor seems to come from the proxy, so a stranger who fails to sign in can lock you out.

See [Installation → Behind a reverse proxy](installation.md#behind-a-reverse-proxy) for what the proxy must forward.
</details>

The path of the file itself can be changed with the `PROXHAVEN_CONFIG` environment variable, which is useful for development.

## Helper environment

`proxhaven-helper` takes no configuration file. Its systemd unit sets environment variables; the defaults below are right for a standard Proxmox VE install, and the variables exist mainly so tests can point the helper at a sandbox.

| Variable | Default | Purpose |
|---|---|---|
| `PROXHAVEN_USER` | `proxhaven` | Only this user may connect to the socket. |
| `PROXHAVEN_SOCKET` | `/run/proxhaven/helper.sock` | Socket the web service connects to. |
| `PROXHAVEN_PVE_URL` | `https://127.0.0.1:8006` | Proxmox API, used to check each user's permission. |
| `PROXHAVEN_PVE_CERT` | `/etc/pve/local/pveproxy-ssl.pem:/etc/pve/local/pve-ssl.pem` | Certificates Proxmox may serve, the custom one first. |
| `PROXHAVEN_STATE_DIR` | `/var/lib/proxhaven-helper` | Network database, master key and switch backups. |
| `PROXHAVEN_RUN_DIR` | `/run/proxhaven-helper` | Container task results, the armed rollback and SSH keys in use. |
| `PROXHAVEN_PVE_DIR` | `/etc/pve` | Read-only view of the cluster file system. |
| `PROXHAVEN_SSH` | `/usr/bin/ssh` | SSH client used to reach each VPS. |
| `PROXHAVEN_LEGACY_DB` | `/opt/wg-proxy-manager/data.db` | WG Manager database, read during the switch. |
| `PROXHAVEN_NAT_COMMAND` | `/usr/sbin/iptables-save -t nat` | Command that lists the host NAT rules. |

## Tools environment

`proxhaven-tools` has no configuration file either.

| Variable | Default | Purpose |
|---|---|---|
| `PROXHAVEN_USER` | `proxhaven` | Only this user may connect to the socket. |
| `PROXHAVEN_SOCKET` | `/run/proxhaven-tools/tools.sock` | Socket the web service connects to. |
| `PROXHAVEN_PVE_URL` | `https://127.0.0.1:8006` | Proxmox API, used to check each user's permission. |
| `PROXHAVEN_PVE_CERT` | the same two files as the helper | One certificate to accept instead. For tests. |
| `PROXHAVEN_RELEASES_URL` | the releases of this repository on `api.github.com` | List of published versions. For tests; the package itself always comes from this repository. |

## Files and directories

| Path | Owner | Mode | Contents |
|---|---|---|---|
| `/etc/proxhaven/config.toml` | `root:proxhaven` | `0640` | Panel configuration. |
| `/var/lib/proxhaven/` | `proxhaven` | `0700` | `proxhaven.db` (preferences and audit log), generated TLS certificate, upgrade backups in `backups/<version>/`. |
| `/var/lib/proxhaven-helper/` | `root` | `0700` | `network/` database, `network.key` master key, `backups/` from the switch. |
| `/var/lib/proxhaven-tools/` | `root` | `0700` | Copy of the server's network files while a change waits for confirmation, and the package being installed in `update/`. |
| `/run/proxhaven-tools/` | `root` | `0711` | `tools.sock`, which only the `proxhaven` user can open. |
| `.proxhaven-trash/` at the root of each disk | `root` | `0700` | Deleted files and the last 10 versions of each edited file, until you empty the trash. Containers have their own. |
| `/run/proxhaven/` | `root:proxhaven` | `0750` | `helper.sock`. |
| `/run/proxhaven-helper/` | `root` | `0700` | Runtime state that must survive a helper restart. |
| `/etc/wireguard/` | `root` | `0600` files | WireGuard configurations of the host, with a copy next to each before a change. |
| `/etc/iptables/` | `root` | | Saved rules, restored at boot by `iptables-persistent`. |
| `/etc/sysctl.d/` | `root` | | Makes `net.ipv4.ip_forward=1` permanent. |

Sessions are **never** written to disk: restarting `proxhaven-web` signs everyone out.

## Ports

| Port | Service | Notes |
|---|---|---|
| `8787/tcp` | ProxHaven | Default; change it with `proxhaven-setup`. |
| `8006/tcp` | Official Proxmox panel | Untouched. ProxHaven calls it on `127.0.0.1`. |
| `8765/tcp` | WG Manager | Stopped after the switch, started again by **Back to WG Manager**. |
| `51820/udp` | WireGuard | Default listen port on each VPS. The host gets one `wgN` interface per VPS. |

## Limits and timeouts

| What | Value |
|---|---|
| Session lifetime | 8 hours, renewed with Proxmox after each hour of use |
| Idle timeout | 1 hour (live updates do not count as activity) |
| Two-factor step | 5 minutes to type the code |
| Sign-in failures | 8 per 10 minutes per address (per /64 in IPv6). 60 per account, not applied to addresses that signed in to it in the last 30 days |
| Unlocked session | 15 minutes since the last protected action |
| File upload | Parts of 8 MiB, no limit for the whole file |
| File in the editor | 1 MiB of text |
| Folder listing | 5,000 entries |
| Image download | 45 minutes |
| Server network change | Undone after 2 minutes unless confirmed |
| Console grant | Single use, valid for 30 seconds |
| Request body | 64 KiB (file content: 8 MiB) |
| Helper call | 30 seconds, 64 KiB request, 8 MiB response |
| Container task | 15 minutes |
| Switch rollback | 2 minutes unless confirmed |
| Undo after the switch | 30 days |

---

<p align="center"><a href="installation.md">← Installation</a> · <a href="README.md">Documentation index</a> · <a href="networking.md">Networking →</a></p>
