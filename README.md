# Enterprise Agent Platform — Sandbox

Portal corporativo, chatbot com MCP e fila de desenvolvimento com dois workers Dev e um QA. A demonstração usa dados sintéticos e PostgreSQL local.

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
| `comercial.keyuser` | Comercial e filial 01 |
| `compras.keyuser` | Compras e filiais 01–02 |
| `rh.keyuser` | RH e filial 01 |
| `comercial.employee` | Comercial, como funcionário |
| `ti.admin` / `direcao.admin` | Administração e todas as áreas e filiais |

As 15 áreas incluem uma conta `<area>.employee` e uma conta `<area>.keyuser`. O comando `down` preserva PostgreSQL e uploads. [Operação local e diagnóstico](docs/operacao.md).

Com OpenAI em modo real, peça “Pode gerar o rascunho da tarefa para eu analisar?” após discutir os requisitos. Revise o cartão e clique em **Aprovar e executar**. O Dev implementa a extensão de dados consultando o espelho PostgreSQL. Com GitHub em modo real, o gateway abre o PR, verifica os checks e integra sob as regras da main. A nova aba aparece na área após a confirmação do merge. Use **Publicar para TI** no Hub quando quiser triagem humana.

## Demonstração em modo mock

1. Entre como `comercial.keyuser`. No **Chatbot**, pergunte “Quantas notas fiscais foram emitidas hoje na filial 01?”. Confira a fonte SF2, os filtros e o total no cartão. A filial 02 fica fora do escopo da conta.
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

## Orquestração

```mermaid
flowchart LR
    Chat[Chatbot] --> Draft[Rascunho e confirmação]
    Draft --> Ready[Fila persistente]
    Ready --> Dev[2 Devs]
    Dev --> QA[1 QA]
    QA -->|Correções| Ready
    QA --> CI[Publicação e CI do PR]
    CI --> Merge[Gate de merge]
    Merge --> Main[CI da main]
    Main --> Done[Done]
```

O PostgreSQL mantém revisões, eventos, jobs, leases e aprovações. Um bloqueio por área acompanha a tarefa durante desenvolvimento e revisão. Cada claim recebe um identificador que torna resultados de leases vencidos inválidos. O QA valida o conteúdo aprovado do catálogo, registra sua decisão e devolve desvios ao Dev dentro do limite de ciclos. Redis é verificado na prontidão da pilha. O agendamento durável usa PostgreSQL.

Dev e QA processam receitas autorizadas de Dashboard e Excel. No modo real, a OpenAI revisa o plano e o artefato com saída estruturada. O catálogo confiável determina o artefato publicado, aceito somente se corresponder ao conteúdo canonizado. O gateway usa uma GitHub App própria, confere SHA, check e revisão, e serializa o merge. [Arquitetura e estados](docs/arquitetura.md).

## OpenAI e GitHub

As duas chaves ficam no arquivo **`.env` na raiz do repositório**, ao lado de `compose.yaml`. Crie projetos separados para o Chatbot e para Dev/QA. Coloque a chave de cada projeto na linha correspondente:

```dotenv
LLM_MODE=real
OPENAI_CHAT_API_KEY=
OPENAI_AGENTS_API_KEY=
OPENAI_CHAT_MODEL=gpt-6-luna
OPENAI_DEV_MODEL=gpt-6.2-sol
OPENAI_QA_MODEL=gpt-6.2-sol
```

A primeira chave chega ao processo do portal. A segunda é compartilhada pelos processos Dev e QA. O modo mock funciona com as chaves vazias. Após editar o arquivo, rode `up` e `preflight`. O preflight consulta os modelos disponíveis sem gerar respostas. Caso a conta use outros modelos, informe os identificadores acessíveis aos respectivos projetos. [Catálogo de modelos OpenAI](https://developers.openai.com/api/docs/models).

| Configuração | LLM_MODE | GITHUB_MODE |
| --- | --- | --- |
| Demonstração | mock | mock |
| Chatbot e revisão OpenAI | real | mock |
| GitHub App com agentes simulados | mock | real |
| Integrações reais | real | real |

Crie e instale uma GitHub App privada exclusivamente no repositório de teste. Configure o PEM fora do checkout, o ruleset da `main` e os campos `GITHUB_*` seguindo o guia. O modo real deixa o merge automático desativado por padrão e oferece aprovação de TI no Development Hub. A app continua sujeita às proteções do GitHub. O preflight verifica acesso a repositório, workflow e ruleset. [Guia da GitHub App](docs/github-app.md).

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

Consulte [evidências de validação](docs/test-report.md) e [operação local](docs/operacao.md). Os testes de isolamento testam o verificador de receitas com contêiner limitado. A edição autônoma de código, o terminal genérico de agentes e o deploy corporativo ficam fora deste MVP de catálogo.

## Repositório

| Caminho | Conteúdo |
| --- | --- |
| `backend/` | Laravel Rust 0.3.0 e Axum, sessão, playbook, storage, OpenAI, fila e GitHub |
| `portal/` | React, TypeScript, Vite, Tailwind e páginas setoriais |
| `mcp/` | Servidor privado Streamable HTTP e adaptador ERP de leitura |
| `infra/postgres/` | Bancos, papéis e seeds do ERP |
| `workers/` · `skills/` | Políticas, verificador isolado e publicação Git local |
| `tests/` · `.github/workflows/` | Testes HTTP e pipeline |

A reprodução do esquema ERP é conceitual. Antes de usar dados corporativos, siga o [checklist de migração](docs/migracao.md).
