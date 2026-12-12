# Desenvolvimento do Sandbox

- Use somente dados sintéticos. As tabelas ERP são consultadas pelas ferramentas MCP e pelo papel de leitura. Preserve filtros de área, filial e período.
- O portal, a sessão, a fila, a integração GitHub e o MCP são código confiável. Uma tarefa setorial só recebe os caminhos aprovados no catálogo. Alterações nesse catálogo passam por revisão humana.
- Consulte [política dos agentes](skills/development.md), [arquitetura](docs/arquitetura.md) e [operação](docs/operacao.md).
- Registre a revisão, o hash do artefato, critérios, validações efetivamente executadas e motivo de bloqueio. QA compara o resultado à política antes de encaminhar a publicação.
- Preserve arquivos de configuração locais e volumes. Use o script de Git local para demonstração e o gateway para tarefas autorizadas.
- Rode Rust fmt, Clippy e testes, além de lint, testes e build do portal. Consulte o relatório quando alguma verificação depender de serviços externos.
