# ProxHaven, delivery 2: network and the switch from WG Manager

Status: approved on 2026-12-17, with Sites postponed. Continues the [delivery 1 design](2026-12-17-proxhaven-delivery-1-design.md).

## 1. Goal

Manage VPS, WireGuard, ports and Cloudflare from ProxHaven, bring over what already exists and retire
WG Manager. At the end, a single panel handles the machines and the network.

**It works when:** the ports and domains that worked before the switch work after it, and it is possible to go back.

**Must not happen:** losing access to the VPS or to Proxmox; deleting a rule, key or tunnel without confirmation; the panel
saying a port is active when the rule does not exist.

**Out of this delivery:** Sites (section 9), community scripts, other tunnel providers, IPv6 for ports, the cloud firewall and
the Proxmox firewall, and renaming the repository.

## 2. What exists today

Surveyed on 2026-12-17, read-only, on the server and on both VPS.

- A port can take two paths. **Direct:** VPS → machine with its own WireGuard. **Through the server:** VPS →
  Proxmox → machine on the local network.
- WG Manager keeps its rules in its own chains (`WGM-PRE`, `WGM-POST`, `WGM-FWD`), on the server and on the VPS.
  It changes them only when someone uses the panel. Stopping it brings nothing down.
- One VPS still has old rules from before WG Manager. Some use **the same ports with another destination** and only
  have no effect because WG Manager's come first. Removing its chains, even for an instant, would divert traffic.
- Some rules disabled in the panel are still active on the server, outside the chains.
- Some rules point to addresses obtained by DHCP.
- **Both VPS already use ports 80 and 443 with their own `nginx`.**
- There is a WireGuard peer that never connected and a Cloudflare tunnel the panel does not know about.
- The server uses `iptables` in legacy mode; the VPS use `nf_tables`.
- Keys and tokens are in plain text in WG Manager's database.

## 3. Approaches

| Approach | For | Against |
|---|---|---|
| **A. Take over in place** (chosen by the user) | Does not touch tunnels or machines; an interruption of seconds or none | Inherits the leftovers, which are listed for a decision |
| B. Build from scratch alongside | Clean configuration and new keys | Touches every machine, some by hand |
| C. Import only the records | Lowest risk on day one | Two panels for an indefinite time |

It was also the user's decision to do everything in one delivery, not two, and to leave Sites for later.

## 4. Architecture

```
browser ── proxhaven-web ──socket── proxhaven-helper ─┬─ server iptables and WireGuard
           (no privileges)          (root)            ├─ ssh ── VPS
                                                      ├─ Cloudflare API
                                                      └─ isolated task ── container
```

- **The helper owns the network.** The registry and the secrets live in a database of its own that the web part cannot open.
- **Fixed operations.** The helper accepts a closed list of requests with defined types. There is no "run
  this command" request, nor paths or script fragments coming from the web.
- **Administrator checked on every request**, in Proxmox itself (`Sys.Modify` on `/`), as in delivery 1. This also
  applies to viewing the network area.
- **Work without a user.** On its own, the helper only reads state and corrects the address of rules already authorized.
- **VPS over SSH**, with the system's `ssh` client and each VPS's identity pinned. If it changes, ProxHaven stops and
  warns. Nothing is installed on the VPS.
- **Containers.** Installing WireGuard or `cloudflared` runs in a separate systemd task, with scripts shipped
  in the package. That way the helper keeps its systemd protection.

With this, the helper becomes as powerful as root. The defense is no longer what it *can* do but what it
*accepts* to do. That is why the list of requests will have its own tests and a separate review.

## 5. Secrets

- WireGuard and SSH keys and Cloudflare tokens are encrypted (AES-256-GCM). The master key lives in a
  separate file, readable only by root.
- This protects copies of the database, not a server already compromised as root. Restoring a backup requires the database **and** the key.
- Secrets go in but never come out: the interface shows only "present". The exception is the configuration of a new
  WireGuard peer (phone, Windows), shown **once**, at creation.
- `ssh` receives the key through an in-memory file, deleted after use.
- Every change goes to the audit log: who, when, what. Never the value of a secret.

## 6. Ports

- The user picks the VPS, public port, protocol, **machine** and target port. The path is automatic: direct if the
  machine has WireGuard with that VPS; through the server otherwise. It can be changed under "Advanced".
- An address without a machine is also accepted, for devices on the local network.
- **Following the machine.** For machines with rules, the helper checks the address every 30 seconds. It changes the rule only after
  two matching readings, with an address inside the local network that does not belong to the server, the router or another machine. When
  in doubt, it keeps the rule and warns. VMs need the QEMU agent; without it, the address is fixed.
- **Busy ports.** Creation is refused if the port is already used by a program on the VPS (today, 22, 80 and 443, for
  example) or by another rule, including old ones. The message says by whom.
- **Real state.** The screen compares the record with what exists on the VPS and the server: active, partial, missing or
  no response. With the VPS down, it shows "no response", never "active".
- **Cloud firewall.** The panel does not control it. After creating a TCP port, it tests the connection from the public address and,
  if it fails, reminds you to open the port at the provider. UDP cannot be confirmed this way, and the screen says so.

Rules live in their own chains (`PXH-PRE`, `PXH-POST`, `PXH-FWD`). Each change rebuilds the chains at once and
saves them for the next boot. Third-party rules are not touched.

## 7. VPS and WireGuard

- **VPS:** add, test, detect what already exists, install WireGuard, connect to the server and remove from the panel.
- **Peers:** see last contact and traffic; add a Proxmox machine or an external device; remove.
- **Rotate keys:** one button per tunnel, never automatic. If contact does not come back within 30 seconds, the previous keys
  are restored.
- Before any change to a WireGuard file, a copy is saved next to it.
- Removing a VPS with active ports requires confirming the list of what will stop working.

## 8. Cloudflare

- Accounts (tokens), tunnels, public hostnames and `cloudflared` state, with installation in containers.
- Before writing, ProxHaven reads the current configuration at Cloudflare and changes only what the user changed. Hostnames created
  elsewhere are kept and show as "created outside the panel".
- The DNS record is changed only if it does not exist or already points to the tunnel. If it points elsewhere, it asks first.
  It is deleted only if it still points to the tunnel.
- Tunnels without a machine and the server's own tunnel appear in the list and can be linked.
- Two identical hostnames on the same tunnel get a warning, because only the first one applies.

## 9. Sites: postponed

WG Manager also publishes several HTTPS hostnames on a single port 443, with Caddy in a container. The feature was never
used and requires 80 and 443 to be free on the VPS, which neither of the two meets today. Cloudflare covers the domains in use.

The migration checks whether any sites are registered. If there are, it warns that they will not be brought over and does not let the switch continue
without a specific confirmation.

## 10. The switch

A screen guides each step, and nothing moves on its own until step 4.

1. **Inspect.** Compares database, server and VPS. Each difference asks for a decision: bring it, leave it as it is or remove it
   later. The default is to leave it as it is. Fixes three limits of the current preview: recognizes WireGuard addresses
   inside VMs, shows rules with the same port and another destination, and explains routes without a tunnel.
2. **Back up.** Copies the database, the WireGuard files and the rules of the server and the VPS, in root-only folders. Without
   verified copies, it does not continue.
3. **Stop** and disable WG Manager. The program and its data stay where they are.
4. **Take over**, one VPS at a time and the server last:
   1. create the new chains, still without effect, and check their content;
   2. schedule **on the machine itself** an automatic rollback in 2 minutes, which works even if the connection drops;
   3. swap the old chains for the new ones in a single operation per table, with no gap in which neither applies;
   4. compare with the test taken before the switch. A service that already did not respond does not count as a failure;
   5. ask for the user's confirmation and cancel the automatic rollback.
5. **Finish.** Removing the leftovers marked in step 1 is a separate action, with the exact list and a new confirmation.

**Undo.** The `WGM-*` chains are kept, without effect, for 30 days. The "Back to WG Manager" button re-links them and
re-enables the service. Changes made in ProxHaven after the switch stop applying, and the screen lists them first. New tunnels and
Cloudflare hostnames are not undone. After 30 days, the panel offers the cleanup; it does not delete on its own.

WireGuard tunnels are not restarted at any point during the switch.

Only one panel changes the network at a time. Before the switch, and after "Back to WG Manager", ProxHaven's network area is
read-only. If WG Manager is started again from outside after the switch, the dashboard warns.

## 11. Screens

A new **Network** menu item, with Ports, VPS and Cloudflare. Each machine's page shows its ports,
tunnels and hostnames with actions. The dashboard warns about a missing rule, an unresponsive VPS and a stopped tunnel. It follows the
approved look, in all three languages and on phone screens.

## 12. Failures

| Situation | What happens |
|---|---|
| VPS does not respond when saving | Nothing is saved; the rule does not exist only in the records |
| VPS applied and the server failed | The VPS goes back to its previous state; if that is not possible, the rule becomes "partial", with "Try again" |
| Connection drops during the switch | The machine itself rolls back in 2 minutes |
| Server reboots during the switch | The old rules apply, since the new ones are saved only after the confirmation |
| Someone changes the rules from outside | The state shows the difference; the panel does not rewrite without being asked |
| Two administrators at the same time | Changes are queued; the second is refused if it started from old data |

## 13. Tests

- Generated rules compared with real output, without personal data, in both `iptables` modes.
- In CI, isolated networks simulate internet, VPS, server and container, with real traffic. They cover both paths, conflicting old
  rules, a drop in the middle of the switch, automatic rollback and undo, without losing open connections.
- Cloudflare and SSH simulated, including a token without permission and a changed identity.
- Helper tests: malformed request, user without permission and an injection attempt in each text field.
- Interface in all three languages, as in delivery 1.

## 14. Done when

1. The switch on the real server keeps every port and domain that worked before.
2. The automatic rollback and "Back to WG Manager" were tested on the real server before the final switch.
3. After rebooting the server, everything comes back on its own.
4. No secret appears in logs, responses or the web part's database.
5. At rest, both services together use less than 50 MB.

Each action on the server and the VPS still requires the user's authorization at the time.

## 15. My decisions, which you can change

- Only administrators see and change the network.
- Going back: 2 minutes automatically and 30 days through the button.
- Address checked every 30 seconds.
- Old rules stay as they are until you decide.
- Rotating keys is never automatic.

**Left to whoever implements it:** table format, module split, libraries and screen texts.
