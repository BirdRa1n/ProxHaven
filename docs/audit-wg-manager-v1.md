# WG Manager v1 audit and fw-manager migration plan

> [!NOTE]
> **Historical document.** This audit predates ProxHaven. It led to WG Manager v2, which ProxHaven later replaced. ProxHaven keeps its rules in `PXH-*` chains; the `WGM-*` chains described here are the ones the [switch](networking.md#switching-from-wg-manager) takes over.

Date: 2026-10-22 · Scope: the repository code (v1.0.0), Proxmox host `pve` (100.94.93.106) and an Oracle VPS (147.15.36.121).
On the servers the audit was **read-only**: nothing was changed, and both `fw-manager` scripts stayed where they were.

---

## 1. Why v1 did not replace fw-manager

The root cause is that the panel modeled a different topology from the one actually in use.

| | Real topology (fw-manager) | What v1 assumed |
|---|---|---|
| Who runs WireGuard | Only the **Proxmox host** (`10.10.0.2`) | **Each LXC** runs its own WireGuard |
| Hop 1 | VPS `ens3:port` → DNAT → `10.10.0.2:port` | VPS → DNAT → container's WireGuard IP |
| Hop 2 | Host `wg0:port` → DNAT → `192.168.1.x:port` (vmbr0) | — (did not exist) |
| VMs (e.g. Windows 101) | Work: an address on the LAN is enough | Impossible: a VM is not an LXC |

Without the second hop, the panel could not represent any of the host's rules, and VMs could not receive traffic.

**In v2:** each forward has a **mode**. The `host` mode (Internet → VPS → Proxmox host → LAN) is recommended and is exactly what fw-manager did. The `direct` mode (VPS → WireGuard peer) serves containers that run their own tunnel, such as emqx (`10.10.0.3`).

---

## 2. Current state of the servers (findings)

### Oracle VPS

- **No DNAT points to `10.10.0.2`.** As a result, every fw-manager rule on the host is orphaned today: 80, 443, 1080, 7000, 7778, 7882, 8888, 15000 and 15777. Only the direct rules to emqx (`10.10.0.3`) and to `10.10.0.4:7777` work.
- **6 peers on `wg0`, 2 of them with `allowed ips: (none)`** (`WcEC…` and `bT7r…`). This is the classic symptom of a duplicate address: WireGuard moves the address to the newest peer and the previous one stops receiving traffic.
- **nginx listens on 80/443 on the VPS itself.** If the orphaned 80/443 → `192.168.1.138` rules were re-enabled, they would take nginx's place. v2 warns about this conflict in the form and in the import wizard.
- **Duplicate rules everywhere:** 5× `POSTROUTING -o ens3 MASQUERADE`, `-j MASQUERADE` with no filter at all, `FORWARD -o/-i wg0 ACCEPT` twice and the 8010/8011 multiport repeated. The cause is wg-quick's `PostUp`, which re-inserts the rules on every restart, plus repeated runs of the scripts.
- **In `FORWARD`, 8 ACCEPT rules come after a `REJECT`** and are never evaluated. Nothing breaks today only because `-o wg0 -j ACCEPT` accepts everything first.

### Proxmox host

- **The panel's database gave CT 103 (oxicloud) the address `10.10.0.2/24`, which is the host's own tunnel address.** Moreover, CT 103 no longer exists in `pct list`.
- **4 rules to `192.168.1.107` (8083, 8084, 8883, 1883) lack `-i wg0`.** They capture any traffic the host forwards on those ports, including containers going out to the internet on 8883/1883.
- The host's `fw-manager` was written for the `192.168.2.x` network (it is in the prompt's example), but the real LAN is `192.168.1.x`.
- `data.db` and `.env` have mode **644**, readable by every user on the host. They hold the WireGuard private keys, the Cloudflare token and the `SECRET_KEY`.
- Recurring journal error: `Error reading SSH protocol banner`. It is the statistics collector trying the second VPS (`23.26.127.10`) without a banner timeout.

---

## 3. Security of the v1 code

| # | Severity | Problem | Fix in v2 |
|---|---|---|---|
| 1 | Critical | **Command injection**: `target_ip`, `protocol`, names and hostnames were interpolated into shell scripts run as root on the VPS and the host | Strict validation of everything (`validators.py`); scripts sent over stdin; rules generated in `iptables-restore` format |
| 2 | Critical | **Any Proxmox user** (even an unprivileged one, from any realm) became root on the host and the VPS through the panel | Sign-in requires the `Sys.Modify` privilege on `/` (configurable) |
| 3 | Critical | **Path traversal** in the SSH key upload: the file name came from the VPS name (`../../etc/cron.d/x`) | Random name (`uuid`), created with `O_EXCL` and mode 600 |
| 4 | High | `SECRET_KEY` fell back to `"change-me-in-production"` when missing, which allowed forging JWTs | The panel generates and keeps a random key when there is no valid one |
| 5 | High | SSH with `AutoAddPolicy`, that is, without checking the server key (MITM) | TOFU: the server key is pinned on first contact and any change is refused |
| 6 | High | JWT in `localStorage` and in the SSE query string (shows up in logs and proxies) + CORS `*` with credentials | `httpOnly` + `SameSite=Strict` cookie, no CORS, mandatory anti-CSRF header and CSP |
| 7 | High | Proxmox ticket exposed to the frontend and in the URL; it expires in 2 h while the JWT lasts 8 h (importing LXC and fixing permissions failed silently) | The ticket no longer leaves the server; local operations use `pvesh`/`pct` |
| 8 | Medium | `data.db`/`.env` at 644 | `umask 077`, `chmod 600` at start and in the installer |
| 9 | Medium | Sign-in without an attempt limit | 8 failures per IP every 10 min |
| 10 | Medium | The panel listened on `0.0.0.0` with no way to change it | Configurable `PANEL_HOST` (recommended: the Tailscale address) |
| 11 | Low | `/api/missing-route` returned `index.html` with status 200 | JSON 404 |

---

## 4. Functional bugs in v1

- **Target port ignored**: the script always did DNAT to `$DEST:$PORT`, so `8080 → :80` never worked.
- **Editing a rule did not change iptables**: only the database was updated. When removed later, the panel deleted the "new" rule, which did not exist, and the old one stayed forever.
- **"Both" protocol broken in synchronization**: `apply-missing` ran `iptables -p both` and failed. The diff never matched (`both` ≠ `tcp`/`udp`) and every "reapply" duplicated rules.
- **Rules inserted with `-A FORWARD` after the `REJECT`**, where they have no effect.
- **WireGuard address allocation** looked only at the database, not at the VPS's real peers. That is where the `10.10.0.2` given to CT 103 and the `(none)` peers came from.
- **Removing WireGuard from an LXC did not remove its peer from the VPS**, leaving orphaned peers to pile up.
- `recharts` was imported by the Dashboard but **was not in `package.json`**: `npm run build` failed on a clean install.
- `install.sh` ran `cp -r . /opt/wg-proxy-manager` from inside `/opt/wg-proxy-manager` (as the README instructed), and `set -e` aborted the install.
- Dead and duplicate files: `backend/tunnels.py`, `routers/database.py`, `routers/wireguard.py`, `routers/client.ts`.
- Cloudflare: deleting a tunnel or route did not remove the CNAME; the zone was guessed from the last two labels (fails on `.com.br`); `update_tunnel_config` ignored API errors.
- Node hard-coded to `"pve"`, deprecated `asyncio.get_event_loop()` and ORM objects used outside their session in threads.

---

## 5. How v2 applies rules

- **Own chains**: `WGM-PRE` and `WGM-POST` (nat) and `WGM-FWD` (filter), linked at **position 1** of PREROUTING/POSTROUTING/FORWARD. They come before the `REJECT`, Docker and Tailscale.
- **Declarative and atomic application**: every change rebuilds the chains from the database with `iptables-restore --noflush`. That makes duplicate or ghost rules impossible. Validated on the Proxmox host's real `iptables-nft`, in a throwaway network namespace.
- **Nothing from third parties is touched**: rules from fw-manager, Docker, Tailscale and `PostUp` stay as they are.
- **Persistence**: `iptables-save > /etc/iptables/rules.v4`, with a single backup of the original in `rules.v4.wgm-original`.
- **Live state**: the list shows, per rule, whether each hop (VPS/host) is `applied`, `partial` or `missing`.
- `MASQUERADE` restricted to destination and port, with no global rule.

---

## 6. Migration plan (no downtime)

1. **Update the panel on the host**: `git pull && ./install.sh`. The database, keys and `.env` are kept and the database gets an automatic backup.
2. **Servers → Oracle VPS 01 → Detect**: fills in the `10.10.0.2 via wg0` gateway automatically.
3. **Forwards → Import from fw-manager**: the wizard joins the two hops. "Host only" rules (today's orphans) come **unchecked**, because importing them would open new ports, such as 80/443, that conflict with nginx.
4. Check that every rule shows as `applied` on the VPS and the host. The old rules stay active in parallel without causing trouble.
5. When everything is right: **Clean up old rules for these ports**, in the wizard itself. Only the legacy lines for imported ports are removed. The `fw-manager` scripts are **not** deleted.
6. Optional: in Servers → Peers, remove the 2 `(none)` peers. First use **Remove WireGuard** on the missing CT 103, or delete it from the panel.

> On Oracle, remember to open the new ports in the VPC's **Security List**. The panel handles only iptables.
