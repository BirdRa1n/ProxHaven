<p align="center"><img src="assets/icons/package.svg" width="56" alt=""></p>

<h1 align="center">Installation</h1>

<p align="center">Install, configure, upgrade and remove ProxHaven on a Proxmox VE 9 server.</p>

---

## Contents

- [Requirements](#requirements)
- [Install](#install)
- [Choose the address](#choose-the-address)
- [First sign-in](#first-sign-in)
- [HTTPS certificate](#https-certificate)
- [Behind a reverse proxy](#behind-a-reverse-proxy)
- [Upgrade](#upgrade)
- [Remove](#remove)
- [Troubleshooting](#troubleshooting)

## Requirements

| | |
|---|---|
| **Proxmox VE** | 9.x, on Debian 13 (trixie) |
| **Architecture** | amd64 |
| **Access** | A root shell on the server, to install the package |
| **Account** | Any Proxmox account. Network management needs `Sys.Modify` on `/`. |
| **Memory** | Under 50 MB for both services at rest (measured: 27 MB after use, 30 MB peak) |

The package pulls in `adduser`, `ca-certificates`, `iproute2`, `iptables`, `openssh-client` and `wireguard-tools`. It recommends `iptables-persistent`, which restores the firewall rules after a reboot. Without it, port forwards come back only when the helper re-applies them.

Nothing else runs on the server: no Rust, Node.js or Python runtime. The web interface is built into the `proxhaven-web` binary.

## Install

1. Download `proxhaven_<version>_amd64.deb` and `SHA256SUMS` from the [releases page](https://github.com/BirdRa1n/ProxHaven/releases). Releases are built by CI in a `debian:trixie` container from a `v*` tag. You can also [build the package yourself](development.md#building-the-package).
2. Check the download and install it, as root:

   ```bash
   sha256sum -c SHA256SUMS
   apt install ./proxhaven_*_amd64.deb
   ```

   The installer creates the `proxhaven` system user and `/etc/proxhaven` (`root:proxhaven`, `0750`). On a first install the services stay stopped until you choose an address, and the installer says so.

3. Run the setup:

   ```bash
   proxhaven-setup
   ```

## Choose the address

`proxhaven-setup` can be run again at any time. It changes only the `listen` line of `/etc/proxhaven/config.toml` and keeps the rest of the file.

| Option | Meaning |
|---|---|
| `--listen ADDRESS:PORT` | IPv4 address and port the panel listens on. A bare address gets port 8787. |
| `--all-interfaces` | Confirms `0.0.0.0`, which exposes the panel on every network of the server. |
| `-h`, `--help` | Shows the usage. |

Without `--listen`, it lists the server's IPv4 addresses in this order and lets you pick one by number or type another:

1. **Tailscale** (`tailscale*` interfaces): reachable only from your tailnet. The recommended choice.
2. **Private** addresses (`10/8`, `172.16/12`, `192.168/16`).
3. **Public** addresses.

The default answer is the first Tailscale or private address. A public address is never suggested: it is used only when you pick it. With no such address the default is `127.0.0.1`.

It refuses a port that another program already uses, and it refuses `0.0.0.0` unless you pass `--all-interfaces` or confirm interactively. Then it enables and starts `proxhaven-helper` and `proxhaven-web` and checks that both are running.

```bash
# Non-interactive examples
proxhaven-setup --listen 100.64.0.10:8787
proxhaven-setup --listen 0.0.0.0:8787 --all-interfaces
```

> [!TIP]
> The web service keeps retrying without limit if the chosen address does not exist yet, for example while Tailscale is still connecting after a reboot.

## First sign-in

Open `https://<address>:8787`. Sign in with the same user, password and realm you use on the official panel (`pam`, `pve` or any other realm Proxmox offers). If the account has two-factor authentication (TOTP), a second screen asks for the code.

- The interface follows your browser's language (English, Brazilian Portuguese or Spanish). You can change it in the side menu; the choice is saved for your account.
- Everything you see is filtered by your Proxmox permissions. A user with access to two containers sees only those two.
- The **Network** area appears only for accounts with `Sys.Modify` on `/`.
- The server's terminal, files and network interfaces appear only for `root@pam`.

### Turn on two-factor authentication

Terminals on the server, files, server network and Docker changes need an *unlocked* session: your password and a second-factor code, asked again in the panel. **An account without two-factor authentication cannot unlock.** To enrol it, in the official panel (port 8006):

1. Open **Datacenter → Permissions → Two Factor**.
2. Choose **Add → TOTP** for the account and scan the code with an authenticator app.
3. Choose **Add → Recovery Keys** and keep them somewhere safe, for the day you lose the phone.

Proxmox accepts each TOTP code only once. If the code you just used to sign in is refused, wait for the next one.

## HTTPS certificate

The panel always serves HTTPS.

- **Without configuration**, it generates a self-signed certificate on first start and stores it in `data_dir` (`/var/lib/proxhaven`). The browser will warn once; compare the fingerprint before accepting.
- **With your own certificate**, set both paths in `/etc/proxhaven/config.toml`. The `proxhaven` user must be able to read them.

  ```toml
  tls_cert = "/etc/proxhaven/tls/fullchain.pem"
  tls_key  = "/etc/proxhaven/tls/privkey.pem"
  ```

  ```bash
  install -d -m 0750 -o root -g proxhaven /etc/proxhaven/tls
  install -m 0640 -o root -g proxhaven fullchain.pem privkey.pem /etc/proxhaven/tls/
  systemctl restart proxhaven-web
  ```

## Behind a reverse proxy

When a proxy such as Caddy, nginx or a Cloudflare tunnel serves the panel under another name, tell ProxHaven its public address. Console WebSockets check the `Origin` header against it.

```toml
listen = "127.0.0.1:8787"
origin = "https://panel.example.com"
trusted_proxies  = ["127.0.0.1"]
client_ip_header = "x-real-ip"
```

`trusted_proxies` is the address the proxy connects **from**, and `client_ip_header` the header it fills with the visitor's address: `cf-connecting-ip` for a Cloudflare tunnel. With them, the sign-in limit and the audit log use the real address of each visitor. The panel trusts that header completely on those connections, so the proxy must overwrite it, never pass on what the visitor sent, and nobody else should be able to connect from that address.

The proxy must:

- connect to the panel over HTTPS (it never serves plain HTTP);
- keep the `Host` header, or set `origin` as above;
- forward WebSocket upgrades on `/api/console/*`;
- accept request bodies of 8 MiB (uploads are sent in parts of that size);
- not buffer `GET /api/live`, a Server-Sent Events stream.

<details>
<summary><b>Caddy example</b></summary>

```caddyfile
panel.example.com {
  reverse_proxy https://127.0.0.1:8787 {
    header_up X-Real-IP {remote_host}
    transport http {
      tls_insecure_skip_verify   # only for the self-signed certificate on the same host
    }
    flush_interval -1
  }
}
```
</details>

## Upgrade

### From the dashboard

When a new version is out, the dashboard shows its release notes and asks whether to install it. Sign in as `root@pam` and choose **Update now**. The package is downloaded and verified, the panel restarts, and you sign in again. Machines, rules and tunnels keep running.

If it fails, the dashboard says why. The details are in:

```bash
journalctl -u proxhaven-tools -u proxhaven-update
```

The server asks `api.github.com` for new versions when an administrator opens the dashboard, at most once an hour. To turn that off, set `check_updates = false` in `/etc/proxhaven/config.toml`.

### By hand

Install the new package over the old one:

```bash
sha256sum -c SHA256SUMS
apt install ./proxhaven_*_amd64.deb
```

Before the new version opens the database, the installer saves a copy in `/var/lib/proxhaven/backups/<previous-version>/`. Services that were enabled are restarted. Coming from a version before 0.3.0, `proxhaven-tools` is also enabled; to do without the server tools, run `systemctl disable --now proxhaven-tools`, and later upgrades keep it off. Your configuration and the network area are kept.

## Remove

| Command | Effect |
|---|---|
| `apt remove proxhaven` | Stops and disables the services. Configuration and data stay. |
| `apt purge proxhaven` | Also deletes `/etc/proxhaven`, `/var/lib/proxhaven` and the `proxhaven` user. |

`apt purge` is careful with the network:

- It **never** deletes `/etc/wireguard` or WG Manager's files.
- If any `PXH-*` firewall rule is still active, it **keeps** `/var/lib/proxhaven-helper`: without the master key those rules could not be managed, and you could not go back to WG Manager.
- Otherwise it deletes the network database and key, but **keeps** the switch backups in `/var/lib/proxhaven-helper/backups` if there are any.

- If a change of the server's network is waiting for confirmation, it keeps `/var/lib/proxhaven-tools/network`, which holds the previous files.
- Trash folders (`.proxhaven-trash`) stay, because they may hold your files. Empty them in the panel first.

To remove everything after a switch, first use **Back to WG Manager** in the panel, or remove the `PXH-*` chains yourself, then purge.

## Troubleshooting

```bash
# All services
systemctl status proxhaven-web proxhaven-helper proxhaven-tools
journalctl -u proxhaven-web -u proxhaven-helper -u proxhaven-tools --since "1 hour ago"

# What is listening
ss -ltnp | grep 8787
```

| Symptom | Cause and fix |
|---|---|
| The page does not open | Check `listen` in `/etc/proxhaven/config.toml` and that the address exists on the server (`ip -br addr`). Run `proxhaven-setup` again to change it. |
| "Proxmox is not responding" after sign-in | `pveproxy` is down or `pve_url` is wrong. `systemctl status pveproxy`. |
| "Proxmox certificate changed" | The panel accepts only the exact certificate Proxmox uses, which the helper reads from `/etc/pve/local`. After replacing the Proxmox certificate, restart the services. |
| Sign-in refused after several attempts | 8 failures in 10 minutes from one address lock sign-in for that address. Wait 10 minutes. If it happens to everyone at once behind a proxy, set `trusted_proxies` and `client_ip_header`. |
| "This account has no two-factor authentication" | Enrol it in the official panel: see [Turn on two-factor authentication](#turn-on-two-factor-authentication). |
| Server tools are not available | `proxhaven-tools` is stopped: `systemctl status proxhaven-tools`. |
| Files of a container do not open | The container is privileged, and its root is the server's root. Convert it to unprivileged with a backup and restore. |
| The Network area is missing | Your account needs `Sys.Modify` on `/` in Proxmox. |
| "Network area unavailable" in the log | The helper cannot read its master key. Check ownership and mode of `/var/lib/proxhaven-helper` (`root`, `0700`). |
| A port works only until reboot | Install `iptables-persistent`. |

Still stuck? Open an [issue](https://github.com/BirdRa1n/ProxHaven/issues) with the log lines (remove addresses and names you do not want to share).

---

<p align="center"><a href="README.md">Documentation index</a> · <a href="configuration.md">Configuration →</a></p>
