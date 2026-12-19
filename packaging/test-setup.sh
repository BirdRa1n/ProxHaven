#!/usr/bin/env bash
# Testa o proxhaven-setup com comandos do sistema simulados. Não precisa de root.
# As condições ficam entre aspas simples e só são avaliadas dentro de check.
# shellcheck disable=SC2016,SC2329
set -uo pipefail
cd "$(dirname "$0")" || exit 1
failures=0

new_case() {
  root=$(mktemp -d)
  mkdir "$root/bin" "$root/etc"
  cat >"$root/bin/id" <<<'echo 0'
  cat >"$root/bin/chown" <<<'exit 0'
  cat >"$root/bin/hostname" <<<'echo servidor'
  cat >"$root/bin/systemctl" <<<"echo \"\$*\" >>$root/systemctl"
  cat >"$root/bin/ss" <<<"cat $root/ocupadas 2>/dev/null; exit 0"
  cat >"$root/bin/ip" <<<"cat $root/enderecos"
  chmod +x "$root"/bin/*
  printf '%s\n' '2: vmbr0    inet 192.0.2.10/24 brd 192.0.2.255 scope global vmbr0' \
    '5: tailscale0    inet 100.64.0.7/32 scope global tailscale0' >"$root/enderecos"
}
setup() { PATH="$root/bin:$PATH" PROXHAVEN_ETC="$root/etc" PROXHAVEN_WAIT=0 bash ./proxhaven-setup "$@" >"$root/out" 2>&1; }
check() {
  if eval "$2"; then echo "ok   $1"; else
    echo "ERRO $1"; sed 's/^/     /' "$root/out"; failures=$((failures + 1))
  fi
}
config() { cat "$root/etc/config.toml" 2>/dev/null; }

new_case; setup <<<''
check 'Enter aceita o endereço do Tailscale' '[[ $(config) == "listen = \"100.64.0.7:8787\"" ]]'
check 'inicia os serviços' 'grep -q "^enable proxhaven-network-restore proxhaven-helper proxhaven-tools proxhaven-web$" "$root/systemctl" && grep -q "^restart proxhaven-helper proxhaven-tools proxhaven-web$" "$root/systemctl"'

new_case; setup <<<'1'
check 'escolhe pelo número' '[[ $(config) == *192.0.2.10:8787* ]]'

new_case; setup <<<$'0.0.0.0\nn'
check 'todas as interfaces exige confirmação' '[[ -z $(config) && ! -e "$root/systemctl" ]]'
new_case; setup <<<$'0.0.0.0\ns'
check 'confirmado, escuta em todas' '[[ $(config) == *0.0.0.0:8787* ]]'
new_case; setup --listen 0.0.0.0:8787 </dev/null
check 'sem terminal, não abre para todos' '[[ -z $(config) ]]'

new_case; setup --listen 192.0.2.10:9000 </dev/null
check 'aceita o endereço pela linha de comando' '[[ $(config) == *192.0.2.10:9000* ]]'

new_case; for bad in 'abc' '192.0.2.10:99999' '300.1.1.1:8787' '192.0.2.10:8787"x'; do setup --listen "$bad" </dev/null; done
check 'recusa endereços inválidos' '[[ -z $(config) ]]'

new_case; echo 'LISTEN 0 128 192.0.2.10:8787 0.0.0.0:*' >"$root/ocupadas"; setup --listen 192.0.2.10:8787 </dev/null
check 'recusa porta em uso' '[[ -z $(config) ]]'

new_case
printf 'listen = "192.0.2.10:8787"\n# meu certificado\ntls_cert = "/a.pem"\ntls_key = "/b.pem"\n' >"$root/etc/config.toml"
setup --listen 100.64.0.7:8787 </dev/null
check 'preserva as outras opções' '[[ $(config) == *100.64.0.7:8787* && $(config) != *192.0.2.10* && $(config) == *"# meu certificado"* && $(config) == *tls_key* ]]'

own='LISTEN 0 128 0.0.0.0:8787 0.0.0.0:* users:(("proxhaven-web",pid=10,fd=9))'
new_case; echo 'listen = "0.0.0.0:8787"' >"$root/etc/config.toml"; echo "$own" >"$root/ocupadas"
setup --listen 100.64.0.7:8787 </dev/null
check 'troca o endereço na mesma porta com o painel ligado' '[[ $(config) == *100.64.0.7:8787* ]]'

new_case; printf '%s\n' '2: eno1 inet 203.0.113.9/24 scope global eno1' '3: vmbr0 inet 192.168.1.10/24 scope global vmbr0' >"$root/enderecos"
setup <<<''
check 'prefere um endereço privado' '[[ $(config) == *192.168.1.10:8787* ]]'
new_case; echo '2: eno1 inet 203.0.113.9/24 scope global eno1' >"$root/enderecos"; setup <<<''
check 'nunca sugere um endereço público' '[[ $(config) == *127.0.0.1:8787* ]]'

exit "$((failures > 0))"
