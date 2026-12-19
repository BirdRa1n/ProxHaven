#!/usr/bin/env bash
# Confere as notas e as recusas do release-notes.sh, com um projeto de mentira.
set -euo pipefail
script=$(cd "$(dirname "$0")" && pwd)/release-notes.sh
export RELEASE_DIR
RELEASE_DIR=$(mktemp -d)
trap 'rm -rf "$RELEASE_DIR"' EXIT
cd "$RELEASE_DIR"
printf '[workspace]\n\n[workspace.package]\nversion = "1.2.3"\n\n[workspace.dependencies]\nversion = "9.9.9"\n' >Cargo.toml
printf '# Changelog\n\n## [Unreleased]\n\n- Later\n\n## [1.2.3] - 2030-01-01\n\n### Added\n\n- This\n\n## [1.2.2]\n\n- Before\n' >CHANGELOG.md
[[ $("$script" v1.2.3) == $'### Added\n\n- This' ]]
if "$script" v1.2.2 2>/dev/null; then echo "aceitou outra versão" >&2; exit 1; fi
printf '# Changelog\n\n## [1.2.3]\n\n## [1.2.2]\n\n- Before\n' >CHANGELOG.md
if "$script" v1.2.3 2>/dev/null; then echo "aceitou uma versão sem notas" >&2; exit 1; fi
echo "notas de versão conferidas"
