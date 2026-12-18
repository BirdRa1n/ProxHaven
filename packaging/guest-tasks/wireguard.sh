# shellcheck shell=bash
# WireGuard dentro do container, em wg-quick@wg0. Usa common.sh. Só define funções.

wg_conf=/etc/wireguard/wg0.conf
wg_unit=wg-quick@wg0.service

wg_desired() {
  printf '%s\n' '# Gerado pelo ProxHaven. Mudanças feitas aqui são substituídas.' \
    '[Interface]' "PrivateKey = $WG_PRIVATE_KEY" "Address = $WG_ADDRESS" '' \
    '[Peer]' "PublicKey = $WG_PEER_KEY" "Endpoint = $WG_ENDPOINT" "AllowedIPs = ${WG_ALLOWED//,/, }" \
    'PersistentKeepalive = 25'
}

wg_linked() { ip link show wg0 >/dev/null 2>&1; }

# Desliga também um wg0 que foi ligado à mão, fora do systemd.
wg_stop() {
  systemctl stop "$wg_unit" 2>/dev/null
  if wg_linked; then wg-quick down wg0 2>/dev/null || ip link delete wg0; fi
  if wg_linked; then
    echo 'Não foi possível desligar a interface wg0.'
    return 1
  fi
}

install_wireguard() {
  local new=/etc/wireguard/.wg0.pxh-new previous='' fresh='' was_active='' was_enabled=''
  if ! command -v wg-quick >/dev/null || ! command -v ip >/dev/null; then
    packages wireguard-tools iproute2 || return 1
  fi
  mkdir -p /etc/wireguard && chmod 700 /etc/wireguard || return 1
  (umask 077 && wg_desired >"$new") || return 1

  if systemctl is-active --quiet "$wg_unit" || wg_linked; then was_active=1; fi
  if systemctl is-enabled --quiet "$wg_unit" 2>/dev/null; then was_enabled=1; fi
  if [ ! -e "$wg_conf" ]; then
    fresh=1
  elif cmp -s "$wg_conf" "$new"; then
    if systemctl is-active --quiet "$wg_unit"; then
      rm -f "$new"
      [ -n "$was_enabled" ] || systemctl enable "$wg_unit" || return 1
      echo 'O WireGuard já estava configurado.'
      return 0
    fi
  else
    previous=$(spare "$wg_conf")
    cp -p "$wg_conf" "$previous" && restrict "$previous" || return 1
    echo "Configuração anterior guardada em $previous"
  fi

  # Desligar vem antes de gravar: com SaveConfig, o wg-quick reescreve o arquivo ao parar.
  wg_stop && mv -f "$new" "$wg_conf" || return 1
  if systemctl enable "$wg_unit" && systemctl start "$wg_unit"; then
    echo 'WireGuard ligado.'
    return 0
  fi

  echo 'O WireGuard não ligou. Últimos registros:'
  journalctl -u "$wg_unit" -n 15 --no-pager -o cat 2>/dev/null
  wg_stop
  [ -n "$was_enabled" ] || systemctl disable "$wg_unit"
  if [ -n "$previous" ]; then
    mv -f "$previous" "$wg_conf"
    echo 'A configuração anterior foi restaurada.'
    if [ -n "$was_active" ]; then systemctl start "$wg_unit" || echo 'Atenção: a configuração anterior também não ligou.'; fi
  elif [ -n "$fresh" ]; then
    rm -f "$wg_conf"
  fi
  return 1
}

remove_wireguard() {
  local kept
  wg_stop || return 1
  if systemctl is-enabled --quiet "$wg_unit" 2>/dev/null; then systemctl disable "$wg_unit" || return 1; fi
  if [ -e "$wg_conf" ]; then
    kept=$(spare "$wg_conf")
    mv "$wg_conf" "$kept" && restrict "$kept" || return 1
    echo "WireGuard desligado. A configuração ficou em $kept"
  else
    echo 'Não havia WireGuard configurado.'
  fi
}
