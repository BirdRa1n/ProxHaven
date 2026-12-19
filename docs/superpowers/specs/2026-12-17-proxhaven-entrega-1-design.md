# ProxHaven: design da entrega 1

Data: 17/12/2026 · Estado: **aprovado em 17/12/2026**

O ProxHaven é a reescrita do WG Manager em Rust: um painel alternativo para o Proxmox VE que também cuida de WireGuard, Cloudflare e dos scripts da comunidade. O painel oficial continua instalado e funcionando na porta 8006.

Projeto independente, sem afiliação com a Proxmox Server Solutions GmbH.

## 1. Plano geral

| Entrega | Conteúdo |
|---|---|
| **1. Base (este documento)** | Login, painel inicial, máquinas, console, três idiomas e simulação da migração |
| 2. Rede | WireGuard, VPS, encaminhamentos, Cloudflare, Sites (Caddy) e migração real dos dados |
| 3. Scripts | Catálogo do community-scripts.org com versão fixada, revisão e terminal ao vivo |
| 4. Criação e proteção | Criar e editar máquinas, backups, snapshots e storage |
| 5. Restante | Cluster, firewall, usuários, permissões e demais funções do painel oficial |

Cada entrega terá o próprio design e a própria aprovação. O WG Manager continua em uso até o fim da entrega 2.

## 2. Objetivos da entrega 1

Ao final, deve ser possível usar o ProxHaven no dia a dia para ver e operar as máquinas que já existem.

**Entra:**
- login com a conta do Proxmox, incluindo segundo fator;
- painel inicial: recursos do servidor, avisos, gráficos de 24 horas, tabela de máquinas e acesso externo;
- tela da máquina: endereço, configuração, recursos e gráficos;
- ligar, desligar, reiniciar e forçar parada;
- console de containers e VMs;
- acompanhamento das tarefas iniciadas pelo painel;
- português do Brasil, inglês e espanhol;
- simulação da migração, sem alterar nada.

**Não entra:** criar ou excluir máquinas, backups, scripts, alterar regras de rede e gerenciar usuários. Os botões dessas funções só aparecem quando a entrega correspondente ficar pronta.

**Seria um fracasso se:**
- uma conta limitada no Proxmox conseguisse fazer mais pelo ProxHaven do que pelo painel oficial;
- o ProxHaven e o WG Manager alterassem as mesmas regras de rede;
- uma falha no ProxHaven afetasse o painel oficial ou as máquinas.

## 3. Abordagens consideradas

| Abordagem | Vantagem | Desvantagem |
|---|---|---|
| **API oficial + serviço root pequeno (escolhida)** | Permissões, bloqueios e tarefas continuam no Proxmox; os dois painéis ficam coerentes | O tempo de cada operação é o do próprio Proxmox |
| Direto no sistema, sem API | Menor latência | Refaz permissões e bloqueios; risco de corromper configurações |
| Híbrido, com métricas lidas do sistema | Gráficos mais frequentes | Duas fontes de dados e um agente por nó |

Como os dois painéis convivem, o Proxmox precisa ser a única fonte da verdade.

## 4. Arquitetura

```
Navegador ──HTTPS──▶ proxhaven-web ──HTTPS──▶ API do Proxmox (8006)
                     (usuário comum)
                          │
                          └─ socket Unix ──▶ proxhaven-helper (root)
```

**`proxhaven-web`** serve a interface e a API. Roda com um usuário de sistema sem privilégios e não lê `/etc/pve`, chaves SSH nem o banco do WG Manager.

**`proxhaven-helper`** faz apenas o que exige root. Na entrega 1 são três operações, todas de leitura:
1. informar a própria versão e estado;
2. fornecer o certificado do Proxmox, para o painel validar a conexão;
3. ler uma cópia do banco do WG Manager e as regras de NAT do host, para a simulação e para o cartão "Acesso externo".

### Organização do código

```
crates/
  pve-client/   cliente da API do Proxmox, com tipos próprios
  protocol/     mensagens entre web e helper
  web/          servidor HTTP, sessões e API do painel
  helper/       serviço root
  legacy/       leitura do banco do WG Manager
frontend/       React + TypeScript, embutido no binário
```

Base técnica: Tokio e Axum no servidor, rustls para TLS, SQLite para os dados do painel, React com Vite na interface, xterm.js e noVNC nos consoles.

## 5. Segurança

**Sessão**
- O login é validado pelo Proxmox. A senha não é gravada nem registrada em log.
- O ticket do Proxmox fica só na memória do servidor. O navegador recebe um identificador aleatório em cookie `HttpOnly`, `Secure` e `SameSite=Strict`.
- O ticket é renovado enquanto houver uso. A sessão expira após 8 horas ou 1 hora sem atividade. Reiniciar o serviço encerra as sessões.
- O limite é de 8 falhas de login a cada 10 minutos, por endereço e por conta.

**Permissões**
- Toda chamada usa o ticket do próprio usuário. Quem decide o que ele pode fazer é o Proxmox.
- A interface esconde ações sem permissão, mas isso é só conveniência: a barreira é a API.

**Serviço root**
- O socket só aceita o usuário do `proxhaven-web`, conferido pelo sistema operacional.
- As mensagens são uma lista fechada de operações com campos tipados. Não existe "executar comando".
- Em operações sensíveis, o helper recebe o ticket e **confirma ele mesmo com o Proxmox** que o usuário tem `Sys.Modify` em `/`. Invadir a parte web não basta para virar root. Limite conhecido: quem controlasse a parte web poderia abusar da sessão de um administrador enquanto ela estivesse ativa.

**Rede e navegador**
- HTTPS sempre. Sem certificado próprio, o instalador gera um.
- O certificado do Proxmox é validado. Não haverá opção de ignorar a verificação.
- Requisições que alteram algo exigem token anti-CSRF. WebSockets conferem a origem.
- Política de conteúdo restritiva, sem recursos de terceiros: fontes e ícones vão embutidos.
- O instalador pergunta em qual endereço escutar e sugere o da rede privada (ex.: Tailscale), nunca todas as interfaces sem aviso.

**Sistema**
- Os dois serviços usam o isolamento do systemd: sistema de arquivos protegido, sem novos privilégios e com acesso só às pastas necessárias.
- Toda ação fica registrada com usuário, horário, alvo e resultado.
- `unsafe` é proibido no código do projeto. A CI roda `cargo audit` e `cargo deny`.

## 6. Interface

A referência visual é a proposta 8, "Brasa", do quadro de propostas de design. Ela substituiu o protótipo lilás da primeira versão.

- Tema escuro quase preto com um único destaque laranja (#ff6a2b). O painel fica numa moldura com o menu à esquerda, separado em seções, e uma barra no topo com o estado do canal ao vivo e o idioma. O tema claro não faz parte desta entrega.
- O painel mostra, de cima para baixo: saudação e servidor; indicadores com a diferença para a média das últimas 24 h; o processador de cada máquina ligada num só gráfico (as 6 mais ativas); o uso do servidor em medidores de tracinhos e os avisos; o terminal de tarefas e o tráfego de rede; e a tabela de máquinas, ordenável por coluna.
- O terminal de tarefas lista as tarefas recentes do servidor, que o Proxmox filtra pelas permissões da conta, e mostra o registro da escolhida, lido aos poucos enquanto ela roda.
- Cada métrica tem cor fixa: processador em laranja, memória em ciano, disco em violeta e rede em verde. Medidores e níveis da tabela passam a âmbar a partir de 70% e a vermelho a partir de 85%.
- Cor nunca é o único sinal: estados e avisos sempre têm texto ou ícone, e o número aparece ao lado de todo medidor.
- Funciona em celular, com alvos de toque de pelo menos 44 px. Navegação completa por teclado. As animações somem quando o sistema pede menos movimento.
- Desligar, reiniciar e forçar parada pedem confirmação e citam o nome da máquina.

**Avisos da entrega 1:** disco de máquina ou storage acima de 80%, máquina configurada para ligar com o servidor mas desligada, e divergências da simulação da migração.

### Idiomas

- Português do Brasil, inglês e espanhol desde a primeira versão, com os mesmos textos disponíveis nos três.
- Na primeira visita vale o idioma do navegador; se não for um dos três, inglês. A escolha manual fica salva por usuário.
- Textos ficam em arquivos por idioma, nunca soltos no código. A CI falha se faltar uma chave em algum deles.
- Números, datas e plurais seguem as regras de cada idioma.
- A API devolve códigos de erro, e a interface os traduz. Mensagens técnicas do Proxmox aparecem no original, dentro dos detalhes.

## 7. Dados ao vivo

- O servidor consulta o Proxmox a cada 5 segundos, **somente enquanto alguém está com o painel aberto**, e envia as mudanças ao navegador por um canal contínuo (SSE).
- As consultas usam a permissão de cada usuário, e o cache nunca é compartilhado entre contas diferentes.
- O histórico dos gráficos vem do próprio Proxmox. O ProxHaven não grava métricas.
- Se o Proxmox não responder, a tela mantém os últimos dados, informa desde quando estão parados e tenta de novo com intervalos crescentes.

## 8. Simulação da migração

A importação real é da entrega 2. A simulação vem agora para descobrir problemas cedo.

1. O helper faz uma cópia consistente do banco do WG Manager. O original é aberto só para leitura.
2. O leitor confere a versão do esquema e recusa as que não conhece.
3. O relatório mostra, por tipo, quantos registros serão importados e quais têm problema.
4. Chaves e tokens aparecem apenas como "presente" ou "ausente".

A referência é a branch `feature/v2-redesign`, que é o código instalado hoje. Ela inclui Sites e "Conectar ao host", ausentes na `main`.

| Tipo | Registros em 17/12/2026 |
|---|---|
| Servidores VPS | 2 |
| Encaminhamentos | 17 (11 ativos, 6 desativados) |
| Containers cadastrados | 6 |
| Túneis e rotas da Cloudflare | 5 e 8 |
| Credenciais | 1 |
| Sites | 0 |

O relatório precisa apontar pelo menos os casos já conhecidos: regras desativadas no painel e ainda ativas no host, regras no host sem registro no banco, destinos que não pertencem a nenhuma máquina cadastrada e túnel sem container.

**Regras para a entrega 2**, registradas aqui porque afetam a base:
- segredos serão gravados criptografados, com a chave fora do banco. Isso protege cópias e backups do banco, não um servidor já invadido como root;
- o ProxHaven só assume as regras de rede depois que o WG Manager for parado, e o processo poderá ser desfeito;
- nenhuma regra antiga é removida sem confirmação.

## 9. Instalação

- Pacote `.deb` para Debian 13 / Proxmox VE 9, arquitetura amd64, com soma de verificação publicada.
- O servidor não precisa de Rust, Node nem Python.
- Configuração em `/etc/proxhaven`, dados em `/var/lib/proxhaven`.
- Porta padrão **8787**, para conviver com o painel oficial (8006) e o WG Manager (8765).
- Atualizar preserva os dados e faz backup do banco antes. Remover o pacote não toca no Proxmox.

## 10. Testes

- **Cliente do Proxmox:** contra um servidor simulado, com respostas reais gravadas e sem dados sensíveis.
- **Segurança:** conta sem permissão é recusada; helper recusa outro usuário do sistema, ticket inválido e operação desconhecida; requisição sem token anti-CSRF falha.
- **Migração:** bancos de exemplo com cada problema conhecido; comprovação de que o original não muda.
- **Interface:** fluxos de login, ligar, desligar e console nos três idiomas, em computador e celular.
- **No servidor real:** primeiro só leitura. Ligar e desligar será testado em uma máquina que você indicar.

## 11. Pronto quando

1. Uma conta com segundo fator entra, e uma conta limitada vê apenas o que pode ver no painel oficial.
2. Uma máquina ligada pelo ProxHaven aparece ligada no painel oficial, e vice-versa, em até 10 segundos.
3. O console funciona em um container e em uma VM.
4. Nenhum texto fica sem tradução nos três idiomas.
5. A simulação bate com a tabela da seção 8, ou explica cada diferença.
6. Em repouso, os dois serviços somam menos de 50 MB de memória. É uma meta, a medir no servidor.

## 12. Decisões que tomei e você pode mudar

- Continuar neste repositório, em uma branch própria, e renomeá-lo quando a entrega 2 substituir o WG Manager.
- Porta 8787.
- Sessão de 8 horas, com saída após 1 hora sem atividade.
- Aviso de disco a partir de 80%.
- Somente tema escuro no início.
- Inglês como idioma padrão quando o do navegador não for um dos três.
