#!/usr/bin/env bash
# Testa as tarefas dentro de containers com pct, systemctl e apt-get simulados. Não precisa de root.
# O "container" é a pasta $root/ct: o pct falso troca os caminhos do script recebido por caminhos dela.
# As condições de check ficam entre aspas simples e só são avaliadas lá dentro.
# shellcheck disable=SC2016,SC2034,SC2317,SC2329
set -uo pipefail
cd "$(dirname "$0")" || exit 1
failures=0

id=0b5e7c1a-1111-4222-8333-444455556666
key=aGVsbG8gd29ybGQgaGVsbG8gd29ybGQgaGVsbG8gd28=
key2=b3V0cmEgY2hhdmUgb3V0cmEgY2hhdmUgb3V0cmEgY2g=
peer=cGVlciBwZWVyIHBlZXIgcGVlciBwZWVyIHBlZXIgcGU=
tunnel=11111111-2222-4333-8444-555555555555
tunnel2=99999999-2222-4333-8444-555555555555
token_for() { printf '{"a":"conta","t":"%s","s":"%s"}' "$1" "${2:-segredo-ficticio}" | base64 | tr -d '\n'; }
token=$(token_for "$tunnel")
token2=$(token_for "$tunnel2")

fake() { { echo '#!/bin/bash'; echo "root='$root'"; echo 'echo "${0##*/} $*" >>"$root/commands"'; cat; } >"$1"; chmod +x "$1"; }

new_case() {
  root=$(mktemp -d)
  ct=$root/ct
  dir=$root/tasks/$id
  units=$ct/etc/systemd/system
  mkdir -p "$root/bin" "$root/ctbin" "$root/state" "$units" "$ct/run/systemd/system" "$ct/etc/apt/sources.list.d" "$ct/usr/share"
  mkdir -p "$dir" && chmod 700 "$dir"
  echo 'status: running' >"$root/status"
  printf 'PRETTY_NAME="Debian"\nID=debian\n' >"$ct/etc/os-release"
  : >"$root/commands"

  fake "$root/bin/pct" <<'FAKE'
case "$1 ${4-}" in
  'status ') cat "$root/status" 2>/dev/null || { echo 'Configuration file does not exist' >&2; exit 2; } ;;
  'exec bash')
    ls "$root"/tasks/*/params >"$root/params-during" 2>/dev/null
    [ ! -e "$root/hang" ] || exec sleep 30
    cat >"$root/payload"
    sed -e "s#/etc/#$root/ct/etc/#g" -e "s#/run/systemd#$root/ct/run/systemd#g" \
      -e "s#/usr/share/#$root/ct/usr/share/#g" "$root/payload" |
      PATH="$root/ctbin:/usr/bin:/bin:/usr/sbin:/sbin" /bin/bash -s ;;
  *) [ "$1" = exec ] && cat "$root/ct/etc/os-release" ;;
esac
FAKE
  # Estado: <unidade>.on e <unidade>.active; wg0 é a interface; *.fail faz o início falhar.
  fake "$root/ctbin/systemctl" <<'FAKE'
action=$1; shift
now=; unit=nenhuma
for a; do case $a in --now) now=1 ;; -*) ;; *) unit=${a%.service} ;; esac; done
s=$root/state; conf=$root/ct/etc/wireguard/wg0.conf; file=$root/ct/etc/systemd/system/cloudflared.service
stop() {
  rm -f "${s:?}/${unit:?}.active"
  if [ "$unit" = wg-quick@wg0 ] && [ -e "$s/wg0" ]; then
    ! grep -q SaveConfig "$s/wg0" || cp "$s/wg0" "$conf"
    rm "${s:?}/wg0"
  fi
}
refuses() { [ -e "$s/$unit.fail" ] && grep -q "$(cat "$s/$unit.fail")" "$1"; }
start() {
  [ ! -e "$s/$unit.active" ] || return 0
  case $unit in
    wg-quick@wg0)
      if [ -e "$s/wg0" ] || [ ! -e "$conf" ] || refuses "$conf"; then return 1; fi
      cp "$conf" "$s/wg0" ;;
    cloudflared) if [ ! -e "$file" ] || refuses "$file"; then return 1; fi ;;
  esac
  touch "$s/$unit.active"
}
case $action in
  cat) [ "$unit" = cloudflared ] && cat "$file" "$file".d/*.conf 2>/dev/null; [ -e "$file" ] ;;
  is-active) [ -e "$s/$unit.active" ] ;;
  is-enabled) [ -e "$s/$unit.on" ] ;;
  enable) touch "$s/$unit.on"; [ -z "$now" ] || start ;;
  disable) rm -f "${s:?}/${unit:?}.on"; [ -z "$now" ] || stop ;;
  start) start ;;
  stop) stop ;;
  restart) stop; start ;;
esac
FAKE
  fake "$root/ctbin/ip" <<'FAKE'
case "$1 $2" in 'link show') [ -e "$root/state/wg0" ] ;; 'link delete') rm "${root:?}/state/wg0" ;; esac
FAKE
  fake "$root/ctbin/apt-get" <<'FAKE'
[ ! -e "$root/apt-fails" ] || { echo 'E: sem rede'; exit 100; }
# Se o script deixasse a entrada aberta, o apt consumiria o resto dele.
cat >/dev/null
case " $* " in *' install '*)
  for p; do case $p in
    wireguard-tools) printf '#!/bin/bash\nmv "%s/state/wg0" "%s/state/wg0-old"\n' "$root" "$root" >"$root/ctbin/wg-quick"; chmod +x "$root/ctbin/wg-quick" ;;
    cloudflared) printf '#!/bin/bash\necho "   --token-file value"\n' >"$root/ctbin/cloudflared"; chmod +x "$root/ctbin/cloudflared" ;;
  esac; done ;;
esac
FAKE
  fake "$root/ctbin/curl" <<'FAKE'
while [ $# -gt 0 ]; do [ "$1" != -o ] || printf 'chave' >"$2"; shift; done
FAKE
}

params() { printf '%s\n' "$@" >"$dir/params"; chmod 600 "$dir/params"; }
execute() {
  PATH="$root/bin:$PATH" PROXHAVEN_TASKS="$root/tasks" PROXHAVEN_GUEST_SCRIPTS="$PWD/guest-tasks" \
    bash guest-tasks/proxhaven-guest-task "$@" >"$root/out" 2>&1
}
task() { params "$@"; execute "$id"; }
result() { cat "$dir/result" 2>/dev/null; }
mode() { find "$1" -prune -exec ls -ld {} + | cut -c1-10; }
count() { find "$1" -maxdepth 1 -name "$2" 2>/dev/null | wc -l | tr -d ' '; }
files() { find "$dir" -mindepth 1 -exec basename {} \; | sort | tr '\n' ' '; }
used() { grep -q "$1" "$root/commands"; }
leaked() { grep -rqF -e "$key" -e "$key2" -e "$token" -e "$token2" "$root/commands" "$root/out" "$dir"; }
check() {
  if eval "$2"; then echo "ok   $1"; else
    echo "ERRO $1"; cat "$root/out" "$dir/log" 2>/dev/null | sed 's/^/     /'; failures=$((failures + 1))
  fi
}
# Toda tarefa termina assim, dê certo ou não.
check_clean() { check "$1: sem params, segredos ou sobras" '! leaked && [[ $(files) == "log result " ]]'; }

wg() { task TASK=install_wireguard VMID=101 "WG_PRIVATE_KEY=${1:-$key}" WG_ADDRESS=198.51.100.2/24 "WG_PEER_KEY=$peer" WG_ENDPOINT=vps.example.com:51820 WG_ALLOWED=198.51.100.1/32,192.0.2.0/24; }
wg_remove() { task TASK=remove_wireguard VMID=101; }
cf() { task TASK=install_cloudflared VMID=101 "CF_TOKEN=$1" "CF_TUNNEL=$2" "CF_REPLACE=${3:-0}"; }
cf_remove() { task TASK=remove_cloudflared VMID=101; }

# ── Sintaxe ──
root=$(mktemp -d); dir=$root
scripts=(guest-tasks/proxhaven-guest-task guest-tasks/*.sh test-guest-tasks.sh)
check 'bash -n sem erros' 'for f in "${scripts[@]}"; do bash -n "$f" >>"$root/out" 2>&1 || broken=1; done; [[ -z ${broken-} ]]'
if command -v shellcheck >/dev/null; then
  # Sem locale UTF-8, o shellcheck para nos acentos dos comentários.
  check 'shellcheck sem avisos' 'LC_ALL=C.UTF-8 shellcheck "${scripts[@]}" >"$root/out" 2>&1'
else
  echo '--   shellcheck não está instalado: verificação pulada'
fi

# ── Executor ──
new_case; params TASK=remove_wireguard VMID=101
for bad in '' ../x "$id/../$id" "$id;id" "${id%6}G"; do execute "$bad" && echo aceito >>"$root/accepted"; done
check 'recusa identificador inválido' '[[ ! -e $root/accepted && ! -s $root/commands && -e $dir/params ]]'

refused() { # <nome> <linhas de params...>
  local name=$1; shift
  new_case; task "$@"
  check "recusa $name" '[[ $(result) == "failed failed" && ! -s $root/commands && ! -e $dir/params ]]'
}
refused 'arquivo vazio' ''
refused 'tarefa desconhecida' TASK=shell VMID=101
refused 'vmid inválido' TASK=remove_wireguard 'VMID=101 --x'
refused 'vmid começando com zero' TASK=remove_wireguard VMID=0101
refused 'chave desconhecida' TASK=remove_wireguard VMID=101 PATH=/tmp
refused 'chave repetida' TASK=remove_wireguard VMID=101 VMID=102
refused 'chave de outra tarefa' TASK=remove_wireguard VMID=101 "CF_TOKEN=$token"
refused 'parâmetro ausente' TASK=install_cloudflared VMID=101 "CF_TUNNEL=$tunnel"
refused 'token com aspas' TASK=install_cloudflared VMID=101 "CF_TOKEN=$token'" "CF_TUNNEL=$tunnel"
refused 'CF_REPLACE inválido' TASK=install_cloudflared VMID=101 "CF_TOKEN=$token" "CF_TUNNEL=$tunnel" CF_REPLACE=sim

wg_with() { # <nome> <chave> <valor>: install_wireguard com um valor trocado
  local line lines=()
  for line in "WG_PRIVATE_KEY=$key" WG_ADDRESS=198.51.100.2/24 "WG_PEER_KEY=$peer" WG_ENDPOINT=203.0.113.5:51820 WG_ALLOWED=198.51.100.1/32; do
    [[ ${line%%=*} != "$2" ]] || line="$2=$3"
    lines+=("$line")
  done
  refused "$1" TASK=install_wireguard VMID=101 "${lines[@]}"
}
wg_with 'chave curta' WG_PRIVATE_KEY abc=
wg_with 'endereço sem máscara' WG_ADDRESS 198.51.100.2
wg_with 'endereço impossível' WG_ADDRESS 198.51.100.256/24
wg_with 'máscara impossível' WG_ADDRESS 198.51.100.2/33
wg_with 'destino sem porta' WG_ENDPOINT vps.example.com
wg_with 'porta impossível' WG_ENDPOINT vps.example.com:70000
wg_with 'nome com comando' WG_ENDPOINT '$(id):51820'
wg_with 'IP impossível no destino' WG_ENDPOINT 203.0.113.999:51820
wg_with 'lista com item vazio' WG_ALLOWED 198.51.100.1/32,,192.0.2.0/24
wg_with 'lista terminada em vírgula' WG_ALLOWED 198.51.100.1/32,

new_case; params TASK=remove_wireguard "VMID=\$(touch $root/executado)" "touch $root/executado"; execute "$id"
check 'não executa o conteúdo de params' '[[ ! -e $root/executado && $(result) == "failed failed" ]]'

new_case; echo 'status: stopped' >"$root/status"; wg
check 'container desligado' '[[ $(result) == "failed guest_stopped" ]] && ! used "pct exec"'
check_clean 'container desligado'
new_case; mv "$root/status" "$root/sem-status"; wg
check 'vmid que não é container' '[[ $(result) == "failed guest_unsupported" ]]'
new_case; printf 'ID=alpine\nPRETTY_NAME="debian"\n' >"$ct/etc/os-release"; wg
check 'outro sistema' '[[ $(result) == "failed guest_unsupported" && ! -e $root/payload ]]'
new_case; printf 'ID="ubuntu"\n' >"$ct/etc/os-release"; wg
check 'Ubuntu com aspas é aceito' '[[ $(result) == ok ]]'
new_case; rmdir "$ct/run/systemd/system"; wg
check 'container sem systemd' '[[ $(result) == "failed guest_unsupported" ]]'

new_case; touch "$root/hang"; params TASK=remove_wireguard VMID=101
PATH="$root/bin:$PATH" PROXHAVEN_TASKS="$root/tasks" PROXHAVEN_GUEST_SCRIPTS="$PWD/guest-tasks" \
  bash guest-tasks/proxhaven-guest-task "$id" >"$root/out" 2>&1 &
pid=$!
for _ in $(seq 50); do [[ ! -e $root/params-during ]] || break; sleep 0.1; done
SECONDS=0; kill -TERM "$pid"; wait "$pid"
check 'interrompido, termina logo e registra a falha' '((SECONDS < 5)) && [[ $(result) == "failed failed" ]]'
check_clean 'interrompido'
check 'params some antes de o container ser usado' '[[ -e $root/params-during && ! -s $root/params-during ]]'

new_case; params TASK=remove_wireguard VMID=101; execute --cleanup "$id"
check 'limpeza depois de morte forçada' '[[ ! -e $dir/params && $(result) == "failed failed" ]]'
new_case; echo ok >"$dir/result"; execute --cleanup "$id"
check 'limpeza preserva o resultado' '[[ $(result) == ok && $(files) == "result " ]]'

# ── WireGuard ──
conf() { cat "$ct/etc/wireguard/wg0.conf" 2>/dev/null; }
new_case; wg
check 'instala o WireGuard' '[[ $(result) == ok && -e $root/state/wg-quick@wg0.active && -e $root/state/wg-quick@wg0.on ]]'
check 'configuração completa' '[[ $(conf) == *"PrivateKey = $key"* && $(conf) == *"Address = 198.51.100.2/24"* && $(conf) == *"PublicKey = $peer"* && $(conf) == *"Endpoint = vps.example.com:51820"* && $(conf) == *"AllowedIPs = 198.51.100.1/32, 192.0.2.0/24"* && $(conf) == *PersistentKeepalive* ]]'
check 'configuração só do root' '[[ $(mode "$ct/etc/wireguard/wg0.conf") == -rw------- ]]'
check 'script e segredos pelo stdin' 'grep -q "^pct exec 101 -- bash -s$" "$root/commands" && grep -qF "$key" "$root/payload"'
check_clean 'instalar WireGuard'
check 'log e result só do root' '[[ $(mode "$dir/log")$(mode "$dir/result") == -rw--------rw------- ]]'
before=$(conf); : >"$root/commands"; wg
check 'repetir não muda nem reinicia' '[[ $(result) == ok && $(conf) == "$before" && $(count "$ct/etc/wireguard" "*") == 2 ]] && ! used "systemctl re*start" && ! used apt-get'
wg "$key2"
check 'outra configuração: guarda a anterior e aplica' '[[ $(result) == ok && $(conf) == *"$key2"* && $(count "$ct/etc/wireguard" "wg0.conf.pxh-*") == 1 ]] && grep -qF "$key" "$ct"/etc/wireguard/wg0.conf.pxh-* && grep -qF "$key2" "$root/state/wg0"'
check_clean 'trocar a configuração'

new_case; mkdir "$ct/etc/wireguard"; printf 'antiga\nSaveConfig = true\n' >"$ct/etc/wireguard/wg0.conf"
cp "$ct/etc/wireguard/wg0.conf" "$root/state/wg0"; touch "$root/state/wg-quick@wg0.active"; wg
check 'SaveConfig da anterior não desfaz a nova' '[[ $(result) == ok && $(conf) == *"$key"* ]]'
new_case; mkdir "$ct/etc/wireguard"; echo antiga >"$ct/etc/wireguard/wg0.conf"; echo antiga >"$root/state/wg0"; wg
check 'wg0 ligado à mão é assumido' '[[ $(result) == ok ]] && grep -qF "$key" "$root/state/wg0"'

new_case; mkdir "$ct/etc/wireguard"; echo antiga >"$ct/etc/wireguard/wg0.conf"; echo antiga >"$root/state/wg0"
touch "$root/state/wg-quick@wg0.active" "$root/state/wg-quick@wg0.on"; echo ProxHaven >"$root/state/wg-quick@wg0.fail"; wg
check 'se a nova não sobe, a anterior volta' '[[ $(result) == "failed failed" && $(conf) == antiga && $(cat "$root/state/wg0") == antiga && -e $root/state/wg-quick@wg0.on ]]'
new_case; echo ProxHaven >"$root/state/wg-quick@wg0.fail"; wg
check 'primeira instalação que falha não deixa nada ligado' '[[ $(result) == "failed failed" && -z $(conf) && ! -e $root/state/wg-quick@wg0.on ]]'
new_case; touch "$root/apt-fails"; wg
check 'sem rede para instalar' '[[ $(result) == "failed failed" ]] && grep -q "sem rede" "$dir/log"'
check_clean 'falha do apt'

new_case; wg; wg_remove
check 'remove: desliga e renomeia' '[[ $(result) == ok && -z $(conf) && ! -e $root/state/wg0 && ! -e $root/state/wg-quick@wg0.on ]] && grep -qF "$key" "$ct"/etc/wireguard/wg0.conf.pxh-*'
wg_remove
check 'repetir a remoção' '[[ $(result) == ok && $(count "$ct/etc/wireguard" "wg0.conf.pxh-*") == 1 ]]'
wg
check 'instala de novo depois de remover' '[[ $(result) == ok && $(conf) == *"$key"* ]]'

# ── cloudflared ──
unit() { cat "$units/cloudflared.service" 2>/dev/null; }
stored() { cat "$ct/etc/cloudflared/token" 2>/dev/null; }
legacy() { # <ExecStart>: um serviço que já existia, ligado
  printf '[Service]\nExecStart=%s\n' "$1" >"$units/cloudflared.service"
  touch "$root/state/cloudflared.active" "$root/state/cloudflared.on"
}

new_case; cf "$token" "$tunnel"
check 'instala o cloudflared' '[[ $(result) == ok && -e $root/state/cloudflared.active && -e $root/state/cloudflared.on ]]'
check 'token em arquivo só do root, fora do serviço' '[[ $(stored) == "$token" && $(mode "$ct/etc/cloudflared/token") == -rw------- && $(unit) == *"--token-file"* && $(unit) != *"$token"* ]]'
check 'repositório oficial com chave própria' 'grep -q "^deb \[signed-by=.*/keyrings/cloudflare-main.gpg\] https://pkg.cloudflare.com/cloudflared any main$" "$ct/etc/apt/sources.list.d/cloudflared.list"'
check 'o apt consegue ler a chave e a lista' '[[ $(mode "$ct/usr/share/keyrings/cloudflare-main.gpg") == -rw-r--r-- && $(mode "$ct/etc/apt/sources.list.d/cloudflared.list") == -rw-r--r-- ]]'
check_clean 'instalar cloudflared'
: >"$root/commands"; cf "$token" "$tunnel"
check 'repetir não reinicia' '[[ $(result) == ok ]] && ! used "systemctl re*start" && ! used apt-get && [[ $(count "$units" "*") == 2 && $(count "$ct/etc/cloudflared" "*") == 2 ]]'
renewed=$(token_for "$tunnel" renovado); cf "$renewed" "$tunnel"
check 'token renovado do mesmo túnel' '[[ $(result) == ok && $(stored) == "$renewed" && $(count "$ct/etc/cloudflared" "*") == 2 ]] && used "systemctl restart"'
cf "$token2" "$tunnel2"
check 'outro túnel: recusa e não muda nada' '[[ $(result) == "failed other_tunnel" && $(stored) == "$renewed" && -e $root/state/cloudflared.active ]]'
check_clean 'outro túnel'
cf "$token2" "$tunnel2" 1
check 'outro túnel com CF_REPLACE=1' '[[ $(result) == ok && $(stored) == "$token2" ]]'

new_case; cf "$token2" "$tunnel"
check 'token de um túnel diferente do pedido' '[[ $(result) == "failed failed" && -z $(stored) ]]'

new_case; legacy "/usr/bin/cloudflared tunnel run --token $token2"; cf "$token" "$tunnel"
check 'reconhece outro túnel na linha de comando' '[[ $(result) == "failed other_tunnel" ]]'
check_clean 'token antigo na linha de comando'
cf "$token" "$tunnel" 1
check 'troca guardando o serviço anterior só para o root' '[[ $(result) == ok && $(mode "$units"/cloudflared.service.pxh-*) == -rw------- ]] && grep -qF "$token2" "$units"/cloudflared.service.pxh-*'
new_case; legacy "/usr/bin/cloudflared tunnel run --token $token"; cf "$token" "$tunnel"
check 'mesmo túnel: tira o token da linha de comando' '[[ $(result) == ok && $(unit) != *"$token"* && $(stored) == "$token" ]]'
new_case; mkdir "$ct/etc/cloudflared"; printf 'tunnel: %s\n' "$tunnel2" >"$ct/etc/cloudflared/config.yml"
legacy "/usr/bin/cloudflared --config $ct/etc/cloudflared/config.yml tunnel run"; cf "$token" "$tunnel"
check 'reconhece outro túnel no config.yml' '[[ $(result) == "failed other_tunnel" ]]'
new_case; legacy '/opt/cloudflared-proprio'; cf "$token" "$tunnel"
check 'serviço que não dá para identificar conta como outro' '[[ $(result) == "failed other_tunnel" ]]'

new_case; legacy "/usr/bin/cloudflared tunnel run --token $token2"; mkdir "$units/cloudflared.service.d"
printf '[Service]\nEnvironment=TUNNEL_TOKEN=%s\n' "$token2" >"$units/cloudflared.service.d/x.conf"; cf "$token" "$tunnel" 1
check 'ajustes do serviço anterior saem junto' '[[ $(result) == ok && ! -e $units/cloudflared.service.d && $(count "$units" "cloudflared.service.d.pxh-*") == 1 ]]'

new_case; legacy "/usr/bin/cloudflared tunnel run --token $token2"; before=$(unit); echo ProxHaven >"$root/state/cloudflared.fail"; cf "$token" "$tunnel" 1
check 'se o novo não conecta, o anterior volta' '[[ $(result) == "failed failed" && $(unit) == "$before" && -z $(stored) && -e $root/state/cloudflared.active && -e $root/state/cloudflared.on ]]'
new_case; echo ProxHaven >"$root/state/cloudflared.fail"; cf "$token" "$tunnel"
check 'primeira instalação que não conecta não fica ligada' '[[ $(result) == "failed failed" && -z $(unit) && -z $(stored) && ! -e $root/state/cloudflared.on ]]'

for target in cloudflared.service token; do
  new_case; legacy '/usr/bin/cloudflared tunnel run --token-file /nada'; before=$(unit)
  mkdir "$ct/etc/cloudflared"; printf '%s' "$token2" >"$ct/etc/cloudflared/token"
  fake "$root/ctbin/mv" <<FAKE
case "\$1" in */$target) exit 1 ;; esac
exec /bin/mv "\$@"
FAKE
  cf "$token" "$tunnel" 1
  check "falha ao guardar $target não apaga o que existia" '[[ $(result) == "failed failed" && $(unit) == "$before" && $(stored) == "$token2" && -e $root/state/cloudflared.active ]]'
done

new_case; cf "$token" "$tunnel"; cf_remove
check 'remove o cloudflared' '[[ $(result) == ok && -z $(unit) && -z $(stored) && ! -e $root/state/cloudflared.active && ! -e $root/state/cloudflared.on ]]'
cf_remove
check 'repetir a remoção do cloudflared' '[[ $(result) == ok && $(count "$units" "cloudflared.service.pxh-*") == 1 ]]'
check_clean 'remover cloudflared'
cf "$token2" "$tunnel2"
check 'depois de remover, aceita outro túnel' '[[ $(result) == ok ]]'

# ── Pacote ──
root=$(mktemp -d); dir=$root; : >"$root/out"
check 'todos os arquivos estão no pacote' 'for f in proxhaven-guest-task@.service guest-tasks/*; do grep -qF "\"../../packaging/$f\"" ../crates/web/Cargo.toml || { echo "falta $f" >>"$root/out"; missing=1; }; done; [[ -z ${missing-} ]]'
check 'a unidade chama o executor e tem tempo limite' 'grep -q "^ExecStart=/usr/libexec/proxhaven-guest-task %i$" proxhaven-guest-task@.service && grep -q "^ExecStopPost=/usr/libexec/proxhaven-guest-task --cleanup %i$" proxhaven-guest-task@.service && grep -q "^TimeoutStartSec=" proxhaven-guest-task@.service'

exit "$((failures > 0))"
