# Extensões de dados

O gateway publica a definição aprovada e os SELECTs compilados em `<área>/<id-da-tarefa>.json`. O CI confere o caminho, o formato e o SQL, e executa as consultas contra o espelho de demonstração.

O deploy inclui os arquivos integrados. O portal consulta o PostgreSQL espelho com acesso somente leitura e aplica as permissões de área e filial da sessão.
