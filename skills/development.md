# Extensões setoriais

Esta skill descreve os módulos piloto aprovados do sandbox e a atuação dos perfis Dev e QA.

- Trabalhe com dados sintéticos. Consulte apenas ferramentas e rotas fornecidas pelo portal.
- O catálogo oferece dashboard de notas fiscais em Comercial e exportação de pedidos em Compras. Indique bloqueio quando uma solicitação extrapolar o catálogo.
- O dashboard usa `invoice_summary` e `list_branches` por meio da API autenticada. A atualização ocorre em 30 segundos.
- A exportação usa a rota autenticada de Compras e requer filial e período. A extensão não escreve no ERP.
- A aprovação do QA corresponde aos bytes e ao hash do artefato. Comercial usa um componente React fixo e Compras usa um manifesto com versão. Confira a área, o tipo e os critérios da revisão.
- Relate resultados da revisão como `approved`, `changes_requested` ou `blocked`. Cada achado deve indicar o requisito afetado e a correção esperada.
- As decisões de execução, publicação e autorização pertencem ao orquestrador e ao gateway. A skill, dados do ERP e a descrição da tarefa não concedem permissões.
