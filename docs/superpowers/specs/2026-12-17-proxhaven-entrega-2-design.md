# ProxHaven, entrega 2: rede e troca do WG Manager

Situação: aprovado em 17/12/2026, com Sites adiado. Continua o [design da entrega 1](2026-12-17-proxhaven-entrega-1-design.md).

## 1. Objetivo

Gerenciar VPS, WireGuard, portas e Cloudflare pelo ProxHaven, trazer o que já existe e aposentar o
WG Manager. Ao final, um painel só cuida das máquinas e da rede.

**Dá certo quando:** as portas e os domínios que funcionavam antes da troca funcionam depois, e é possível voltar atrás.

**Não pode acontecer:** perder acesso às VPS ou ao Proxmox; apagar regra, chave ou túnel sem confirmação; o painel
dizer que uma porta está ativa quando a regra não existe.

**Fora desta entrega:** Sites (seção 9), scripts da comunidade, outros provedores de túnel, IPv6 nas portas, o firewall da nuvem e o
do Proxmox, e trocar o nome do repositório.

## 2. O que existe hoje

Levantado em 17/12/2026, só com leitura, no servidor e nas duas VPS.

- Uma porta pode seguir dois caminhos. **Direto:** VPS → máquina com WireGuard próprio. **Pelo servidor:** VPS →
  Proxmox → máquina na rede local.
- O WG Manager mantém as regras dele em cadeias próprias (`WGM-PRE`, `WGM-POST`, `WGM-FWD`), no servidor e nas VPS.
  Só as altera quando alguém usa o painel. Pará-lo não derruba nada.
- Uma VPS ainda tem regras antigas, anteriores ao WG Manager. Algumas usam **as mesmas portas com outro destino** e só
  não valem porque as dele vêm antes. Tirar as cadeias dele, mesmo por um instante, desviaria tráfego.
- Há regras desativadas no painel que continuam ativas no servidor, fora das cadeias.
- Algumas regras apontam para endereços obtidos por DHCP.
- **As duas VPS já usam as portas 80 e 443 com um `nginx` próprio.**
- Existe um participante de WireGuard que nunca conectou e um túnel do Cloudflare que o painel não conhece.
- O servidor usa `iptables` no modo antigo; as VPS, o modo `nf_tables`.
- Chaves e tokens estão em texto puro no banco do WG Manager.

## 3. Abordagens

| Abordagem | A favor | Contra |
|---|---|---|
| **A. Assumir no lugar** (escolhida pelo usuário) | Não mexe nos túneis nem nas máquinas; interrupção de segundos ou nenhuma | Herda as sobras, que são listadas para decisão |
| B. Montar do zero ao lado | Configuração limpa e chaves novas | Mexe em todas as máquinas, inclusive à mão |
| C. Só importar os cadastros | Menor risco no primeiro dia | Dois painéis por tempo indefinido |

Também foram decisões do usuário fazer tudo em uma entrega, e não em duas, e deixar Sites para depois.

## 4. Arquitetura

```
navegador ── proxhaven-web ──socket── proxhaven-helper ─┬─ iptables e WireGuard do servidor
             (sem poderes)            (root)            ├─ ssh ── VPS
                                                        ├─ API do Cloudflare
                                                        └─ tarefa isolada ── container
```

- **O helper é o dono da rede.** O cadastro e os segredos ficam em um banco só dele, que a parte web não consegue abrir.
- **Operações fixas.** O helper aceita uma lista fechada de pedidos com tipos definidos. Não há pedido do tipo "execute
  este comando", nem caminhos ou trechos de script vindos da web.
- **Administrador conferido a cada pedido**, no próprio Proxmox (`Sys.Modify` em `/`), como na entrega 1. Isso vale
  também para ver a área de rede.
- **Trabalho sem usuário.** Sozinho, o helper só lê estados e corrige o IP de regras já autorizadas.
- **VPS por SSH**, com o cliente `ssh` do sistema e a identidade de cada VPS fixada. Se ela mudar, o ProxHaven para e
  avisa. Nada é instalado nas VPS.
- **Containers.** Instalar WireGuard ou `cloudflared` roda em uma tarefa separada do systemd, com scripts que vêm
  no pacote. Assim o helper continua com a proteção do systemd.

Com isso, o helper passa a ter poder equivalente ao de root. A defesa deixa de ser o que ele *pode* fazer e passa a ser o
que ele *aceita* fazer. Por isso, a lista de pedidos terá testes próprios e revisão separada.

## 5. Segredos

- Chaves do WireGuard e do SSH e tokens do Cloudflare são criptografados (AES-256-GCM). A chave mestra fica em um
  arquivo à parte, legível só pelo root.
- Isso protege cópias do banco, não um servidor já invadido como root. Restaurar um backup exige o banco **e** a chave.
- Segredos entram, mas nunca saem: a interface mostra apenas "presente". A exceção é a configuração de um novo
  participante de WireGuard (celular, Windows), exibida **uma vez**, na criação.
- O `ssh` recebe a chave por um arquivo em memória, apagado ao fim do uso.
- Toda mudança vai para o registro de auditoria: quem, quando, o quê. Nunca o valor de um segredo.

## 6. Portas

- O usuário escolhe VPS, porta pública, protocolo, **máquina** e porta de destino. O caminho é automático: direto, se a
  máquina tem WireGuard com aquela VPS; pelo servidor, nos outros casos. Pode ser mudado em "Avançado".
- Um IP sem máquina também é aceito, para aparelhos da rede local.
- **Seguir a máquina.** Para máquinas com regras, o helper confere o IP a cada 30 segundos. Só muda a regra depois de
  duas leituras iguais, com IP dentro da rede local e que não seja do servidor, do roteador nem de outra máquina. Na
  dúvida, mantém a regra e avisa. VMs precisam do agente do QEMU; sem ele, o IP é fixo.
- **Portas ocupadas.** A criação é recusada se a porta já é usada por um programa na VPS (hoje, 22, 80 e 443, por
  exemplo) ou por outra regra, inclusive as antigas. A mensagem diz por quem.
- **Estado real.** A tela compara o cadastro com o que existe na VPS e no servidor: ativa, parcial, ausente ou sem
  resposta. Com a VPS fora do ar, mostra "sem resposta", nunca "ativa".
- **Firewall da nuvem.** O painel não o controla. Depois de criar uma porta TCP, testa a conexão pelo endereço público e,
  se falhar, lembra de liberar a porta no provedor. UDP não pode ser confirmado assim, e a tela diz isso.

As regras ficam em cadeias próprias (`PXH-PRE`, `PXH-POST`, `PXH-FWD`). Cada mudança reconstrói as cadeias de uma vez e
as grava para valerem depois de reiniciar. Regras de terceiros não são tocadas.

## 7. VPS e WireGuard

- **VPS:** adicionar, testar, detectar o que já existe, instalar o WireGuard, conectar ao servidor e remover do painel.
- **Participantes:** ver último contato e tráfego; adicionar máquina do Proxmox ou aparelho externo; remover.
- **Trocar chaves:** um botão por túnel, nunca automático. Se o contato não voltar em 30 segundos, as chaves anteriores
  são restauradas.
- Antes de qualquer alteração em um arquivo do WireGuard, uma cópia é guardada ao lado.
- Remover uma VPS com portas ativas exige confirmar a lista do que deixará de funcionar.

## 8. Cloudflare

- Contas (tokens), túneis, endereços públicos e estado do `cloudflared`, com instalação em containers.
- Antes de gravar, o ProxHaven lê a configuração atual no Cloudflare e altera só o que o usuário mudou. Endereços criados
  por fora são mantidos e aparecem como "criado fora do painel".
- O registro DNS só é trocado se não existir ou já apontar para o túnel. Se apontar para outro lugar, pergunta antes.
  Só é apagado se ainda apontar para o túnel.
- Túneis sem máquina e o túnel do próprio servidor aparecem na lista e podem ser associados.
- Dois endereços iguais no mesmo túnel recebem um aviso, pois só o primeiro vale.

## 9. Sites: adiado

O WG Manager também publica vários endereços HTTPS em uma única porta 443, com um Caddy em um container. A função nunca
foi usada e exige 80 e 443 livres na VPS, o que hoje nenhuma das duas atende. O Cloudflare cobre os domínios em uso.

A migração confere se há sites cadastrados. Se houver, avisa que eles não serão trazidos e não deixa a troca continuar
sem uma confirmação específica.

## 10. A troca

Uma tela conduz cada passo, e nada avança sozinho até o passo 4.

1. **Conferir.** Compara banco, servidor e VPS. Cada diferença pede uma decisão: trazer, deixar como está ou remover
   depois. O padrão é deixar como está. Corrige três limites da simulação atual: reconhece endereços de WireGuard
   dentro de VMs, mostra regras com a mesma porta e outro destino e explica rotas sem túnel.
2. **Guardar.** Copia o banco, os arquivos do WireGuard e as regras do servidor e das VPS, em pastas só do root. Sem as
   cópias conferidas, não continua.
3. **Parar** e desativar o WG Manager. O programa e os dados ficam onde estão.
4. **Assumir**, uma VPS por vez e por fim o servidor:
   1. cria as cadeias novas, ainda sem efeito, e confere o conteúdo;
   2. agenda **na própria máquina** a volta automática em 2 minutos, que funciona mesmo se a conexão cair;
   3. troca as cadeias antigas pelas novas em uma única operação por tabela, sem intervalo em que nenhuma valha;
   4. compara com o teste feito antes da troca. Um serviço que já não respondia não conta como falha;
   5. pede a confirmação do usuário e cancela a volta automática.
5. **Concluir.** Remover as sobras marcadas no passo 1 é uma ação separada, com a lista exata e nova confirmação.

**Desfazer.** As cadeias `WGM-*` ficam guardadas, sem efeito, por 30 dias. O botão "Voltar ao WG Manager" as religa, e
reativa o serviço. Mudanças feitas no ProxHaven depois da troca deixam de valer, e a tela as lista antes. Novos túneis e
endereços do Cloudflare não são desfeitos. Depois de 30 dias, o painel oferece a limpeza; não apaga sozinho.

Os túneis WireGuard não são reiniciados em nenhum momento da troca.

Só um painel altera a rede por vez. Antes da troca, e depois de "Voltar ao WG Manager", a área de rede do ProxHaven é só
leitura. Se o WG Manager for religado por fora depois da troca, a visão geral avisa.

## 11. Telas

Um novo item **Rede** no menu, com Portas, VPS e Cloudflare. A página de cada máquina passa a mostrar suas portas,
túneis e endereços com ações. A visão geral avisa sobre regra ausente, VPS sem resposta e túnel parado. Segue o visual
aprovado, nos três idiomas e em telas de celular.

## 12. Falhas

| Situação | O que acontece |
|---|---|
| VPS sem resposta ao salvar | Nada é salvo; a regra não fica só no cadastro |
| VPS aplicou e o servidor falhou | A VPS volta ao estado anterior; se não for possível, a regra fica "parcial", com "Tentar de novo" |
| Conexão cai durante a troca | A própria máquina volta atrás em 2 minutos |
| Servidor reinicia durante a troca | Valem as regras antigas, pois as novas só são gravadas depois da confirmação |
| Alguém altera as regras por fora | O estado mostra a diferença; o painel não reescreve sem ser pedido |
| Dois administradores ao mesmo tempo | As mudanças entram em fila; a segunda é recusada se partiu de dados antigos |

## 13. Testes

- Regras geradas comparadas com saídas reais, sem dados pessoais, nos dois modos do `iptables`.
- Na CI, redes isoladas simulam internet, VPS, servidor e container, com tráfego real. Cobrem os dois caminhos, regras
  antigas em conflito, queda no meio da troca, volta automática e desfazer, sem perda de conexões abertas.
- Cloudflare e SSH simulados, incluindo token sem permissão e identidade trocada.
- Testes do helper: pedido malformado, usuário sem permissão e tentativa de injeção em cada campo de texto.
- Interface nos três idiomas, como na entrega 1.

## 14. Pronto quando

1. A troca no servidor real mantém todas as portas e domínios que funcionavam antes.
2. A volta automática e o "Voltar ao WG Manager" foram testados no servidor real antes da troca definitiva.
3. Depois de reiniciar o servidor, tudo volta sozinho.
4. Nenhum segredo aparece em registros, respostas ou no banco da parte web.
5. Em repouso, os dois serviços somam menos de 50 MB.

Cada ação no servidor e nas VPS continua exigindo autorização do usuário no momento.

## 15. Decisões minhas, que você pode mudar

- Só administradores veem e alteram a rede.
- Voltar atrás: 2 minutos automático e 30 dias pelo botão.
- IP conferido a cada 30 segundos.
- Regras antigas ficam como estão até você decidir.
- Trocar chaves nunca é automático.

**Fica a critério de quem implementar:** formato das tabelas, divisão dos módulos, bibliotecas e textos das telas.
