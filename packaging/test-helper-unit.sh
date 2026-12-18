#!/usr/bin/env bash
# Confere a unidade do helper: o que a área de rede exige e o que não pode ser aberto.
# Com o systemd-analyze disponível, valida também a sintaxe. Não precisa de root.
set -euo pipefail
unit=${1:-$(dirname "$0")/proxhaven-helper.service}
failures=0

has() {
  grep -qxF -- "$1" "$unit" || { echo "falta: $1" >&2; failures=$((failures + 1)); }
}
lacks() {
  if grep -qE -- "$1" "$unit"; then echo "não deveria ter: $1" >&2; failures=$((failures + 1)); fi
}

has 'User=root'
has 'CapabilityBoundingSet=CAP_NET_ADMIN CAP_NET_RAW'
has 'StateDirectory=proxhaven-helper'
has 'StateDirectoryMode=0700'
has 'RuntimeDirectory=proxhaven proxhaven-helper'
has 'RuntimeDirectoryPreserve=yes'
has 'ExecStartPre=/usr/bin/chmod 0700 /run/proxhaven-helper'
has 'Environment=PROXHAVEN_STATE_DIR=/var/lib/proxhaven-helper'
has 'Environment=PROXHAVEN_RUN_DIR=/run/proxhaven-helper'
has 'Environment=PROXHAVEN_PVE_DIR=/etc/pve'
has 'Environment=PROXHAVEN_SSH=/usr/bin/ssh'
has 'ReadWritePaths=-/etc/wireguard -/etc/iptables -/etc/sysctl.d /proc/sys/net/ipv4/ip_forward -/run/xtables.lock'
has 'RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK'
has 'SystemCallFilter=@system-service'
for kept in NoNewPrivileges ProtectSystem=strict ProtectHome PrivateTmp PrivateDevices ProtectKernelTunables \
  ProtectKernelModules ProtectControlGroups RestrictNamespaces RestrictSUIDSGID MemoryDenyWriteExecute; do
  if [[ $kept == *=* ]]; then has "$kept"; else has "$kept=yes"; fi
done
# Nada de poderes gerais de root nem de escrita ampla.
lacks 'CAP_SYS_ADMIN|CAP_DAC_OVERRIDE|CAP_SYS_PTRACE|CAP_SYS_MODULE'
read -ra paths <<<"$(sed -n 's/^ReadWritePaths=//p' "$unit")"
for path in "${paths[@]}"; do
  case ${path#-} in
    / | /etc | /etc/ | /run | /run/ | /var | /var/ | /proc | /proc/sys | /usr*)
      echo "escrita ampla demais: $path" >&2
      failures=$((failures + 1))
      ;;
  esac
done
lacks '^ReadWritePaths=.*/opt/wg-proxy-manager'
lacks '^ReadWritePaths=.*/etc/pve'
# Uma linha "+" roda sem proteção: só o touch da trava do iptables pode usá-la.
[[ $(grep -c '^Exec[A-Za-z]*=+' "$unit") == 1 ]] || { echo "comando sem proteção inesperado" >&2; failures=$((failures + 1)); }

if command -v systemd-analyze >/dev/null; then
  # Os programas citados só existem no servidor; a sintaxe é o que importa aqui.
  out=$(systemd-analyze verify "$unit" 2>&1 || true)
  if grep -v -e 'is not executable' -e 'No such file' <<<"$out" | grep -q .; then
    echo "$out" >&2
    failures=$((failures + 1))
  fi
else
  echo "systemd-analyze ausente: só as verificações de texto rodaram" >&2
fi

((failures == 0)) || exit 1
echo "unidade do helper conferida"
