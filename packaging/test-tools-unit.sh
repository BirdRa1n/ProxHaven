#!/usr/bin/env bash
# Confere as unidades do proxhaven-tools: o que elas exigem e as proteções que quebrariam o serviço.
# Com o systemd-analyze disponível, valida também a sintaxe. Não precisa de root.
set -euo pipefail
dir=${1:-$(dirname "$0")}
failures=0
fail() { echo "$*" >&2; failures=$((failures + 1)); }
has() { grep -qxF -- "$2" "$dir/$1" || fail "$1: falta $2"; }
lacks() { if grep -qE -- "$2" "$dir/$1"; then fail "$1: não deveria ter $2"; fi; }

unit=proxhaven-tools.service
for line in User=root Group=proxhaven UMask=0022 RuntimeDirectory=proxhaven-tools RuntimeDirectoryMode=0750 \
  StateDirectory=proxhaven-tools StateDirectoryMode=0700; do
  has "$unit" "$line"
done
# Um espaço de montagem próprio esconderia o disco real, e os outros impedem a entrada nos containers.
lacks "$unit" '^(Protect|Private|ReadOnly|ReadWrite|Inaccessible|NoNewPrivileges|RestrictNamespaces|LockPersonality|SystemCall|CapabilityBoundingSet)'

unit=proxhaven-network-restore.service
has "$unit" 'ConditionPathExists=/var/lib/proxhaven-tools/network/pending.json'
grep -q '^Before=.*networking.service' "$dir/$unit" || fail "$unit: precisa rodar antes da rede"

if command -v systemd-analyze >/dev/null; then
  out=$(systemd-analyze verify "$dir"/proxhaven-{tools,network-restore}.service 2>&1 || true)
  # Os programas citados só existem depois de instalar o pacote.
  if grep -v -e 'is not executable' -e 'No such file' <<<"$out" | grep -q .; then fail "$out"; fi
else
  echo "systemd-analyze ausente: só as verificações de texto rodaram" >&2
fi

((failures == 0)) || exit 1
echo "unidades do proxhaven-tools conferidas"
