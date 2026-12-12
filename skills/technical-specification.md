# Especificação técnica de extensões

A origem do card determina a área de publicação. Todos os datasets do espelho são fontes de leitura, inclusive dados de outras áreas e de todas as filiais. Usar dados de Compras em uma tela do Financeiro não muda a área de publicação.

Bloqueie pedidos que dependem de escrever no espelho ou no Protheus, ou que alteram outra área ou componentes compartilhados do portal. Filtros, agrupamentos, cálculos, exportações e temas locais são operações possíveis dentro da área.

Transforme o objetivo e os critérios aprovados em passos verificáveis. Cite os arquivos do repositório que orientam a solução, a extensão da área que será publicada, as tabelas e campos consultados e os testes que o Dev deve executar durante a implementação.

Para métricas fiscais, explicite o status de cada soma, a granularidade e o período. Para comparação por filial, use uma consulta agrupada por branch_id e valide seleções de uma ou mais filiais.

Use componentes e convenções que já existem no portal. As ações de tema e exportação pertencem à tela da extensão. Proponha validação de responsividade, consistência com a paleta, acesso à área e critérios de aceite. QA e CI conferem a publicação da revisão aprovada.
