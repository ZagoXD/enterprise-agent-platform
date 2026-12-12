# Extensões de dados

O gateway publica a definição aprovada e os SELECTs compilados em `<área>/<id-da-tarefa>.json`. O CI confere o caminho, o formato e o SQL, e executa as consultas contra o espelho de demonstração.

O deploy inclui os arquivos integrados. A área do diretório determina onde a extensão pode ser publicada. O PostgreSQL espelho é somente leitura e o portal aplica o filtro de filiais da sessão à consulta. Keyusers podem selecionar qualquer conjunto de filiais. A definição pode incluir indicadores, barras, pizza, tabelas, impressão para PDF, Excel e tema local, além de indicar uma tela de dados editável da área.

Fluxos com regras próprias podem incluir código JavaScript e compor componentes do portal. O programa recebe apenas os dados autorizados e, quando configurado, linhas do CSV de entrada. O Dev e o QA executam a função de renderização e o caso sintético de upload incluído no manifesto.
