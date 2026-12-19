#!/usr/bin/env bash
# Inicia o Proxmox simulado, os dois serviços root e o painel com dados temporários e roda os cenários.
# Usa o Chromium do Playwright; com E2E_CHANNEL=chrome, usa o Chrome instalado.
set -euo pipefail
cd "$(dirname "$0")/.."

# No macOS, a pasta temporária fica atrás de um atalho.
work=$(cd "$(mktemp -d)" && pwd -P)
pids=()
cleanup() {
  status=$?
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  if [ "$status" -ne 0 ]; then tail -n 20 "$work"/*.log || true; fi
  chmod -R u+w "$work"
  rm -rf "$work"
}
trap cleanup EXIT

free_port() { node -e 'const s=require("net").createServer().listen(0,"127.0.0.1",()=>{console.log(s.address().port);s.close()})'; }
wait_for() {
  for _ in $(seq 100); do
    if "$@" >/dev/null 2>&1; then return; fi
    sleep 0.1
  done
  echo "não iniciou: $*" >&2
  return 1
}

npm run build --prefix frontend >/dev/null
cargo build --quiet --bins
bin=target/debug

pve=$(free_port)
"$bin/pve-mock" "127.0.0.1:$pve" "$work/pve.pem" >"$work/pve.log" 2>&1 &
pids+=($!)
wait_for test -s "$work/pve.pem"

fixtures=crates/legacy/tests/fixtures
cat "$fixtures/schema_v2.sql" "$fixtures/data.sql" | sqlite3 "$work/legacy.db"
echo '-A PREROUTING -p tcp -m tcp --dport 443 -j DNAT --to-destination 192.0.2.99:443' >"$work/nat.txt"

PROXHAVEN_USER=$(id -u) PROXHAVEN_SOCKET="$work/helper.sock" PROXHAVEN_PVE_URL="https://127.0.0.1:$pve" \
  PROXHAVEN_PVE_CERT="$work/pve.pem" PROXHAVEN_LEGACY_DB="$work/legacy.db" PROXHAVEN_NAT_COMMAND="/bin/cat $work/nat.txt" \
  "$bin/proxhaven-helper" >"$work/helper.log" 2>&1 &
pids+=($!)
wait_for test -S "$work/helper.sock"

# Só os arquivos funcionam de verdade aqui; Docker, rede do servidor e versões novas são respondidos pelo navegador.
# A pasta de fora não aceita escrita para a lixeira ficar dentro dela, e não no disco desta máquina.
mkdir -p "$work/files/area"
chmod 555 "$work/files"
PROXHAVEN_USER=$(id -u) PROXHAVEN_SOCKET="$work/tools.sock" PROXHAVEN_PVE_URL="https://127.0.0.1:$pve" \
  PROXHAVEN_PVE_CERT="$work/pve.pem" PROXHAVEN_RELEASES_URL="http://127.0.0.1:9/" "$bin/proxhaven-tools" >"$work/tools.log" 2>&1 &
pids+=($!)
wait_for test -S "$work/tools.sock"

web=$(free_port)
cat >"$work/config.toml" <<CONFIG
listen = "127.0.0.1:$web"
pve_url = "https://127.0.0.1:$pve"
helper_socket = "$work/helper.sock"
tools_socket = "$work/tools.sock"
data_dir = "$work/data"
CONFIG
mkdir "$work/data"
PROXHAVEN_CONFIG="$work/config.toml" "$bin/proxhaven-web" >"$work/web.log" 2>&1 &
pids+=($!)
wait_for curl -ksf "https://127.0.0.1:$web/"

export PROXHAVEN_E2E_AREA="$work/files/area"
export PROXHAVEN_URL="https://127.0.0.1:$web"
cd e2e
npx playwright test "$@"
