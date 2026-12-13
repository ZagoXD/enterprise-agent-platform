# Arquitetura e persistência

```mermaid
flowchart TD
    UI[React no navegador] --> API[Portal Rust]
    API --> PG[(portal_db)]
    API --> Chat[OpenAI Chat, opcional]
    API --> MCP[MCP privado autenticado]
    MCP --> ERP[(espelho_bi / views)]
    PG --> Spec[Especificação]
    Spec --> D[2 Devs]
    D --> QA[1 QA]
    D -->|Lacuna de especificação| Spec
    Spec --> Models[OpenAI Agents]
    D --> Models
    D --> ERP
    QA --> ERP
    API --> ERP
    QA --> GW[Gateway]
    GW --> GitHub[App, PR e Actions]
    API --> Files[Volume privado]
```

| Estado | Transição típica |
| --- | --- |
| Draft / Backlog | Proposta identificada por revisão e nonce, triagem ou dependência técnica registrada |
| Spec Queued / Specifying | Aprovação expressa, elaboração do plano ou esclarecimento da dúvida devolvida pelo Dev |
| Ready / Planning / Developing | Plano aceito, claim Dev, preparação e validação |
| QA Queued / QA Review | Leitura do artefato e verificação independente |
| Changes Requested | Feedback associado à tarefa, retorno ao Dev ou à fila de especificação |
| PR Open / CI Running | Gateway prepara e reconcilia a branch e o PR, verifica o CI |
| Merge Ready / Merging | Gate automático ou autorização TI, seguido de verificação da main |
| Done | SHA integrado e CI obrigatório concluído |
| Blocked / Failed / Cancelled | Causa e evidências na linha do tempo |

O portal conserva usuários, sessões, conversas, playbook, memória e metadados de arquivos. As revisões de tarefas guardam a especificação, a aprovação e a política. Jobs persistem tentativas, disponibilidade, lease e fencing. O Dev libera seu slot quando encaminha a tarefa ao QA. A proteção setorial fica com o orquestrador, e a publicação revalida papel, lease, revisão e hash.

As sessões usam cookie HttpOnly/SameSite e CSRF nas mutações. O cookie recebe Secure quando a URL é HTTPS. O backend valida área em cada rota e escopo ao delegar chamadas para o MCP. O segredo do MCP assina uma identidade de curta duração com as filiais permitidas. O schema ERP usa aliases de referência simplificados, chaves compostas, DATE e NUMERIC. Consultas passam por views autorizadas e devolvem valores em centavos. [MCP Streamable HTTP](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports).

O usuário de leitura ERP recebe SELECT nas views de `api` e `data_app`. O catálogo e o compilador de `data_app` atendem tanto as extensões quanto as ferramentas analíticas do MCP. O banco `espelho_bi` representa três filiais. A carga fiscal gera 18 cabeçalhos por filial por dia, com dois cancelados, um excluído e duas linhas por cabeçalho. As consultas analíticas cruzam esse universo com títulos, baixas, estoque e compras. [Cobertura do espelho](espelho-bi.md)

O playbook aprovado é buscável em português. Preferências extraídas explicitamente começam como candidatas. A confirmação controla uso subsequente em conversas da área. Uploads de CSV e XLSX armazenam objetos por UUID. Downloads passam pelo servidor e respeitam proprietário e área. O exportador grava identificadores e descrições em células de texto e valores em centavos.

## Escopo das extensões

A extensão gerada começa no chat, passa por especificação técnica e publica um manifesto versionado em `portal/extensions/<área>/<id>.json`. O Dev declara datasets, visualizações e, quando precisa de lógica própria, um programa JavaScript. A API filtra filial e período, consulta o espelho e executa a lógica da extensão com recursos limitados. O portal exibe o resultado pelos componentes compartilhados. O QA verifica identidade, consultas e execução. O gateway limita os caminhos publicados e revalida conteúdo e SHA. Após o CI do PR e da branch base, o portal libera a extensão aprovada. [Contrato de código](../skills/extension-program.md) · [README das extensões](../portal/extensions/README.md)

O catálogo legado preserva duas receitas para demonstração. A de Comercial publica um wrapper React com atualização de 30 segundos e a de Compras publica o manifesto que ativa Excel. O QA verifica artefatos fixos nesse caminho. [ADR original do catálogo](adr/001-stack-e-extensoes.md)
