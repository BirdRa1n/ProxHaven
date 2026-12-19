# Contributing to ProxHaven

Thank you for your interest in improving ProxHaven. This guide explains how to propose a change and what every change must pass.

## Before you start

- **Bugs:** open an [issue](https://github.com/BirdRa1n/ProxHaven/issues) with the version, what you did, what you expected and what happened. Logs help: `journalctl -u proxhaven-web -u proxhaven-helper`. Remove addresses and names you do not want to share.
- **Features:** open an issue first to discuss the idea. Check the [roadmap](README.md#-roadmap): larger areas are planned in deliveries, with a design document each.
- **Security issues:** never in public. Follow the [security policy](SECURITY.md).

## Making a change

1. Fork the repository and create a branch from `main`.
2. Set up your environment with the [development guide](docs/development.md).
3. Make the change, with tests.
4. Run the checks below.
5. Open a pull request that explains **what** changed and **why**, and how you tested it.

## Checks every change must pass

```bash
# Rust (Linux)
cargo fmt --check
cargo clippy --locked --all-targets
cargo test --locked

# Interface
npm test --prefix frontend
npm run build --prefix frontend

# End to end, including accessibility in 3 languages and 2 screen sizes
e2e/run.sh
```

CI also runs `cargo audit`, `cargo deny`, `npm audit`, `shellcheck`, the network lab tests and a package build.

## Guidelines

- **Least privilege.** Anything new that needs root goes through the helper as a new typed operation, with tests for malformed input, missing permission and injection in every text field. There is no generic "run a command" operation, and there will not be one.
- **Say what is real.** Do not show a state the system cannot confirm. A missing value is a gap, not a zero.
- **No `unsafe`.** It is forbidden in every crate.
- **Three languages.** Every string the user sees goes in `frontend/src/i18n/en.json`, `pt-BR.json` and `es.json`. If you cannot translate, add the English text to all three and say so in the pull request.
- **Accessible.** Keyboard reachable, visible focus, text contrast of at least 4.5:1, color never the only signal, 44 px touch targets, reduced motion respected. The axe tests enforce part of this.
- **No third-party requests at run time.** Fonts, icons and scripts are bundled.
- **Small, focused pull requests** are reviewed faster than large ones.

## Commit messages

[Conventional Commits](https://www.conventionalcommits.org/), in English and the imperative mood:

```text
feat(helper): rotate WireGuard keys with a timed rollback
fix(frontend): keep the time column on one line
docs: explain the two paths of a forwarded port
```

Common types: `feat`, `fix`, `docs`, `test`, `refactor`, `build`, `ci`, `chore`.

## License

By contributing, you agree that your contributions are licensed under the [MIT License](LICENSE).
