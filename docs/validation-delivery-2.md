# Delivery 2 validation on a real server

Performed on 2026-12-18 on the same Proxmox VE 9.3 (Debian 13) server as delivery 1, with two VPS connected by
WireGuard. Version: `ba2129a`, with the package built by CI. Every check was read-only.

The switch was done through the panel, signed in as `root@pam`. The automatic rollback was tested on the backup:
armed during the switch and cancelled by the confirmation 5 seconds later.

| Check | Result | How it was verified |
|---|---|---|
| Package install and reinstall | ✅ Passed | `apt` simulation first; only `proxhaven` changes |
| Rules and services during install | ✅ Unchanged | Before and after comparison, for both installs |
| Helper runtime folder readable by root only | ✅ Passed (after `ba2129a`) | Mode `700` |
| ProxHaven hooks in place of WG Manager's | ✅ Passed | Host and both VPS: the three `PXH-*` hooks first, no `WGM-*` hook linked |
| Old chains kept for undo | ✅ Passed | `wgm:` rules still present, without hooks |
| WG Manager stopped and disabled | ✅ Passed | `systemctl` |
| Automatic rollback disarmed | ✅ Passed | `proxhaven-rollback.service` inactive on the host and both VPS |
| Rules saved for the next boot | ✅ Passed | `rules.v4` holds ProxHaven's rules and hooks, without Proxmox firewall chains |
| Proxmox firewall | ✅ No conflict | Disabled on this server |
| WireGuard tunnels | ✅ Passed | Handshakes under 2 minutes old |
| TCP ports on VPS 1's public address | ⚠️ 5 of 9 answered | Connection from a computer; the other 4 are explained below |
| Traffic through the new rules | ✅ Passed on the host and VPS 1 | `pxh:` rule counters above zero. VPS 2 has no ports configured |

The ports that did not answer over TCP are not a ProxHaven problem:

- one port is UDP only, in the game itself;
- one port has no service listening in the container;
- two ports go to a WireGuard peer with no handshake for about 33 days.

## Not yet tested on a real server

- UDP ports from outside, used by the games.
- Traffic through VPS 2.
- Undoing the switch within the window.
- The dashboard's external access coming from ProxHaven (depends on signing in to the panel).
- Creating, changing and removing ports through the panel.
- Cloudflare: accounts, tunnels and hostnames.
- Tasks inside containers.
- Following a container whose address changed.
- Rebooting the server and checking the saved rules.
