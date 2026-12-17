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

WireGuard, Cloudflare e scripts da comunidade chegam nas entregas seguintes.

## Instalação

Para Proxmox VE 9 (Debian 13, amd64). Baixe o `.deb` e o `SHA256SUMS` da página de releases e, como root:

```bash
sha256sum -c SHA256SUMS
apt install ./proxhaven_*_amd64.deb
proxhaven-setup
```

O `proxhaven-setup` pergunta em qual endereço atender, sugere o do Tailscale quando existe e inicia os serviços. A porta padrão é a 8787; o painel oficial continua na 8006. Entre com a sua conta do Proxmox.

| | |
|---|---|
| Configuração | `/etc/proxhaven/config.toml` |
| Dados | `/var/lib/proxhaven` |
| Registros | `journalctl -u proxhaven-web -u proxhaven-helper` |
| Mudar o endereço | `proxhaven-setup` |
| Remover, mantendo os dados | `apt remove proxhaven` |
| Remover tudo | `apt purge proxhaven` |

Opções do `config.toml`, todas opcionais: `listen`, `origin` (endereço público, quando há um proxy na frente), `tls_cert` e `tls_key` (certificado próprio), `pve_url`, `helper_socket` e `data_dir`.

## Como funciona

- **`proxhaven-web`** atende o navegador, sem privilégios. Fala com a API do Proxmox usando a sessão de quem entrou, então cada pessoa vê e faz só o que o Proxmox permite.
- **`proxhaven-helper`** roda como root, com poderes reduzidos, e aceita só uma lista fechada de leituras por um socket local.

## WG Manager

O ProxHaven substituirá o WG Manager. Até lá, o código e as instruções de instalação continuam na branch [`feature/v2-redesign`](https://github.com/BirdRa1n/WG-Manager/tree/feature/v2-redesign).

## Desenvolvimento

```bash
npm ci --prefix frontend && npm test --prefix frontend
cargo clippy --all-targets && cargo test
npm ci --prefix e2e && e2e/run.sh
```

O `e2e/run.sh` sobe o painel contra um Proxmox simulado. Com `E2E_CHANNEL=chrome`, usa o Chrome instalado em vez do Chromium do Playwright.

## Licença

Veja [LICENSE](LICENSE).
