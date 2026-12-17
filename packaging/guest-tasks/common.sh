# shellcheck shell=bash
# Roda dentro do container, antes de wireguard.sh ou cloudflared.sh. Só define funções.

run() { # <tarefa>
  umask 022
  export DEBIAN_FRONTEND=noninteractive
  if [ ! -d /run/systemd/system ]; then
    echo 'O container não usa systemd.'
    return 11
  fi
  "$1"
}

# Nome livre ao lado do arquivo, para guardar uma cópia: <arquivo>.pxh-<data>[-n]
spare() {
  local base name n=1
  base="$1.pxh-$(date +%Y%m%d-%H%M%S)"
  name=$base
  while [ -e "$name" ] || [ -L "$name" ]; do
    n=$((n + 1))
    name=$base-$n
  done
  printf '%s\n' "$name"
}

# Só para o root. Não segue links: uma unidade mascarada aponta para /dev/null.
restrict() { [ -L "$1" ] || chmod 600 "$1"; }

packages() {
  echo "Instalando: $*"
  # Um repositório de terceiros com defeito não impede a instalação; se fizer falta, o install falha.
  apt-get -qq -o Acquire::Retries=2 -o Acquire::http::Timeout=30 -o DPkg::Lock::Timeout=120 update ||
    echo 'Aviso: a lista de pacotes não foi totalmente atualizada.'
  apt-get -qq -y --no-install-recommends -o Acquire::Retries=2 -o Acquire::http::Timeout=30 \
    -o DPkg::Lock::Timeout=120 -o Dpkg::Options::=--force-confold install "$@" || {
    echo 'Não foi possível instalar os pacotes.'
    return 1
  }
  hash -r
}
