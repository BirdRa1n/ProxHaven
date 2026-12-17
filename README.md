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

## WG Manager

O ProxHaven substituirá o WG Manager. Até lá, o código e as instruções de instalação continuam na branch [`feature/v2-redesign`](https://github.com/BirdRa1n/WG-Manager/tree/feature/v2-redesign).

## Desenvolvimento

```bash
cargo clippy --all-targets
cargo test
```

## Licença

Veja [LICENSE](LICENSE).
