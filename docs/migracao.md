# Migração para o portal da Okubo

O sandbox validou a criação de uma extensão setorial por agentes até o PR, merge e publicação local. Na Okubo, use essa experiência para organizar o portal em módulos de código e levar cada entrega até uma versão verificada em `portal-hml`. Adapte o desenho ao repositório e à infraestrutura existentes. O [prompt de implementação](prompt-migracao-okubo.md) cobre a execução em uma sessão de trabalho com acesso aos dois projetos.

## Módulos de código e playbook

- **Um identificador estável por área.** Registre no código o ID que liga área, rotas, navegação, permissões, módulos e arquivos. Cada área declara suas telas, ações, configurações e, quando necessário, rotas de backend. Reutilize o layout, a paleta, as tabelas, o upload, os filtros e os botões do design system. Mantenha as URLs atuais compatíveis durante a migração.
- **Funcionalidades no repositório.** Crie ou migre uma área piloto usando o padrão da stack existente. Derive caminhos editáveis do módulo e da origem do card com uma política aplicada pelo orquestrador, pelo CI e pelo gateway. O Dev pode ler o repositório para encontrar padrões e reaproveitar componentes, e escrever código da área autorizada. Um ajuste local de tema, por exemplo, fica no módulo daquela área.
- **Playbook gerenciado no portal.** O cadastro de áreas e páginas de conhecimento pode continuar dinâmico. Use um vínculo explícito quando uma área do playbook corresponder a um módulo de código. A criação de uma área de conhecimento concede acesso apenas conforme as permissões daquele recurso.
- **Permissões existentes preservadas.** Mantenha o painel que informa quais usuários podem ver quais áreas. Sobre esse vínculo, derive separadamente quem pode abrir telas e ações do módulo, criar e aprovar tarefas, e administrar a fila. Valide sessões e permissões na API, inclusive quando se acessa a URL diretamente. Migre os vínculos existentes e teste com usuários com acesso a uma e a várias áreas.

| Decisão | Como aplicar |
| --- | --- |
| Leitura de dados | Permita aos keyusers todas as filiais e fontes expostas no espelho conforme a política acordada. Mantenha filtros no servidor, selecione somente os campos necessários e preserve a política dos demais papéis. |
| Escopo de edição | Calcule a área de origem a partir da sessão e do módulo. Valide todos os arquivos do diff contra o escopo autorizado. Alterações no núcleo compartilhado e nas demais áreas são de responsabilidade do fluxo de plataforma. |
| Escrita | Use uma credencial PostgreSQL de leitura para datasets e ferramentas de consulta. O fluxo setorial trabalha com SELECT no espelho. Tarefas, playbook, permissões e memória gravam no banco do portal conforme seus próprios papéis. |
| MCP | Preserve as ferramentas do chat e as autorizações do portal. Caso o portal já descubra e registre consultas no MCP, reutilize esse fluxo via API com parâmetros tipados e identidade verificada. Para construir funcionalidades, descubra os dados pelo esquema autorizado do espelho. |

## Orquestração e homologação

| Fase | Evidência exigida para avançar |
| --- | --- |
| Chat e aprovação | Rascunho dinâmico com requisitos, decisões e critérios verificáveis. Aprovação idempotente para a revisão correta e origem validada no servidor. |
| Especificação | Caminhos permitidos, arquivos de referência, fontes e campos do espelho, componentes, abordagem, riscos e validações previstas. Se o Dev devolver uma lacuna, mostre a dúvida e o plano anterior. |
| Dev e QA | Checkout isolado por tarefa, revisão e tentativa. Registre o diff, testes, build e critérios apurados com dados de HML ou fixtures. Valide responsividade e paleta conforme o impacto. Priorize verificações automatizadas e execute os testes relevantes durante o desenvolvimento para reduzir retrabalho e custo. |
| PR, CI e merge | Gate de autorização e escopo no servidor. Correlacione revisão, hash, head do PR, check obrigatório e SHA integrado. PRs e checks reprovados retornam a To fix com evidências. Respeite os rulesets. |
| Deploy de HML | A esteira confiável do repositório entrega um artefato versionado pelo SHA integrado, com o ambiente `portal-hml` e o executor de deploy definidos pelo projeto. Guarde identificador do deploy, SHA ou digest e URL. Use a versão anterior compatível para rollback. |
| Conclusão | Consulte a evidência de deploy, confirme o SHA em execução e valide saúde e um smoke test da funcionalidade. Só então marque a tarefa como concluída e devolva o link de HML no chat e no Hub. |

Modele implantação pendente, em execução, falha e homologação confirmada como etapas observáveis na fila. Retries e reprocessamentos reaproveitam o mesmo identificador da entrega e verificam o estado externo antes de publicar novamente. Um deploy reprovado permanece visível com o log sanitizado e a causa. Restrinja o pipeline criado para o piloto ao ambiente `portal-hml` e confirme quais proteções de ambiente o repositório suporta. [Ambientes no GitHub Actions](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments)

## Identidades, Vaultwarden e SSH

O sandbox fornece a [configuração local da GitHub App](github-app.md). As credenciais da Okubo e os comandos de instalação dependem da conta institucional, do host, do gerenciador de serviços e da integração de segredos já existente. Use a seguinte ordem para preparar esse runbook no projeto de destino.

| Material | Origem e destino |
| --- | --- |
| `GITHUB_OWNER`, `GITHUB_REPO`, branch base e check | Repositório e ruleset adotados para homologação. São parâmetros de configuração. |
| `GITHUB_APP_ID` e `GITHUB_INSTALLATION_ID` | O App ID vem das configurações da App. Obtenha o Installation ID na instalação selecionada ou na API de instalação autenticada. A App deve ser instalada nos repositórios usados nesse fluxo. [Tokens de instalação do GitHub](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-an-installation-access-token-for-a-github-app) |
| Chave privada da App | Gere o PEM na App institucional e guarde-o em item restrito do Vaultwarden. A identidade do gateway recebe o PEM de forma privada para emitir tokens de instalação de curta duração. [Chaves privadas de GitHub Apps](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/managing-private-keys-for-github-apps) |
| `OPENAI_CHAT_API_KEY` e `OPENAI_AGENTS_API_KEY` | Crie chaves de serviço nos projetos autorizados para chat e agentes. Guarde uma chave por item e aplique permissões e limites dos projetos. Portal e workers recebem apenas a chave de que precisam. [Gerenciamento de projetos OpenAI](https://help.openai.com/en/articles/9186755-managing-projects-in-the-api-platform) |
| MCP, banco e deploy | Catalogue o segredo do MCP, a conexão de leitura e a identidade de deploy de HML, conforme as integrações usadas. Mantenha cada segredo sob seu próprio escopo de serviço. |

Para o cadastro, execute o CLI `bw` em uma estação administrativa ou sessão SSH de administração autorizada. Ele usa HTTPS para gravar no Vaultwarden. Confirme a compatibilidade da versão do cliente com o servidor e a permissão de escrita na coleção de HML. Em um perfil CLI dedicado, configure `bw config server https://<host-do-cofre>`. Em PowerShell 7, obtenha a sessão com `$env:BW_SESSION = bw login --raw` no primeiro login ou `$env:BW_SESSION = bw unlock --raw` quando a conta já estiver autenticada. Use o ID explícito da coleção para criar ou atualizar os itens. `bw get template item`, `bw encode` e `bw create item` montam o item pelo stdin. `bw create attachment --file <caminho-privado-do-pem> --itemid <id-do-item>` é uma opção para o PEM quando suportada pelo cofre. Finalize com `bw lock` e remova a variável de sessão do processo com `Remove-Item Env:BW_SESSION`. [Vaultwarden](https://github.com/dani-garcia/vaultwarden) · [Bitwarden Password Manager CLI](https://bitwarden.com/help/cli/)

O provisionamento é uma etapa separada do cadastro no cofre. Faça o processo de deploy ou a identidade de serviço aprovada recuperar os itens e injetar segredos no serviço de HML pela integração já adotada. Se a topologia exigir um arquivo, use caminho fora do checkout, permissões restritas e montagem somente leitura para o consumidor. Os comandos PowerShell/SSH devem validar o host, executar a rotina remota de HML e retornar sucesso, falha e identificadores públicos, mantendo os valores fora de argumentos, logs, screenshots e mensagens do chat. Antes do piloto, execute preflight das credenciais e valide permissões do GitHub, modelos, leitura no espelho, saúde e SHA. A sessão de Compute Use usa uma conta do portal de HML, separada do acesso ao cofre e ao host.

## Critérios de aceite da migração

- Migrar uma área piloto para o registro de módulos e demonstrar que seus usuários mantêm os acessos existentes. Conferir navegação e API com conta também autorizada em outra área e com conta sem acesso.
- Criar no chat uma funcionalidade inédita da área, com lógica implementada pelo Dev e dados de leitura do espelho. Testar a devolução para especificação, a retomada, o To fix e a consulta de status no próprio chat.
- Verificar na interface de HML aprovada o mesmo SHA que o pipeline marcou como implantado. Exercitar um caso feliz e uma falha controlada com recuperação. Registrar links do card, PR, CI, deploy, versão e evidências.
- Testar uma conversa longa, recuperação no mesmo projeto, isolamento entre áreas e usuários, controles de memória e chat temporário. Medir uso e crescimento do banco. Deixe o armazenamento externo de histórico como etapa futura.
- Validar o Kanban por teclado, roda sobre o cabeçalho e cartões, trackpad e tela estreita. Conferir a exibição de worker, etapa, timestamps e evidências.

Use dados sintéticos ou homologados e contas sem credenciais da demonstração. Inclua revisão dos dados e permissões do espelho com os responsáveis, das políticas de uso e retenção, dos backups e do rollback.
