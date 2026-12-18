# Validação da entrega 2 no servidor real

Feita em 18/12/2026, no mesmo Proxmox VE 9.3 (Debian 13) da entrega 1, com duas VPS ligadas por
WireGuard. Versão: `ba2129a`, com o pacote gerado pela CI. Todas as conferências foram só leituras.

A troca foi feita pelo painel, com login de `root@pam`. A volta automática foi testada na cópia de
segurança, armada durante a troca e cancelada pela confirmação 5 segundos depois.

| Verificação | Resultado | Como foi conferido |
|---|---|---|
| Instalação e reinstalação do pacote | Passou | Simulação do apt antes; só o `proxhaven` muda |
| Regras e serviços durante a instalação | Iguais | Comparação de antes e depois, nas duas instalações |
| Pasta de execução do helper só do root | Passou (após `ba2129a`) | Permissão 700 |
| Ganchos do ProxHaven no lugar dos do WG Manager | Passou | Servidor e duas VPS: os três ganchos `PXH-*` em primeiro, nenhum `WGM-*` ligado |
| Cadeias antigas guardadas para desfazer | Passou | Regras `wgm:` continuam, sem ganchos |
| WG Manager parado e desativado | Passou | `systemctl` |
| Volta automática desarmada | Passou | `proxhaven-rollback.service` inativo no servidor e nas VPS |
| Regras gravadas para o próximo boot | Passou | `rules.v4` com as regras e os ganchos do ProxHaven, sem cadeias do firewall do Proxmox |
| Firewall do Proxmox | Sem conflito | Desativado neste servidor |
| Túneis WireGuard | Passou | Handshakes com menos de 2 minutos |
| Portas TCP pelo endereço público da VPS 1 | 5 de 9 responderam | Conexão a partir de um computador; as outras 4 estão explicadas abaixo |
| Tráfego pelas regras novas | Passou no servidor e na VPS 1 | Contadores das regras `pxh:` acima de zero. A VPS 2 não tem portas cadastradas |

As portas que não responderam por TCP não são problema do ProxHaven:

- uma porta é só UDP no próprio jogo;
- uma porta não tem nenhum serviço escutando no container;
- duas portas vão para um participante WireGuard sem handshake há cerca de 33 dias.

## Ainda não testado em um servidor real

- Portas UDP de fora, usadas pelos jogos.
- Tráfego pela VPS 2.
- Desfazer a troca dentro do prazo.
- A tela inicial com o acesso externo vindo do ProxHaven (depende do login no painel).
- Criar, alterar e remover portas pelo painel.
- Cloudflare: contas, túneis e endereços.
- Tarefas dentro dos containers.
- Seguir um container que mudou de IP.
- Reiniciar o servidor e conferir as regras gravadas.
