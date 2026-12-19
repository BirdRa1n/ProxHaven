#!/usr/bin/env bash
# Instala, atualiza, remove e apaga o pacote em um Debian 13 descartável. Executar só em container.
set -euo pipefail
deb=$(realpath "$1")
[[ ! -d /etc/pve ]] || { echo "não execute em um servidor Proxmox" >&2; exit 1; }

# Sem o dpkg-dev, o cargo-deb omite em silêncio as bibliotecas de que os binários precisam.
dpkg-deb -f "$deb" Depends | grep -q libc6
for needed in openssh-client wireguard-tools iptables ca-certificates; do
  dpkg-deb -f "$deb" Depends | grep -qw "$needed"
done
dpkg-deb -f "$deb" Recommends | grep -qw iptables-persistent

apt-get install -y --no-install-recommends "$deb" curl iptables systemd
systemd-analyze verify /usr/lib/systemd/system/proxhaven-{helper,tools,network-restore,web}.service
"$(dirname "$0")/test-helper-unit.sh" /usr/lib/systemd/system/proxhaven-helper.service
"$(dirname "$0")/test-tools-unit.sh" /usr/lib/systemd/system
# Sem mudança pendente, a volta da rede na partida não faz nada.
/usr/libexec/proxhaven-tools restore
test ! -e /etc/proxhaven/config.toml
/usr/sbin/proxhaven-setup --help >/dev/null
# O usuário da web não pode ler o que é do root nem mudar a configuração.
su -s /bin/sh proxhaven -c '! touch /etc/proxhaven/x'

# O binário do pacote entrega a interface.
install -d -m 0700 -o proxhaven -g proxhaven /var/lib/proxhaven
printf 'listen = "127.0.0.1:8787"\n' >/etc/proxhaven/config.toml
su -s /bin/sh proxhaven -c /usr/bin/proxhaven-web &
curl -ks --retry 20 --retry-delay 1 --retry-connrefused https://127.0.0.1:8787/ | grep -q '<title>ProxHaven</title>'
pkill -x proxhaven-web
test -s /var/lib/proxhaven/proxhaven.db

# Reinstalar preserva os dados e guarda uma cópia do banco.
before=$(sha256sum /var/lib/proxhaven/tls/cert.pem /etc/proxhaven/config.toml)
apt-get install -y --reinstall "$deb"
[[ $(sha256sum /var/lib/proxhaven/tls/cert.pem /etc/proxhaven/config.toml) == "$before" ]]
ls /var/lib/proxhaven/backups/*/proxhaven.db

apt-get remove -y proxhaven
test ! -e /usr/bin/proxhaven-web
test -s /var/lib/proxhaven/proxhaven.db
# O purge nunca apaga o WireGuard nem o WG Manager. A área de rede sai, mas as cópias da troca ficam.
install -d -m 0700 /etc/wireguard /opt/wg-proxy-manager /var/lib/proxhaven-helper/network /var/lib/proxhaven-helper/backups
echo '[Interface]' >/etc/wireguard/wg9.conf
echo ficticio >/opt/wg-proxy-manager/data.db
echo ficticio >/var/lib/proxhaven-helper/network.key
apt-get purge -y proxhaven
test ! -e /var/lib/proxhaven
test ! -e /etc/proxhaven
test -s /etc/wireguard/wg9.conf
test -s /opt/wg-proxy-manager/data.db
test ! -e /var/lib/proxhaven-helper/network.key
test ! -e /var/lib/proxhaven-helper/network
test -d /var/lib/proxhaven-helper/backups
test ! -e /var/lib/proxhaven-tools
echo "pacote conferido"
