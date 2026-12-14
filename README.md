# Enterprise Agent Platform — Sandbox

Portal de demonstração com áreas setoriais, chatbot com memória, MCP de consulta e Development Hub. O fluxo com OpenAI e GitHub reais cria código de extensão da área, valida a mudança e integra o PR. O PostgreSQL local separa `portal_db`, que guarda o estado do portal, de `espelho_bi`, o espelho Protheus sintético de leitura.

Para transportar o fluxo ao projeto corporativo, consulte a [arquitetura proposta para a Okubo](docs/migracao.md) e o [prompt copiável para o ChatGPT do trabalho](docs/prompt-migracao-okubo.md).

## Instalação

Use Git, Windows PowerShell 5.1 ou PowerShell 7, Node 24 e Docker com Compose v2 ou superior. Os scripts em `workers/` usam PowerShell 7.2+. No Windows, use o Docker Desktop com contêineres Linux. Rust 1.99.1 é usado na imagem e no CI. Reserve 4 CPUs, 8 GB de RAM para o Docker e espaço para imagens e dependências. Os downloads são necessários no primeiro build.

```powershell
git clone https://github.com/ZagoXD/enterprise-agent-platform.git
cd enterprise-agent-platform
./scripts/sandbox.ps1 setup
./scripts/sandbox.ps1 up
```

Abra [localhost:8080](http://localhost:8080). Senha comum, exclusiva da demonstração local: `SandboxDemo!2026`.

| Conta | Escopo |
| --- | --- |
| `comercial.keyuser` | Publicação em Comercial e leitura de todas as filiais do espelho |
| `compras.keyuser` | Publicação em Compras e leitura de todas as filiais do espelho |
| `financeiro.keyuser` | Publicação em Financeiro e leitura de todas as filiais do espelho |
| `rh.keyuser` | Publicação em RH e leitura de todas as filiais do espelho |
| `comercial.employee` | Comercial, com as filiais cadastradas e sem aprovação de tarefas |
| `ti.admin` / `direcao.admin` | Administração e todas as áreas e filiais |

As 15 áreas incluem uma conta `<area>.employee` e uma conta `<area>.keyuser`. O comando `down` preserva PostgreSQL e uploads. [Operação local e diagnóstico](docs/operacao.md).

Com OpenAI em modo real, discuta os requisitos no chat da área e peça “Pode gerar o rascunho da tarefa para eu analisar?”. Revise o escopo, ajuste o que precisar e clique em **Aprovar e executar**. Pergunte pelo andamento no mesmo chat ou use o código da tarefa. Para triagem humana, use **Publicar para TI** no Hub.

### Consultas e análise no chatbot

Entre como `financeiro.keyuser` para consultar o espelho no chat. Comece com “Quantas notas fiscais válidas foram emitidas hoje na filial 01?”. Em seguida, pergunte “Como faturamento, contas a receber e entradas de caixa se relacionam nessa filial? Compare os últimos 30 dias e explique a diferença entre emissão, vencimento e baixa”. O chat indica o modelo e as fontes das consultas.

O roteamento é por mensagem. Uma consulta direta usa `OPENAI_CHAT_MODEL` (Luna). Investigação de dados e planejamento de telas por um editor de área usam `OPENAI_CHAT_ANALYSIS_MODEL` (Sol). Os dois recebem o histórico e a memória já recuperados. No planejamento, o Sol combina com o editor os fluxos de uso, dados, filtros, respostas a erros e critérios observáveis de aceite. O rascunho é salvo a pedido do editor e só entra em Especificação após aprovação. As demais contas recebem uma negativa ao pedir criação ou alteração de painéis pelo chat.

No menu da conta, **Vínculos** conecta o Outlook da sessão. Use o mesmo Assistente que atende ERP, playbook e tarefas. Peça “Resuma meus últimos três e-mails” e depois “Responda ao primeiro com ‘Recebido’”. Você pode indicar a posição na lista, o assunto ou o remetente. As ferramentas MCP consultam o Outlook e preparam a mensagem no chat. Peça ajustes na conversa e clique em **Confirmar envio** na prévia atual. Uma revisão invalida a prévia anterior. A caixa simulada funciona sem credenciais Microsoft. [Guia de vínculo e teste com Microsoft Graph](docs/outlook.md)

`explore_erp_schema` consulta o catálogo autorizado, com descrições e colunas por dataset. `query_erp_mirror` envia uma consulta tipada ao executor do espelho, com agregações, filtros e filiais validados pelo servidor. As ferramentas básicas do MCP continuam disponíveis conforme o papel. [Tabelas, relacionamentos e roteiro de testes](docs/espelho-bi.md)

## Como o sandbox foi implementado

### Áreas, permissões e dados

As áreas do sandbox são cadastradas em código. O frontend registra nomes e navegação em [`areas.ts`](portal/src/areas.ts) e compõe as telas no [`App.tsx`](portal/src/App.tsx). O backend valida a área e o papel em [`auth.rs`](backend/src/auth.rs). A origem do card é definida no servidor e determina a área, o caminho autorizado e o escopo de publicação. TI e Diretoria têm controles administrativos de fila. O playbook é gerenciado pelo portal.

| Camada | Regra |
| --- | --- |
| Acesso ao portal | A sessão controla áreas visíveis e acesso às mesmas rotas na API. O keyuser aprova tarefas da sua área. |
| Dados no chat | O MCP privado executa ferramentas de consulta, incluindo notas, clientes, produtos, compras, estoque e filiais. A sessão determina o escopo. O assistente também usa o playbook autorizado. |
| Dados em uma entrega de código | Especificação e Dev recebem o catálogo do espelho em [`mirror.rs`](backend/src/mirror.rs). Os datasets são compilados para SELECT parametrizado sobre as views de [`data_app`](infra/postgres/05-data-apps.sql). Keyusers podem ler todas as fontes expostas e escolher qualquer subconjunto de filiais. A disponibilidade de uma tool MCP equivalente é dispensável. |
| Publicação | A tarefa setorial pode criar abas e regras próprias dentro da área. O gateway aceita o caminho autorizado `portal/extensions/<área>/<id>.json` e os bytes aprovados. A credencial do espelho tem somente leitura. Mudanças na plataforma compartilhada seguem o fluxo de código da plataforma. |

### Como cada agente recebe instruções

O sistema envia instruções versionadas, contexto e formatos de saída estruturados pela API. A manutenção desse comportamento é feita no código, nos contratos, no playbook e nos testes. A memória de usuário entra como contexto recuperado no momento da conversa.

| Etapa | Entradas, comportamento e saída |
| --- | --- |
| Chat | Recebe a área, o histórico, decisões do projeto e fontes autorizadas. A chamada de função `prepare_development_draft` prepara o rascunho com escopo, restrições e critérios. A aprovação é uma operação própria do servidor, vinculada à revisão. Consultas de status leem o Hub. [`chat.rs`](backend/src/chat.rs) · [`llm.rs`](backend/src/llm.rs) |
| Especificação | Recebe o card aprovado, o schema do espelho, o inventário de extensões da área, trechos de arquitetura e o contrato do executor. Registra arquivos de referência e destino, passos de implementação e critérios de validação. [Política da especificação](skills/technical-specification.md) |
| Dev | Recebe o plano, os critérios, o catálogo, o código disponível para consulta e o feedback de tentativas anteriores. Cria a definição e, quando precisa de lógica nova, arquivos JavaScript dentro de `app.program`. Compila os SELECTs e executa as validações antes de entregar ao QA. [Contrato de código](skills/extension-program.md) · [Componentes compartilhados](skills/extension-components.js) |
| QA e gateway | QA executa verificações de artefato, escopo, dados e critérios verificáveis. O gateway usa a GitHub App para abrir o PR com o artefato aprovado, correlacionar o check `verify` ao SHA e aplicar o ruleset. Após o merge, confirma o check de push e os bytes integrados. [`hub.rs`](backend/src/hub.rs) · [`generated.rs`](backend/src/generated.rs) · [`github.rs`](backend/src/github.rs) |

O executor [`extension_code.rs`](backend/src/extension_code.rs) roda o JavaScript da área no servidor, com limites de tempo, memória e formato de entrada e saída. O programa recebe datasets autorizados, datas e filiais efetivas em `filters`, linhas temporárias de CSV quando habilitadas e a ação escolhida. O portal apresenta o resultado por meio dos [componentes compartilhados](portal/src/modules/ExtensionView.tsx). O programa pode compor interfaces com esses componentes e implementar comportamentos locais. O manifesto inclui um CSV sintético quando o fluxo tem upload, para exercício no QA e no CI.

### Memória e contexto

- **No mesmo chat.** O PostgreSQL guarda o histórico paginado. O assistente usa até 24 mensagens recentes em uma janela de 24 KiB para histórico, além da abertura, do rascunho em foco e do resumo quando disponível. A compactação é incremental em fila, preserva a trilha original e mantém oito mensagens fora do lote de resumo. `CHAT_COMPACTION_LLM=false` seleciona o resumo local.
- **Entre chats.** Conversas vinculadas ao mesmo projeto da mesma pessoa e área recuperam trechos e decisões relevantes. Memórias individuais, setoriais e corporativas aprovadas têm escopos próprios. Preferências identificadas podem ser confirmadas, esquecidas ou desativadas na tela de memória. Chat temporário mantém os turnos na tela durante a sessão.
- **Armazenamento.** A compactação limita a entrada do modelo. O histórico original permanece no PostgreSQL e cresce com o uso. Arquivamento externo ficou para uma etapa futura. [Implementação de contexto](backend/src/memory_context.rs) · [Migração de memória](backend/migrations/008_chat_memory.sql) · [Operação](docs/operacao.md)

### Orquestração e quadro

```mermaid
flowchart LR
    Chat[Chat da área] --> Draft[Rascunho e aprovação]
    Draft --> Spec[Especificação técnica]
    Spec --> Ready[Pronta]
    Ready --> Dev[Dev]
    Dev -->|Lacuna no plano| Spec
    Spec -->|Dependência real| Backlog[Backlog]
    Dev --> QA[QA automatizado]
    QA -->|Correções| Fix[To fix]
    Fix --> Dev
    QA --> PR[PR e CI]
    PR -->|Falha de CI| Fix
    PR --> Merge[Merge e check da main]
    Merge --> Done[Concluída e publicada no sandbox]
```

O PostgreSQL mantém revisões, aprovações, eventos, custos, jobs e leases. O identificador de cada lease invalida tentativas antigas. Há um worker de especificação, dois slots Dev e um QA na configuração de exemplo. Um bloqueio por área coordena alterações da mesma área. Ao devolver a tarefa à especificação, o Dev registra a dúvida e o plano anterior. A fila usa o limite `MAX_REVIEW_CYCLES`. Se o agente de especificação resolver a dúvida, a mesma revisão aprovada volta para Pronta.

No **Development Hub**, o cartão mostra etapa, prioridade, worker, horário e evidências. TI e Diretoria podem reprocessar, atribuir, retirar ou reassumir tarefas pelos controles do cartão. Keyusers podem usar “Coloque REV-27 em To fix porque o filtro de período está incorreto”. O motivo entra no histórico e acompanha a correção. O quadro atualiza a cada quatro segundos. A área dos logs operacionais de agentes mantém os últimos sete dias, com histórico de tarefas e runs preservado.

O quadro em [`Hub.tsx`](portal/src/Hub.tsx) e [`views.css`](portal/src/views.css) tem altura responsiva limitada por `clamp(290px, 58vh, 640px)`. O contêiner externo rola no eixo horizontal. A lista de cartões de cada coluna tem rolagem vertical independente. Sobre o cabeçalho, a roda do mouse move o quadro na horizontal. A rolagem horizontal nativa do trackpad, o zoom com Ctrl, toque e foco por teclado seguem os controles do navegador. A visualização em lista está disponível.

### Fluxo validado com uma funcionalidade nova

Na REV-27, o pedido de uma nova aba de **Conferência de notas** foi planejado e aprovado no chat do Financeiro. O Dev escreveu `conferencia.js` dentro do manifesto, comparando o CSV ao espelho pela chave filial, nota e série e conferindo valores inteiros em centavos. A tela reutiliza os componentes de upload, tabela e botão. O programa implementa o comportamento de **Mostrar divergências** e **Mostrar todos**.

O Playwright confirmou **Conferido**, **Divergente** e **Não localizada**, os dois botões, o recorte por filial e período, a rejeição de CSV inválido e a proteção de acesso por área. A GitHub App integrou o PR após o CI e a verificação do push na `main` liberou a aplicação no portal local. Esse mecanismo publica dentro do sandbox. O deploy de um artefato para `portal-hml` é uma etapa da arquitetura proposta para a Okubo. [REV-27](https://github.com/ZagoXD/enterprise-agent-platform/pull/11) · [Evidências](docs/test-report.md)

## Demonstração em modo mock

1. Entre como `comercial.keyuser`. No **Chatbot**, pergunte “Quantas notas fiscais foram emitidas hoje na filial 01?”. Confira a fonte SF2, os filtros e o total no cartão.
2. Peça “Quero um dashboard das notas fiscais em tempo real com filtro de filial e gráfico diário”. Revise o rascunho e confirme com “Gostei, pode implementar”.
3. Em outra janela privada, entre como `compras.keyuser`. Peça “Quero exportação Excel de pedidos de compra” e confirme. Abra o **Development Hub** nas duas sessões para acompanhar o trabalho.
4. Consulte a linha do tempo do cartão e o painel de workers em TI. O selo **MOCK** indica a simulação do provedor e da publicação. A contagem vem do ERP local.
5. Com uma tarefa em **Done**, aplique o artefato em um checkout local de demonstração. O script cria uma origem Git local e faz um `git pull --ff-only` no checkout. Use um diretório de saída novo.

```powershell
pwsh -NoProfile -File workers/mock-publish.ps1 -TaskId <UUID> -Username comercial.keyuser -OutputDirectory workspaces/pull-demo
# Na pasta workspaces/pull-demo/portal-checkout, com Node 24:
cd workspaces/pull-demo/portal-checkout/portal
npm ci
npm run dev
```

Abra o endereço do Vite informado no terminal. O Vite encaminha chamadas de API ao serviço em execução na porta 8080. No Comercial, abra **Dashboard de notas fiscais**, altere os filtros e acompanhe a atualização automática. Para Compras, aplique a tarefa da área em seu próprio checkout e abra **Exportação Excel**.

Em GitHub real, o agente publica a mudança revisada pelo gateway. Depois de **Done**, rode `git pull --ff-only origin main` e execute o comando `up` para reconstruir o portal com os volumes preservados.

## OpenAI e GitHub

As duas chaves do sandbox ficam no arquivo **`.env` na raiz do repositório**, ao lado de `compose.yaml`. Preencha `OPENAI_CHAT_API_KEY` para o portal e `OPENAI_AGENTS_API_KEY` para os workers que consultam o modelo.

```dotenv
LLM_MODE=real
OPENAI_CHAT_API_KEY=
OPENAI_AGENTS_API_KEY=
OPENAI_CHAT_MODEL=gpt-6-luna
OPENAI_CHAT_ANALYSIS_MODEL=gpt-6.2-sol
CHAT_ANALYSIS_REASONING_EFFORT=medium
CHAT_COMPACTION_LLM=true
OPENAI_SPEC_MODEL=
SPEC_REASONING_EFFORT=medium
OPENAI_DEV_MODEL=gpt-6.2-sol
DEV_REASONING_EFFORT=high
OPENAI_QA_MODEL=gpt-6.2-sol
QA_REASONING_EFFORT=high
```

Desses parâmetros, o chat usa `gpt-6-luna` com esforço `none` na conversa normal e na configuração de compactação por LLM. Análises conversacionais usam `gpt-6.2-sol` com esforço `medium` e a mesma chave do chat. Defina `OPENAI_CHAT_ANALYSIS_MODEL=` explicitamente para manter um único modelo no chat. A especificação herda `gpt-6.2-sol` do Dev quando `OPENAI_SPEC_MODEL` está vazio, com esforço `medium`. O Dev usa `gpt-6.2-sol` com esforço `high`. Em extensões geradas, o QA é determinístico e dispensa chamadas ao LLM. `OPENAI_QA_MODEL` e o esforço `high` ficam disponíveis no caminho legado de revisão do catálogo. Após editar o arquivo, rode `up` e `preflight`. O preflight valida o acesso aos modelos configurados sem gerar respostas.

| Configuração | LLM_MODE | GITHUB_MODE |
| --- | --- | --- |
| Demonstração | mock | mock |
| Chatbot e revisão OpenAI | real | mock |
| GitHub App com agentes simulados | mock | real |
| Integrações reais | real | real |

Crie e instale uma GitHub App privada exclusivamente no repositório de teste. Configure o PEM fora do checkout, o ruleset da `main` e os campos `GITHUB_*`. A configuração de exemplo permite merge automático de extensões geradas de baixo risco com `AUTO_MERGE_GENERATED_APPS=true`. Com `false`, um administrador autoriza o SHA revisado pelo Development Hub. Nos dois casos, a App segue as proteções do GitHub. [Guia da GitHub App](docs/github-app.md)

## Testes

```powershell
./scripts/sandbox.ps1 test
pwsh -NoProfile -File workers/check-sandbox.ps1
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cd portal
npm ci
npm run lint
npm test
npm run build
npx playwright install chromium
npm run test:e2e
```

O CI inclui testes do portal, contratos PostgreSQL, Playwright, execução das extensões e verificação das receitas legadas. A edição por agentes usa o contrato de extensões da área. A execução de código no checkout do portal corporativo e o deploy de homologação são itens da migração. [Evidências de validação](docs/test-report.md) · [Operação local](docs/operacao.md)

## Repositório

| Caminho | Conteúdo |
| --- | --- |
| `backend/` | Rust e Axum, sessão, playbook, storage, OpenAI, fila e GitHub |
| `portal/` | React, TypeScript, Vite, Tailwind e páginas setoriais |
| `mcp/` | Servidor privado Streamable HTTP e adaptador ERP de leitura |
| `infra/postgres/` | Bancos, papéis e seeds do ERP |
| `portal/extensions/` | Manifestos e programas de área integrados |
| `workers/` · `skills/` | Políticas, contratos do executor, verificador isolado e publicação Git local |
| `tests/` · `.github/workflows/` | Testes HTTP e pipeline |

A reprodução do esquema ERP é conceitual. Antes de usar dados corporativos, siga o [checklist de migração](docs/migracao.md).
