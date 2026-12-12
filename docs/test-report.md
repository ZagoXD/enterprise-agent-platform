# Relatório de validação

Data da execução local: 11/12/2026, America/Sao_Paulo. Rust 1.99.1, Node 24, Docker Desktop 4.70.0, Compose 5.1.2, PostgreSQL 16.16 e Redis 7.

| Verificação | Evidência |
| --- | --- |
| Formatação, Clippy e unidade Rust | `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings` e `cargo test --locked --workspace`. |
| Contrato MCP e PostgreSQL | Oito ferramentas em Streamable HTTP, isolamento por área e filial, filtros tipados, contagem SF2, valores em centavos e papel de leitura. Datas injetadas e timestamp no fuso de São Paulo. |
| Fila e recuperação em PostgreSQL | Aprovação dupla cria um job. Dois Devs, um QA e exclusão por área. Lease vencido impede conclusão antiga. QA devolve artefato defeituoso e aprova o corrigido. Revogação, cancelamento e CI/merge simulado. |
| Verificador isolado | `workers/check-sandbox.ps1` verificou UID não privilegiado, rede desabilitada, capabilities vazias, filesystem somente leitura, ausência de segredos e validação de artefatos fixos. |
| Arquivos e gateway | Testes unitários verificaram planilha, tratamento de fórmulas, conteúdo e destino do artefato aprovado. |

Os contratos com PostgreSQL podem ser executados com `cargo test -p enterprise-mcp --test http_contract -- --ignored` e `cargo test -p enterprise-portal workflow_database_mock -- --ignored`. Use `MCP_TEST_DATABASE_URL` em uma base ERP inicializada e `HUB_TEST_DATABASE_URL` em um banco de teste dedicado e vazio. Nunca use o banco do portal para executar este último teste.

## Integrações com credenciais

A suíte roda sem chaves da OpenAI e sem instalação GitHub App. Preflight dos provedores, inferência paga, PR via App e merge de um PR real exigem credenciais do titular. O gateway real foi compilado e a validação do manifesto tem teste unitário. O caminho autenticado da GitHub App e respostas pagas não foram exercitados.

## Escopo de validação

Dev/QA processam duas receitas fixas. O isolamento medido é o verificador local dessas receitas. O fluxo não inclui edição livre, shell de agentes, webhook nem rebase automático. O Redis foi validado por prontidão; o sistema usa PostgreSQL na fila. Consulte [arquitetura](arquitetura.md) e [ADR](adr/001-stack-e-extensoes.md).
