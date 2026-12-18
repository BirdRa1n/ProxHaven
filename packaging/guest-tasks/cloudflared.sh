# shellcheck shell=bash
# Os valores CF_* vêm dos parâmetros, lidos pelo proxhaven-guest-task.
# shellcheck disable=SC2153
# cloudflared dentro do container. Usa common.sh. Só define funções.
#
# O token fica em /etc/cloudflared/token, só do root, e o serviço o lê com --token-file (cloudflared
# 2025.4.0 ou mais novo). É o mesmo lugar usado pelo "cloudflared service install" atual.

cf_service=cloudflared.service
cf_unit=/etc/systemd/system/cloudflared.service
cf_token=/etc/cloudflared/token
cf_title='Cloudflare Tunnel (ProxHaven)'

# O token é um JSON em base64; "t" é o túnel.
cf_token_tunnel() { printf '%s' "$1" | base64 -d 2>/dev/null | sed -n 's/.*"t" *: *"\([0-9a-f-]*\)".*/\1/p'; }

cf_pick() { printf '%s\n' "$cf_text" | sed -nE "$1"; }

# Tokens de um serviço: na linha de comando, em variável ou em arquivo.
cf_tokens() {
  local file
  cf_pick 's/.*(--token[= ]+|TUNNEL_TOKEN=)"?([A-Za-z0-9+/=]+).*/\2/p'
  cf_pick 's/.*(--token-file[= ]+|TUNNEL_TOKEN_FILE=)"?([^" ]+).*/\2/p' |
    while IFS= read -r file; do if [ -f "$file" ]; then cat "$file"; echo; fi; done
  cf_pick 's/^EnvironmentFile=-?(.+)$/\1/p' |
    while IFS= read -r file; do
      if [ -f "$file" ]; then sed -nE 's/^TUNNEL_TOKEN="?([A-Za-z0-9+/=]+).*/\1/p' "$file"; fi
    done
}

# Túneis do serviço instalado ($cf_text), um por linha e sem repetir. Vazio se não der para saber.
cf_tunnels() {
  local value file
  {
    cf_tokens | while IFS= read -r value; do cf_token_tunnel "$value"; done
    cf_pick 's/.*tunnel .*run +([0-9a-f]{8}-[0-9a-f-]{27}).*/\1/p'
    cf_pick 's/.*--config[= ]+"?([^" ]+).*/\1/p' |
      while IFS= read -r file; do
        if [ -f "$file" ]; then sed -nE 's/^tunnel: *"?([^" ]+).*/\1/p' "$file"; fi
      done
  } | sort -u
}

cf_supports_file() { command -v cloudflared >/dev/null && cloudflared tunnel run --help 2>&1 | grep -q -- --token-file; }

cf_package() {
  local keyring=/usr/share/keyrings/cloudflare-main.gpg
  if ! command -v curl >/dev/null || [ ! -e /etc/ssl/certs/ca-certificates.crt ]; then
    packages ca-certificates curl || return 1
  fi
  mkdir -p /usr/share/keyrings
  if ! curl -fsSL --proto '=https' --max-time 60 --retry 2 -o "$keyring.new" https://pkg.cloudflare.com/cloudflare-main.gpg; then
    echo 'Não foi possível baixar a chave do repositório do Cloudflare.'
    return 1
  fi
  mv -f "$keyring.new" "$keyring" || return 1
  # Duas entradas para o mesmo repositório, com chaves diferentes, quebrariam o apt inteiro.
  if ! grep -rqs 'pkg\.cloudflare\.com/cloudflared' /etc/apt/sources.list /etc/apt/sources.list.d/; then
    echo "deb [signed-by=$keyring] https://pkg.cloudflare.com/cloudflared any main" \
      >/etc/apt/sources.list.d/cloudflared.list || return 1
  fi
  packages cloudflared || return 1
  if ! cf_supports_file; then
    echo 'Esta versão do cloudflared é antiga demais: ela não lê o token de um arquivo.'
    return 1
  fi
}

cf_desired() {
  printf '%s\n' '[Unit]' "Description=$cf_title" 'After=network-online.target' 'Wants=network-online.target' '' \
    '[Service]' 'Type=notify' 'TimeoutStartSec=60' \
    "ExecStart=$(command -v cloudflared) --no-autoupdate tunnel run --token-file $cf_token" \
    'Restart=on-failure' 'RestartSec=5s' '' '[Install]' 'WantedBy=multi-user.target'
}

# Devolve o original ao lugar. Sem cópia prevista, não havia original: sai o arquivo novo. Com cópia
# prevista que não chegou a ser feita, o original ainda está no lugar e não é tocado.
cf_put_back() { # <cópia> <original>
  if [ -z "$1" ]; then
    rm -f "$2"
  elif [ -e "$1" ] || [ -L "$1" ]; then
    mv -f "$1" "$2"
  fi
}

# Desfaz uma troca que não deu certo. Usa as variáveis locais de install_cloudflared.
cf_restore() {
  systemctl stop "$cf_service" 2>/dev/null
  [ -n "$was_enabled" ] || systemctl disable "$cf_service"
  cf_put_back "$old_unit" "$cf_unit"
  cf_put_back "$old_token" "$cf_token"
  [ -z "$old_extra" ] || cf_put_back "$old_extra" "$cf_unit.d"
  rm -f "$cf_unit.pxh-new" "$cf_token.pxh-new"
  systemctl daemon-reload
  if [ -n "$was_active" ]; then
    echo 'O serviço anterior foi restaurado.'
    systemctl start "$cf_service" || echo 'Atenção: o serviço anterior também não ligou.'
  fi
}

# Guarda o que existe e põe os arquivos novos no lugar.
cf_swap() {
  if [ -n "$old_unit" ]; then mv "$cf_unit" "$old_unit" && restrict "$old_unit" || return 1; fi
  if [ -n "$old_token" ]; then mv "$cf_token" "$old_token" && restrict "$old_token" || return 1; fi
  if [ -n "$old_extra" ]; then mv "$cf_unit.d" "$old_extra" || return 1; fi
  mv "$cf_token.pxh-new" "$cf_token" && mv "$cf_unit.pxh-new" "$cf_unit" && systemctl daemon-reload
}

install_cloudflared() {
  local cf_text other='' same='' old_unit='' old_token='' old_extra='' was_active='' was_enabled=''
  if [ "$(cf_token_tunnel "$CF_TOKEN")" != "$CF_TUNNEL" ]; then
    echo 'O token não pertence ao túnel escolhido.'
    return 1
  fi
  cf_text=$(systemctl cat "$cf_service" 2>/dev/null) || cf_text=''
  if [ -n "$cf_text" ] && [ "$(cf_tunnels)" != "$CF_TUNNEL" ]; then
    if [ "$CF_REPLACE" != 1 ]; then
      echo 'O container já tem um cloudflared com outro túnel.'
      return 10
    fi
    other=1
  fi
  cf_supports_file || cf_package || return 1

  mkdir -p /etc/cloudflared || return 1
  (umask 077 && printf '%s' "$CF_TOKEN" >"$cf_token.pxh-new") && cf_desired >"$cf_unit.pxh-new" || return 1
  if systemctl is-active --quiet "$cf_service"; then was_active=1; fi
  if systemctl is-enabled --quiet "$cf_service" 2>/dev/null; then was_enabled=1; fi
  if cmp -s "$cf_unit.pxh-new" "$cf_unit" && cmp -s "$cf_token.pxh-new" "$cf_token"; then same=1; fi
  if [ -n "$same" ] && [ -n "$was_active" ]; then
    rm -f "$cf_unit.pxh-new" "$cf_token.pxh-new"
    [ -n "$was_enabled" ] || systemctl enable "$cf_service" || return 1
    echo 'O cloudflared já estava configurado.'
    return 0
  fi

  # Os nomes das cópias vêm antes de qualquer mudança: cf_restore depende deles.
  if [ -e "$cf_unit" ] || [ -L "$cf_unit" ]; then old_unit=$(spare "$cf_unit"); fi
  if [ -e "$cf_token" ]; then old_token=$(spare "$cf_token"); fi
  # Ajustes feitos para o outro túnel valeriam também para o novo.
  if [ -n "$other" ] && [ -d "$cf_unit.d" ]; then old_extra=$(spare "$cf_unit.d"); fi
  if ! cf_swap; then
    echo 'Não foi possível gravar a configuração do cloudflared.'
    cf_restore
    return 1
  fi

  if systemctl enable "$cf_service" && systemctl restart "$cf_service"; then
    # Cópias só interessam quando algo feito fora do ProxHaven foi trocado.
    if [ -z "$other" ]; then
      [ -z "$old_token" ] || rm -f "$old_token"
      if [ -n "$old_unit" ] && grep -qsF "$cf_title" "$old_unit"; then rm -f "$old_unit"; old_unit=''; fi
    fi
    [ -z "$old_unit" ] || echo "Serviço anterior guardado em $old_unit"
    echo 'cloudflared ligado.'
    return 0
  fi
  echo 'O cloudflared não conectou. Confira a saída do container para a internet (porta 7844).'
  cf_restore
  return 1
}

remove_cloudflared() {
  local cf_text kept
  cf_text=$(systemctl cat "$cf_service" 2>/dev/null) || cf_text=''
  if [ -z "$cf_text" ]; then
    echo 'Não havia cloudflared configurado.'
    return 0
  fi
  systemctl disable --now "$cf_service" || return 1
  if systemctl is-active --quiet "$cf_service"; then
    echo 'Não foi possível desligar o cloudflared.'
    return 1
  fi
  # O token volta a ser obtido no Cloudflare: guardar uma cópia só deixaria um segredo para trás. O de
  # um serviço criado por fora não é apagado.
  if grep -qsF "$cf_title" "$cf_unit"; then rm -f "$cf_token"; fi
  if [ -e "$cf_unit" ]; then
    kept=$(spare "$cf_unit")
    mv "$cf_unit" "$kept" && restrict "$kept" || return 1
    echo "cloudflared desligado. O serviço ficou guardado em $kept"
  fi
  systemctl daemon-reload
}
