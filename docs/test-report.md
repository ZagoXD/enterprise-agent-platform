# Relatório de validação

## Espelho BI e análise conversacional em 13/12/2026

| Verificação | Evidência |
| --- | --- |
| Instalação e migração | Inicialização limpa do PostgreSQL e atualização do sandbox existente. O identificador interno do espelho permaneceu o mesmo ao mudar o nome para `espelho_bi`. Os 25 cards e as 31 conversas anteriores permaneceram no `portal_db` antes dos testes de navegador. O espelho local ficou em cerca de 56 MB, com 28 tabelas sintéticas e 18 views analíticas. |
| Privilégios e filtros | Papéis separados, sem permissão de conexão cruzada. Confirmados SELECT no espelho, ausência de privilégios de escrita e resposta HTTP 403 para uma filial fora do escopo pela API do portal. |
| Contagem pelo Luna | Como keyuser do Financeiro, o chat consultou a SF2 e informou 15 notas fiscais válidas do dia na filial 01, quantidade confirmada por consulta independente. |
| Relação entre faturamento e caixa pelo Sol | Na mesma conversa, para a filial 02 de 13/11 a 12/12/2026, o chatbot retornou R$ 125.345,25 de faturamento, R$ 112.334,10 de entradas de caixa e 27 títulos pagos em atraso com vencimento no recorte. Os três valores bateram com SELECTs independentes. O chat explicou as competências diferentes de emissão, vencimento e baixa. |
| Seguimento no mesmo chat | O Sol conservou a filial e o período e apurou R$ 291,87 de devoluções registradas no recorte. A resposta distinguiu ajuste de faturamento de efeito observado sobre o caixa. |
| Segundo domínio | Como keyuser de Compras, o Sol cruzou recebimentos com pedidos e identificou F005 com o maior prazo médio de 9 dias sobre 30 itens da filial 02, confirmado no espelho. |
| Regressões | Formatação Rust, Clippy, testes do workspace, lint, testes do portal, build e validação das quatro extensões publicadas. O CI também inclui o contrato MCP sobre PostgreSQL, com leitura analítica, autorização e limite de linhas. |

As quatro perguntas em Playwright consumiram **US$ 0,074707** na estimativa de tarifas registrada em `llm_usage`, em 19 chamadas ao provedor, incluindo o uso de ferramentas. O teste foi executado com teto interno diário de US$ 5 e as chaves já configuradas.

## Fluxo com provedores reais em 12/12/2026

| Verificação | Evidência |
| --- | --- |
| Chat, Especificação e Dev | Playwright usou `financeiro.keyuser` para criar e aprovar o rascunho da REV-27 e consultar o andamento. A especificação e o Dev usaram OpenAI no modo real. Na primeira tentativa o Dev solicitou esclarecimento sobre as filiais. Após atualização do contrato, o card foi reenfileirado pela interface de TI. |
| Implementação inédita | O Dev escreveu `conferencia.js` no manifesto do Financeiro, cruzando chave composta e centavos com SELECT no espelho. A conferência do SHA-256 confirmou os mesmos bytes no artefato aprovado pelo QA e no commit integrado. |
| GitHub App e Actions | A App abriu e integrou o [PR da REV-27](https://github.com/ZagoXD/enterprise-agent-platform/pull/11) depois do [CI do PR](https://github.com/ZagoXD/enterprise-agent-platform/actions/runs/49012878624). O Hub marcou Done após o [CI do push na main](https://github.com/ZagoXD/enterprise-agent-platform/actions/runs/49013884612). O chat informou a conclusão e mostrou o link publicado. |
| Navegador no portal local | Playwright confirmou os três estados com notas sintéticas, incluindo divergência de R$ 1,23, filtro e restauração de linhas, validação de CSV, recorte de filiais, aviso de consulta incompleta, acesso negado a outra área e viewport de 390 px. |
| Retorno automático para Especificação | Um teste de integração em PostgreSQL isolado reproduziu a devolução do Dev e conferiu que a Especificação recebe o motivo e o plano anterior e que o Dev recebe o plano corrigido. [PR da correção](https://github.com/ZagoXD/enterprise-agent-platform/pull/10) |

A publicação observada foi no portal local. O deploy de homologação corporativo permanece no [plano de migração](migracao.md).

## Suíte de demonstração em 11/12/2026

Ambiente local no fuso America/Sao_Paulo. Rust 1.99.1, Node 24, Docker Desktop 4.70.0, Compose 5.1.2, PostgreSQL 16.16 e Redis 7.

| Verificação | Evidência |
| --- | --- |
| Formatação, Clippy e unidade Rust | `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings` e `cargo test --locked --workspace`. Sete testes de unidade passaram. |
| Contrato MCP e PostgreSQL | Oito ferramentas em Streamable HTTP, isolamento por área e filial, filtros tipados, contagem SF2, valores em centavos e papel de leitura. Datas injetadas e timestamp no fuso de São Paulo. |
| Fila e recuperação em PostgreSQL | Aprovação dupla cria um job. Dois Devs, um QA e exclusão por área. Lease vencido impede conclusão antiga. QA devolve artefato defeituoso e aprova o corrigido. Revogação, cancelamento e CI/merge simulado. |
| Verificador isolado | `workers/check-sandbox.ps1` verificou UID não privilegiado, rede desabilitada, capabilities vazias, filesystem somente leitura, ausência de segredos e validação de artefatos fixos. |
| Arquivos e gateway | Testes unitários verificaram planilha, tratamento de fórmulas, conteúdo e destino do artefato aprovado. |
| Adaptadores HTTP | OpenAI simulado respondeu 429, depois 502 e por fim enviou SSE. GitHub simulado passou com o head e job esperados e rejeitou conclusão neutra. |
| Fluxo do portal por HTTP | `pwsh -File scripts/sandbox.ps1 test` passou com login, CSRF, 15 notas válidas, MCP, Excel, arquivos privados, memória e duas aprovações simultâneas para a mesma revisão. COM-1 chegou a `DONE` após uma reprovação de QA e CPS-2 chegou a `DONE` na primeira rodada. |
| Frontend e Playwright | Lint, build e cinco testes unitários passaram. Três cenários de navegador confirmaram MCP/403, Comercial e Compras em sessões distintas e memória/arquivos. |
| Git pull e novo build | O `git pull --ff-only` local trouxe o wrapper React de Comercial e o manifesto de Compras. O checkout de demonstração `35818d43d24b4146cad12e62d53936065b112017` compilou com ambos os artefatos. |
| Navegador com extensões | O dashboard passou de 15 para 16 notas no polling de 30 segundos após inclusão sintética. O teste removeu a nota temporária, baixou Excel em Compras e confirmou bloqueio de Comercial e da tarefa para RH. |

Os contratos com PostgreSQL podem ser executados com `cargo test -p enterprise-mcp --test http_contract -- --ignored` e `cargo test -p enterprise-portal workflow_database_mock -- --ignored`. Use `MCP_TEST_DATABASE_URL` em uma base ERP inicializada e `HUB_TEST_DATABASE_URL` em um banco de teste dedicado e vazio. Nunca use o banco do portal para executar este último teste.

Para repetir o navegador com extensões, execute `npm --prefix portal run test:e2e -- -g 'renders the dashboard'` com `E2E_URL` apontando para o build com os dois artefatos e `E2E_EXTENSIONS=1`. Configure `E2E_MUTATE_FIXTURE=1` somente sobre o Compose sintético de teste para validar o refresh real com uma nota temporária.

Essa suíte de demonstração usa adaptadores simulados e duas receitas fixas. Os testes de isolamento nela exercitam o verificador local das receitas. O Redis foi validado por prontidão e a fila usa PostgreSQL. Consulte [arquitetura](arquitetura.md) e [ADR](adr/001-stack-e-extensoes.md).
