<p align="center"><img src="assets/icons/tasks.svg" width="56" alt=""></p>

<h1 align="center">Development</h1>

<p align="center">Build, run and test ProxHaven, and the conventions the codebase follows.</p>

---

## Contents

- [Prerequisites](#prerequisites)
- [Repository layout](#repository-layout)
- [Run it locally](#run-it-locally)
- [Tests](#tests)
- [Continuous integration](#continuous-integration)
- [Building the package](#building-the-package)
- [Releasing](#releasing)
- [Conventions](#conventions)

## Prerequisites

| Tool | Version | Used for |
|---|---|---|
| Rust | `1.100.1`, pinned in `rust-toolchain.toml` (minimum `1.95`) | Every crate |
| Node.js | 22 | Interface and end-to-end tests |
| Linux | Debian 13 recommended | `proxhaven-web` and `proxhaven-helper` use Unix APIs and do not build on Windows or macOS |
| `sqlite3` | any | Seeds WG Manager fixtures for the end-to-end suite |
| `iproute2`, `iptables`, `wireguard-tools` | any | The `lab` crate only |

The interface builds and its unit tests run on any OS.

## Repository layout

```text
.
├── crates/              Rust workspace (see Architecture → Workspace)
├── frontend/            React interface, embedded into proxhaven-web at build time
│   ├── src/api/         Typed API client, error codes, network types
│   ├── src/pages/       Screens
│   ├── src/charts/      SVG charts with accessible tables
│   └── src/i18n/        en.json, pt-BR.json, es.json
├── e2e/                 Playwright + axe scenarios
├── packaging/           systemd units, Debian scripts, proxhaven-setup, guest tasks and their tests
├── docs/                This documentation
└── .github/workflows/   CI, packaging and release
```

## Run it locally

### Interface only

```bash
npm ci --prefix frontend
npm run dev --prefix frontend      # http://localhost:5173
```

The Vite dev server proxies `/api` (including WebSockets) to `https://localhost:8787`, so point it at a running `proxhaven-web`.

### The whole panel against a simulated Proxmox

`pve-mock` is a small Proxmox API with fixed data: nodes, containers, a VM, tasks, task logs, RRD history and consoles. It signs in three users, all with the password `senha-de-teste`:

| User | Role |
|---|---|
| `admin@pve` | Administrator, sees the network area |
| `viewer@pve` | Read-only, limited set of machines |
| `totp@pve` | Requires a second factor |
| `root@pam` | Server terminal, files and interfaces |

The easiest way to run everything together is the end-to-end script, which builds the interface and the binaries, starts `pve-mock`, the helper (pointed at a temporary directory and WG Manager fixtures) and the web service on free ports, then runs Playwright:

```bash
npm ci --prefix frontend && npm ci --prefix e2e
npx --prefix e2e playwright install chromium
e2e/run.sh                         # all scenarios
e2e/run.sh tests/login.spec.ts     # one file
E2E_CHANNEL=chrome e2e/run.sh      # use the installed Chrome
```

Read `e2e/run.sh` to see the exact environment each service gets; it is the reference for running the services by hand.

## Tests

| Layer | Where | Command | What it covers |
|---|---|---|---|
| **Unit (Rust)** | every crate | `cargo test --locked` | Parsing, rule generation, sessions, limits, vault, protocol, Proxmox client against `pve-mock` |
| **Rule fixtures** | `crates/network`, `crates/legacy` | `cargo test -p network -p legacy` | Generated rules compared with real `iptables-save` output in both `iptables` modes |
| **Helper** | `crates/helper` | `cargo test -p helper` | Malformed requests, users without permission, injection attempts in every text field, Cloudflare and SSH simulated |
| **Lab** | `crates/lab` | `sudo -E PROXHAVEN_LAB=1 cargo test -p lab -- --test-threads=1` | Network namespaces simulating internet, VPS, host and container with real traffic: both paths, conflicting legacy rules, a connection drop during the switch, rollback and undo |
| **Container entry** | `crates/tools/tests/guest.rs` | `sudo -E cargo test -p tools --test guest -- --ignored` | A file worker inside real user and mount namespaces: no access to the server's files, refusal of privileged ones |
| **Interface** | `frontend/src/**/*.test.tsx` | `npm test --prefix frontend` | ESLint, then Vitest with jsdom: pages, charts, formatting, translations |
| **End to end** | `e2e/tests` | `e2e/run.sh` | Sign-in with and without TOTP, dashboard, machine page, power, consoles, network, switch |
| **Accessibility** | `e2e/tests/a11y.spec.ts` | `e2e/run.sh tests/a11y.spec.ts` | axe on every screen, in `pt-BR`, `en-US` and `es-MX`, at 1440 px and 390 px, plus no horizontal scrolling |
| **Packaging** | `packaging/test-*.sh` | run in CI | `proxhaven-setup`, guest tasks, helper and tools units, the built `.deb` |

> [!TIP]
> The lab tests need root and run one at a time, because the `proxhaven-rollback` systemd unit is shared by every simulated network.

## Continuous integration

Every push to `main` and every pull request runs [`ci.yml`](../.github/workflows/ci.yml):

| Job | Runs on | Steps |
|---|---|---|
| `rust` | `debian:trixie` | `cargo fmt --check`, `cargo clippy --locked --all-targets`, `cargo test --locked` |
| `dependencies` | Ubuntu | `cargo audit`, `cargo deny check` |
| `frontend` | Node 22 | `npm ci`, `npm audit --audit-level=high`, `npm test`, `npm run build` |
| `e2e` | Node 22, Chromium | `e2e/run.sh` |
| `lab` | Ubuntu, root | `cargo test -p lab` with real `iptables`, WireGuard and systemd, then the container entry test |
| `shell` | Ubuntu | `shellcheck` on every shell script |
| `package` | `debian:trixie` | Builds and tests the `.deb` (see below) |

## Building the package

The package is built by [`package.yml`](../.github/workflows/package.yml) in a `debian:trixie` container, the same base as Proxmox VE 9. To build it yourself on Debian 13:

```bash
npm ci --prefix frontend
npm run build --prefix frontend
cargo build --locked --release --bin proxhaven-web --bin proxhaven-helper --bin proxhaven-tools
cargo install --locked cargo-deb
cargo deb --no-build --locked -p web --output dist/
packaging/test-package.sh dist/*.deb
(cd dist && sha256sum *.deb > SHA256SUMS)
```

The interface must be built **before** the Rust binaries: `proxhaven-web` embeds `frontend/dist` at compile time.

## Releasing

1. Update the version in the workspace `Cargo.toml` and add a `## [X.Y.Z] - date` section to [`CHANGELOG.md`](../CHANGELOG.md), **in English**. That section becomes the release notes, on GitHub and in the window every installed panel shows.
2. Check it: `packaging/release-notes.sh vX.Y.Z`.
3. Commit, push to `main` and wait for CI. Then tag: `git tag vX.Y.Z && git push origin vX.Y.Z`.
4. [`release.yml`](../.github/workflows/release.yml) refuses a tag that differs from the version in `Cargo.toml` or has no notes, builds the package and publishes the release with the `.deb` and `SHA256SUMS`.

Installed panels offer the release within an hour. They skip drafts, pre-releases and tags that are not plain `vX.Y.Z`.

## Conventions

### Rust

- `unsafe` is forbidden in every crate. Clippy runs with `all = "deny"`.
- Format with `cargo fmt` (`rustfmt.toml` sets the width).
- Errors that reach the interface are stable codes (`ApiError`, `NetErrorCode`), never free text. Technical messages go in `detail`.
- Secrets are wrapped in a type that never prints its value, including in `Debug`.
- Shell executed by the helper is a fixed string in the binary. Values pass as validated variables, never concatenated into the script.

### Interface

- Every user-facing string is in `src/i18n/*.json`, in all three languages. A test fails if a key is missing from any of them.
- Numbers, dates and plurals go through the locale (`Intl`), never hand-formatted.
- Color is never the only signal; every chart has a table view; animations respect `prefers-reduced-motion`; touch targets are at least 44 px.
- No third-party requests at run time: fonts and icons are bundled.

### Commits

[Conventional Commits](https://www.conventionalcommits.org/) in English, imperative mood, with a scope when it helps:

```text
feat(api): expose recent node tasks and task logs
fix(frontend): keep text visible during entrance animations
docs: rewrite the documentation in English
```

---

<p align="center"><a href="api.md">← HTTP API</a> · <a href="README.md">Documentation index</a></p>
