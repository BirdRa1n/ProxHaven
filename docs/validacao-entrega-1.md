# Validação da entrega 1 no servidor real

Feita em 17/12/2026, em um Proxmox VE 9.3 (Debian 13) em uso, com 11 containers e 1 VM.
Versão: `2ab6591`, com o pacote gerado pela CI.

| Verificação | Resultado | Como foi conferido |
|---|---|---|
| Instalação e início dos serviços | Passou | Registros: sem erros nem reinícios |
| Atende só no endereço escolhido (Tailscale) | Passou | Portas abertas no servidor |
| API recusa quem não entrou | Passou | Pedidos sem sessão recebem 401 |
| Login com a conta `root@pam` | Passou | Registros |
| Ligar e desligar um container | Passou | Tarefas do Proxmox com `OK`, cerca de 4 s cada |
| Console do container | Passou | Teste do usuário; sessão encerrada com `OK` no Proxmox |
| Ligar uma VM e abrir o console | Passou | Teste do usuário; tarefas com `OK` no Proxmox |
| Dados da tela e simulação da migração | Sem problemas | Relato do usuário; as contagens não foram comparadas item a item |
| Memória dos dois serviços | Passou (meta: 50 MB) | 4 MB antes do primeiro login, 27 MB depois do uso, pico de 30 MB |
| Painel oficial e WG Manager | Continuam funcionando | Respondem normalmente |
| Serviços, portas, regras de NAT e estado das máquinas | Iguais após a instalação e o teste do container | Comparação de antes e depois |

O hash do banco do WG Manager mudou entre as duas comparações. A causa é o próprio WG Manager, que
atualiza `vps.last_seen`: foi a única coluna alterada durante 100 segundos de observação. O serviço
do ProxHaven vê essa pasta apenas como leitura.

## Ainda não testado em um servidor real

- Desligar uma VM.
- Login com segundo fator.
- Conta com permissões limitadas.
- Atualização e remoção do pacote (passam na CI).
