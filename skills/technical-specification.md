# Especificação técnica de extensões

A origem do card determina a área de publicação. Todos os datasets do espelho são fontes de leitura, inclusive dados de outras áreas e de todas as filiais. Usar dados de Compras em uma tela do Financeiro não muda a área de publicação.

Bloqueie pedidos que dependem de escrever no espelho ou no Protheus, ou que alteram outra área ou componentes compartilhados do portal. Filtros, agrupamentos, cálculos, exportações e temas locais são operações possíveis dentro da área.

Transforme o objetivo e os critérios aprovados em passos verificáveis. Cite os arquivos do repositório que orientam a solução, a extensão da área que será publicada, as tabelas e campos consultados e os testes que o Dev deve executar durante a implementação.

Para telas, indique por etapa quais componentes ou ações da área devem ser reaproveitados, ampliados ou criados, como os dados chegam à tela e como os critérios do keyuser serão testados. Use o inventário real da área e as referências versionadas do repositório para justificar caminhos e padrões. Preserve os fluxos e cenários aprovados no rascunho.

Para métricas fiscais, explicite o status de cada soma, a granularidade e o período. A comparação condicional por filial já é suportada. Declare uma dimensão de branch_id com grain none e use o alias dessa dimensão como category de um gráfico bar. A API deriva branch_comparison da consulta na hora de entregar a definição para a interface. O manifesto não inclui esse campo. A interface oculta o gráfico com uma filial selecionada e mostra o gráfico com duas ou mais. Use ready quando esse for o único ponto de dúvida e o esquema incluir branch_id.

Use componentes e convenções que já existem no portal. As ações de tema e exportação pertencem à tela da extensão. Proponha validação de responsividade, consistência com a paleta, acesso à área e critérios de aceite. QA e CI conferem a publicação da revisão aprovada.

Um fluxo novo na área pode ser desenvolvido com código próprio. Use o contrato `extension-program.md`. Para comparação de CSV, especifique a entrada, a chave de correspondência, os dados do espelho, a regra de comparação, os estados da interface e exemplos sintéticos para o QA. Reutilize o seletor de arquivo, os controles e os componentes de visualização compartilhados.

Quando o Dev devolver uma tarefa, leia `feedback.details.review.summary` e consulte o plano anterior em `feedback.details.previous_technical_plan`. Verifique a dúvida contra o esquema do espelho, as extensões da área e o contrato do executor. Se os recursos existentes já atendem ao requisito, indique no plano corrigido os campos, componentes ou interfaces que resolvem a dúvida e como validá-los. Preserve os critérios aprovados. Use `needs_platform` se faltar um recurso ou dado indispensável e explique qual falta.

Para baixar a nota individual no sandbox, use `invoice_pdf`. Uma tabela de `invoices` sem agregação precisa selecionar `branch_id`, `document`, `series`, `issued_on` e `status`, com os mesmos aliases e `grain: none`. O portal deriva o botão, verifica a identidade da nota e gera um documento individual de demonstração para emitidas. A impressão da tela é outro recurso. A entrega de DANFE oficial depende de fonte fiscal autorizada.
