# ProxHaven: server tools design

**Status:** approved on 2026-12-19, to be built as one delivery.

## 1. Why

The owner wants to stop needing SSH and the official panel for daily work. The panel is published on the internet, so every new feature here is as sensitive as a root password.

**Goals:** Proxmox terminal; files on the server and inside containers; Docker in containers; disk and network usage; IPv4/IPv6 of the server's own interfaces.

**Non-goals:** files inside VMs; creating or deleting Docker containers; editing firewall rules; clusters (only the node ProxHaven runs on).

**Would be a failure:** a stranger reaching any of this with only a password; a container reaching the server through a file name; a network change that leaves the server unreachable.

## 2. Approaches considered

| Protecting the internet-facing panel | Trade-off |
|---|---|
| **Second factor required by the panel (chosen)** | One-time setup in Proxmox |
| Cloudflare Access only | Depends on configuration outside the panel |
| Ask for the password again | Useless once the password leaks |

| Where the root work happens | Trade-off |
|---|---|
| **Separate service, `proxhaven-tools` (chosen)** | One more unit |
| Inside `proxhaven-helper` | Its sandbox would have to be removed |
| Commands built by the web part | Any bug becomes a root shell |

## 3. Access

- **Unlocking.** Terminal, files, server network and Docker changes need an *unlocked* session. Unlocking repeats the sign-in: password and second-factor code. Proxmox has no call that checks only the code. An account without a second factor cannot unlock. It lasts 15 minutes from the last use.
- **Who.** Terminal, server files and server network: `root@pam`. Containers: `Sys.Modify` on `/`. `proxhaven-tools` checks this with Proxmox on its own, reading the account from the signed ticket.
- **Real address.** `trusted_proxies` and `client_ip_header` in `config.toml`. The header counts only when the connection comes from a listed proxy.
- **Sign-in limit.** 8 failures in 10 minutes per address (per /64 in IPv6). An account-wide limit of 60 does not apply to addresses that signed in to that account in the last 30 days, so a stranger cannot lock the owner out.
- **Recent sign-ins** are stored and shown.

## 4. Files

One short-lived process per operation. For a container, the process first enters the container's user and mount namespaces, so it has only the container's own rights and sees only its files: symbolic links cannot reach the server. Privileged containers are refused.

- Uploads go in parts of 8 MiB, because Cloudflare limits a request to 100 MB. The file appears under its name only when complete.
- Saving compares a version, writes a new file and swaps it in. The previous version goes to the trash.
- The trash is `.proxhaven-trash` at the root of each filesystem, so deleting is instant and never copies data. It is emptied by the user.
- On the server, `/etc/pve`, `/proc`, `/sys` and `/dev` are read-only and ProxHaven's own secrets are hidden.

## 5. Docker and usage

Commands run through `pct exec` with fixed scripts; names are validated and passed as arguments. Downloads of images run in the background and are followed by the page. Usage shows filesystems, interfaces, addresses and traffic.

## 6. Server network

`/etc/network/interfaces` is edited keeping every line ProxHaven does not own. Each family is set to off, automatic or fixed, and interfaces can be turned on or off. The change is refused if the official panel has a pending one.

Before applying, the old files are kept and a separate systemd unit is started that restores them after 2 minutes unless the change is confirmed. If the server restarts in that window, the old files are restored before the network comes up.

## 7. My calls

- Moving between filesystems is refused instead of copying silently.
- New files inherit the owner of their folder.
- Updating an image does not recreate its containers.
