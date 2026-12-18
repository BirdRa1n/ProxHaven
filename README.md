# ProxHaven

Painel alternativo para o Proxmox VE, escrito em Rust. Roda ao lado do painel oficial, em outra porta, e usa a própria API e as permissões do Proxmox.

> **Em desenvolvimento.** Ainda não há versão para uso. O plano geral está no [design da entrega 1](docs/superpowers/specs/2026-12-17-proxhaven-entrega-1-design.md).

Projeto independente, sem afiliação com a Proxmox Server Solutions GmbH.

## Entrega 1

- Login com a conta do Proxmox, incluindo segundo fator
- Painel inicial, tela da máquina e gráficos de 24 horas
- Ligar, desligar, reiniciar e console
- Português do Brasil, inglês e espanhol
- Simulação da migração do WG Manager, sem alterar nada

## Entrega 2

- Área **Rede**, só para administradores: portas, VPS com WireGuard e túneis do Cloudflare
- Portas encaminhadas da VPS para a máquina, direto ou pelo servidor, com o estado real de cada regra
- Troca do WG Manager com volta automática em 2 minutos e "Voltar ao WG Manager" por 30 dias

Scripts da comunidade e Sites chegam nas entregas seguintes.

## Instalação

Para Proxmox VE 9 (Debian 13, amd64). Baixe o `.deb` e o `SHA256SUMS` da página de releases e, como root:

```bash
sha256sum -c SHA256SUMS
apt install ./proxhaven_*_amd64.deb
proxhaven-setup
```

O `proxhaven-setup` pergunta em qual endereço atender, sugere o do Tailscale quando existe e inicia os serviços. A porta padrão é a 8787; o painel oficial continua na 8006. Entre com a sua conta do Proxmox.

O pacote instala também `wireguard-tools`, `openssh-client` e `iptables`, e recomenda o `iptables-persistent`, que faz as regras voltarem depois de reiniciar o servidor.

| | |
|---|---|
| Configuração | `/etc/proxhaven/config.toml` |
| Dados | `/var/lib/proxhaven` |
| Rede: banco, chave mestra e cópias da troca | `/var/lib/proxhaven-helper`, só root |
| Registros | `journalctl -u proxhaven-web -u proxhaven-helper` |
| Mudar o endereço | `proxhaven-setup` |
| Remover, mantendo os dados | `apt remove proxhaven` |
| Remover tudo | `apt purge proxhaven` (veja abaixo) |

Opções do `config.toml`, todas opcionais: `listen`, `origin` (endereço público, quando há um proxy na frente), `tls_cert` e `tls_key` (certificado próprio), `pve_url`, `helper_socket` e `data_dir`.

O `apt purge` nunca apaga `/etc/wireguard` nem os arquivos do WG Manager. Enquanto houver regras `PXH-*` ativas, mantém também `/var/lib/proxhaven-helper`, porque sem a chave mestra não há como administrá-las. As cópias de segurança da troca sempre ficam.

**Guarde a chave mestra.** `/var/lib/proxhaven-helper/network.key` cifra as chaves SSH, as do WireGuard e os tokens do Cloudflare. Uma cópia do banco sem a chave não serve para restaurar.

## Rede

1. Em **Rede → VPS**, adicione a VPS com a chave SSH de um usuário com `sudo` sem senha (ou `root`) e confirme a impressão da identidade SSH que aparece.
2. Instale o WireGuard pela tela, se ainda não houver, e conecte o servidor.
3. Em **Rede → Portas**, escolha VPS, porta pública, protocolo, máquina e porta de destino. O caminho é automático: direto, se a máquina tem WireGuard com aquela VPS; pelo servidor, nos outros casos.

As regras ficam nas cadeias `PXH-PRE`, `PXH-POST` e `PXH-FWD`, no servidor e nas VPS. Regras de outros programas não são alteradas. Nada é instalado nas VPS além do WireGuard, quando você pede.

Com o WG Manager instalado, a área de rede é só leitura até a troca, na tela da troca. Cada passo é confirmado por você. Nada muda na rede até o passo "Assumir", e a máquina volta sozinha às regras antigas se você não confirmar em 2 minutos.

## Como funciona

- **`proxhaven-web`** atende o navegador, sem privilégios. Fala com a API do Proxmox usando a sessão de quem entrou, então cada pessoa vê e faz só o que o Proxmox permite.
- **`proxhaven-helper`** roda como root, com poderes reduzidos, e aceita só uma lista fechada de pedidos por um socket local. Cada pedido de rede é conferido no Proxmox (`Sys.Modify` em `/`). Ele é o dono da rede: guarda o cadastro e os segredos, aplica as regras e fala com as VPS por `ssh` e com a API do Cloudflare. A unidade do systemd só libera escrita em `/etc/wireguard`, `/etc/iptables`, `/etc/sysctl.d` e no `ip_forward`.

## WG Manager

A partir da entrega 2, o ProxHaven assume o que o WG Manager fazia, pela tela de troca. O WG Manager fica parado, mas instalado, e pode ser religado pelo painel por 30 dias. O código dele continua na branch [`feature/v2-redesign`](https://github.com/BirdRa1n/WG-Manager/tree/feature/v2-redesign).

## Desenvolvimento

```bash
npm ci --prefix frontend && npm test --prefix frontend
cargo clippy --all-targets && cargo test
npm ci --prefix e2e && e2e/run.sh
```

O `e2e/run.sh` sobe o painel contra um Proxmox simulado. Com `E2E_CHANNEL=chrome`, usa o Chrome instalado em vez do Chromium do Playwright.

## Licença

Veja [LICENSE](LICENSE).
