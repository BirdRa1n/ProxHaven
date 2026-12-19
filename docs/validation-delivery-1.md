# Delivery 1 validation on a real server

Performed on 2026-12-17 on a Proxmox VE 9.3 (Debian 13) server in daily use, with 11 containers and 1 VM.
Version: `2ab6591`, with the package built by CI.

| Check | Result | How it was verified |
|---|---|---|
| Install and service start | ✅ Passed | Logs: no errors or restarts |
| Listens only on the chosen address (Tailscale) | ✅ Passed | Open ports on the server |
| API refuses anyone not signed in | ✅ Passed | Requests without a session get `401` |
| Sign-in with `root@pam` | ✅ Passed | Logs |
| Start and shut down a container | ✅ Passed | Proxmox tasks finished `OK`, about 4 s each |
| Container console | ✅ Passed | Tested by the user; session closed with `OK` in Proxmox |
| Start a VM and open its console | ✅ Passed | Tested by the user; tasks `OK` in Proxmox |
| Screen data and migration preview | ✅ No problems | Reported by the user; counts were not compared item by item |
| Memory of both services | ✅ Passed (target: 50 MB) | 4 MB before the first sign-in, 27 MB after use, 30 MB peak |
| Official panel and WG Manager | ✅ Still working | Both respond normally |
| Services, ports, NAT rules and machine state | ✅ Unchanged after install and the container test | Before and after comparison |

The hash of WG Manager's database changed between the two comparisons. The cause is WG Manager itself, which
updates `vps.last_seen`: it was the only column that changed during 100 seconds of observation. The ProxHaven
service sees that folder as read-only.

## Not yet tested on a real server

- Shutting down a VM.
- Sign-in with a second factor.
- An account with limited permissions.
- Package upgrade and removal (these pass in CI).
