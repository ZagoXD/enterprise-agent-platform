# Espelho BI e análises no chatbot

O Compose usa dois bancos PostgreSQL locais. O papel `portal` grava no `portal_db`, que contém usuários, chats, playbook, memória e tarefas. O papel `erp_reader` consulta `espelho_bi` por views de leitura. O papel de leitura tem transação somente leitura por padrão, timeout e acesso apenas às views autorizadas. O mesmo modelo funciona com um host de espelho separado por meio de `ERP_DATABASE_URL`. Para um checkout antigo, use [a migração pelo script](operacao.md).

## Cobertura de dados

São 28 tabelas sintéticas em `fixture`, incluindo filiais, e 18 views autorizadas em `data_app`. O seed cobre aproximadamente 450 dias em três filiais e mantém cancelamentos, exclusão lógica, valores em centavos e relacionamentos que permitem comparar emissão, vencimento e baixa. O volume é pequeno por projeto, com limite de 1 GB na rotina de carga. Os aliases e campos abaixo são recortes inspirados no Protheus para exercitar análise. Os metadados e regras do ERP real devem ser mapeados na Okubo.

| Domínio | Famílias e vínculos exercitados |
| --- | --- |
| Cadastros e condições | SA1 clientes, SA2 fornecedores, SA3 vendedores, SA4 transportadoras, SB1 produtos, SBM grupos, DA1 preço de referência, SE4 condições de pagamento |
| Vendas | SC5 e SC6 para pedidos e itens, SF2 e SD2 para notas e itens. O vínculo entre pedidos, notas e clientes usa filial, número e as partes adicionais da chave quando aplicáveis. Canceladas e excluídas ficam fora do faturamento de itens. |
| Compras | SC1 solicitações, SC8 cotações e SC7 pedidos. SF1 e SD1 registram recebimentos e devoluções sintéticas. Itens de recebimento mantêm pedido, fornecedor e prazo em dias. Uma cotação equivale a uma oferta. |
| Financeiro | SE1 títulos a receber, SE2 a pagar, SE5 baixas, SED natureza. Títulos e baixas são ligados por filial, tipo e referência do documento. O fluxo de caixa realizado usa data de baixa e sinal de entrada ou saída. |
| Estoque e custos | SB2 posição sintética atual, SD3 movimentos, itens de saída com custos de demonstração. A margem de itens é faturamento menos o custo informado antes de devoluções. |
| Fiscal e contábil | SF3 e SF4 para documentos e operações fiscais, CT2 e CTT para lançamentos sintéticos e centros de custo. Os registros foram criados para testes analíticos. |

Os recortes vêm de [DDL e views](../infra/postgres/06-bi.sql), [seed financeiro e comercial](../infra/postgres/07-bi-seed.sql) e [cadastro de datasets e compilador](../mcp/src/mirror.rs). Os fixtures locais são atualizados por seed. O horário exibido no chat é o horário em que a consulta foi executada.

## Consulta conversacional

1. O backend escolhe Luna para perguntas comuns ou Sol para sinais de investigação e relações, com a mesma chave de chat. O seletor usa o texto da mensagem, e perguntas como “E por quê?” podem usar Sol com o contexto do chat anterior. Os modelos podem ser conferidos no preflight.
2. O MCP fornece `explore_erp_schema` para índice e colunas e `query_erp_mirror` para consultas com campos e agregações tipados. A sessão assinada e o MCP validam as filiais. As ferramentas genéricas são oferecidas aos keyusers e administradores. Os demais usuários continuam com as ferramentas permitidas da área.
3. O executor aceita até 400 dias por recorte analítico, limita a consulta a 3 segundos e devolve até 50 linhas ou cerca de 6 KiB de dados, indicando quando o retorno é parcial. O modelo pode usar até seis ferramentas por turno no modo de análise e até três no modo simples. O chat registra nas respostas as fontes, datas e filiais consultadas.
4. Para medir a relação entre faturamento e caixa, consulte vendas emitidas pela data de emissão, títulos pela data de vencimento e baixas pela data de pagamento. Os três indicadores têm vínculos e competências diferentes. Verifique comparações e variações em dados da mesma filial e informe o recorte usado em cada número.

## Perguntas para o piloto

- “Quantas notas fiscais válidas foram emitidas hoje na filial 01?”
- “Como faturamento, contas a receber e entradas de caixa se relacionam na filial 02? Use os últimos 30 dias completos e mostre o valor de cada indicador.”
- “E por quê? No mesmo recorte, investigue se os atrasos de baixa e as devoluções ajudam a explicar a diferença. Separe o que os dados demonstram das hipóteses.”
- “Cruze pedidos de compra e recebimentos na filial 02. Quais fornecedores tiveram maior prazo médio de entrega e quantos itens você usou para comparar?”

Os testes de contrato consultam o MCP e comparam o total com um SELECT independente. Eles também verificam filial negada, papel restrito e retorno parcial. Para avaliar o roteamento em modo real, use o navegador, confira os modelos no chat e compare os resultados com o espelho para o mesmo recorte. A tabela de uso `llm_usage` registra modelo, tokens e custo calculado sem expor as chaves.
