#!/usr/bin/env bash
# Instala, atualiza, remove e apaga o pacote em um Debian 13 descartável. Executar só em container.
set -euo pipefail
deb=$(realpath "$1")
[[ ! -d /etc/pve ]] || { echo "não execute em um servidor Proxmox" >&2; exit 1; }

# Sem o dpkg-dev, o cargo-deb omite em silêncio as bibliotecas de que os binários precisam.
dpkg-deb -f "$deb" Depends | grep -q libc6

apt-get install -y --no-install-recommends "$deb" curl iptables systemd
systemd-analyze verify /usr/lib/systemd/system/proxhaven-{helper,web}.service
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
apt-get purge -y proxhaven
test ! -e /var/lib/proxhaven
test ! -e /etc/proxhaven
echo "pacote conferido"
