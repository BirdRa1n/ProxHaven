#!/usr/bin/env bash
# Escreve as notas de uma versão: a seção dela no CHANGELOG.md, que é em inglês.
# Recusa uma tag diferente da versão do código, para o pacote nunca sair com o número errado.
set -euo pipefail
cd "${RELEASE_DIR:-$(dirname "$0")/..}"
tag=${1:?uso: release-notes.sh vVERSÃO}
version=$(sed -n '/^\[workspace\.package\]/,/^\[/ s/^version = "\(.*\)"$/\1/p' Cargo.toml)
if [[ "$tag" != "v$version" ]]; then
  echo "a tag $tag não é a versão do código, $version" >&2
  exit 1
fi
notes=$(awk -v start="## [$version]" 'index($0, "## [") == 1 { on = index($0, start) == 1; next } on' CHANGELOG.md)
if ! grep -q '[^[:space:]]' <<<"$notes"; then
  echo "o CHANGELOG.md não tem notas da versão $version" >&2
  exit 1
fi
# Sem as linhas em branco do começo.
sed '/[^[:space:]]/,$!d' <<<"$notes"
