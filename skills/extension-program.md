# Código das extensões da área

O Dev pode escrever e reorganizar código JavaScript da própria extensão. Preserve os componentes, ações e recursos existentes quando atenderem ao critério. Procure primeiro no manifesto publicado, nos componentes compartilhados e nas demais extensões da área. Use funções compartilhadas para evitar duplicar títulos, tabelas, botões e lógica.

O campo `program` contém `files` com nome `.js` e fonte, na ordem de carregamento. Use funções e componentes auxiliares em arquivos separados apenas quando isso melhorar a leitura. O último arquivo deve definir `function render({datasets, upload, filters, action}, ui)`. Retorne um array de seções com `ui.text(título, texto)` ou `ui.table(título, colunas, linhas)`. As colunas e células são strings. As funções criadas pela própria extensão podem combinar e transformar os componentes. As visualizações declarativas existentes também podem ser usadas no mesmo manifesto.

Os datasets vêm de consultas somente leitura com filtros aplicados no servidor. Crie toda a lógica de negócio da extensão em JavaScript, como localizar registros, normalizar campos, agrupar, conferir valores e gerar os estados da tela. O código não recebe conexão, credenciais, sistema de arquivos ou rede.

Para upload de CSV, declare `upload_label` e `sample_csv`. O portal usa seu seletor de arquivos compartilhado e disponibiliza o arquivo como `upload`, um array de objetos com cabeçalhos e valores em string. O CSV permanece em memória durante o uso da tela. O código implementa o significado das colunas, os critérios de comparação e as mensagens de resultado. Trate a tela antes do upload e inclua um CSV sintético pequeno que exercite a execução no QA. Sem upload, use null nos dois campos.

Para criar uma ação da área, associe o botão compartilhado à seção com `ui.withButtons(section, ui.button("id", "Rótulo"))`. Mantenha o ID estável, em minúsculas, e único na tela. O portal envia o ID clicado no campo `action`. O código da área decide o comportamento e devolve a nova visualização. Exponha no estado inicial, com a mesma entrada, todas as ações que o usuário puder escolher.
