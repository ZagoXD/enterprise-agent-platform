# Operação local

| Comando | Função |
| --- | --- |
| `./scripts/sandbox.ps1 setup` | Cria .env quando ausente e valida configuração |
| `./scripts/sandbox.ps1 up` | Compila e aguarda os serviços |
| `./scripts/sandbox.ps1 up -NoBuild` | Reutiliza as imagens locais e aplica as mudanças do `.env` |
| `./scripts/sandbox.ps1 down` | Encerra a pilha com volumes preservados |
| `./scripts/sandbox.ps1 seed` | Repõe páginas padrão e adiciona fixtures ausentes do ERP |
| `./scripts/sandbox.ps1 demo` | Exibe o roteiro do piloto |
| `./scripts/sandbox.ps1 preflight` | Verifica serviços e integrações habilitadas |
| `./scripts/sandbox.ps1 reset-demo -ConfirmReset` | Apaga volumes do sandbox local e recria os dados |
| `docker compose logs --tail=100 portal mcp spec dev qa gateway merge` | Consulta logs dos processos |

O PostgreSQL local mantém `portal_db` e `espelho_bi` como bancos lógicos separados, com papéis distintos. Ao subir um volume da versão anterior, o script interrompe os consumidores, renomeia `erp_mock_db` para `espelho_bi` e troca o nome na URL local do `.env`. O mesmo volume e os registros já existentes são preservados. O seed completa uma janela de aproximadamente 450 dias e mantém os dados já inseridos. Para trazer os fixtures para a data local, execute:

```powershell
./scripts/sandbox.ps1 seed
```

Para testar atualização do dashboard com nova nota sintética, use uma referência inédita e aguarde o refresh em até 30 segundos. Repetir a referência preserva o total.

Para criar um dashboard, peça um rascunho no chat da área e clique em **Aprovar e executar**. O agente de especificação consulta o esquema do espelho e as referências do repositório, registra um plano técnico no cartão e encaminha a tarefa para **Prontas**. O Dev recebe o card e o plano, implementa a extensão da área e executa as consultas de validação. O QA repete as verificações da revisão antes do PR. Keyusers podem consultar todas as fontes expostas no espelho e selecionar uma ou mais filiais. A publicação só altera a área de origem e a conexão com o espelho é somente leitura.

```powershell
docker compose exec -T postgres psql -U postgres -d espelho_bi -c "SELECT fixture.add_demo_invoice('01', (now() AT TIME ZONE 'America/Sao_Paulo')::date, 'refresh-check-1', 12345);"
```

- **Pausa e recuperação.** A TI pode pausar a fila, interromper novas publicações e revisar tarefas bloqueadas. Após reinício, o worker passa a reconhecer apenas leases vigentes. Em modo real, confira o PR existente e o SHA antes de reenviar.
- **Modelo indisponível ou 429.** Confira projeto, modelo, orçamento e saída de preflight. Os processos usam chaves separadas. O cliente limita tentativas e tem espera progressiva. O painel indica consumo conhecido ou estimado.
- **GitHub 401/403 ou check pendente.** Confirme expiração/instalação, acesso ao repositório, ruleset e workflow. Consulte Actions e verifique o SHA da tarefa. Revise a política de merge e aprove pelo cartão quando aplicável.
- **Conflito ou base avançada.** Consulte o resultado do gateway no cartão e o PR no GitHub. Use revisão humana para reintegrar uma alteração em base nova.
- **MCP ou DB indisponível.** Consulte `/ready` e os logs. Em banco recém-criado, aguarde inicialização completa. Redis usa `PING` na prontidão.
- **Eventos desconectados.** O cartão reconecta via SSE e recupera estado por consulta. Consulte a linha do tempo após o retorno do serviço.
- **Memória.** Confirme preferências pessoais na tela Memória para reutilização. Excluir uma entrada remove seus vínculos.
- **Acompanhamento.** O Development Hub atualiza os cartões a cada quatro segundos. A execução ativa indica o worker com uma reserva vigente e o horário em que assumiu a tarefa.
- **Assistente e memória.** No menu TI, administradores veem o modelo configurado, a contagem do playbook e as memórias compartilhadas aprovadas. Memórias pessoais aparecem apenas em totais por área.
- **Logs dos agentes.** No menu TI, consulte eventos operacionais dos últimos sete dias por perfil ou por tarefa. O portal exclui eventos vencidos ao iniciar e a cada hora. O histórico de tarefas, revisões e runs permanece no banco. Os contêineres dos agentes também rotacionam a saída técnica em até três arquivos de 5 MB por serviço.
- **Propostas no assistente.** Com OpenAI em modo real, a especificação técnica usa a chave de agentes, `OPENAI_SPEC_MODEL` ou o modelo do Dev quando vazio, e `SPEC_REASONING_EFFORT`. Chat, especificação e Dev verificam o escopo. O backend limita o arquivo publicado à área de origem. Os checks automáticos conferem critérios, consultas e dados dos componentes sem chamar outro modelo no QA.
- **Gestão da fila.** TI e Diretoria podem reprocessar tarefas pelo cartão, atribuir pelo nome do Dev ou priorizar para o primeiro disponível e retirar tarefas dos bots. Ao retirar, o cartão fica suspenso até nova atribuição. Publicações em andamento podem ser pausadas até o início do merge, preservando o PR existente.
- **To fix.** Keyusers podem pedir no chat da área, por exemplo, “Coloque REV-23 em To fix porque o total inclui canceladas”. O motivo fica nos comentários e acompanha o trabalho do Dev. Falhas de QA ou de CI em extensões retornam para To fix até o limite de revisões. Se já existir uma versão publicada, ela continua disponível durante a correção.
- **Contexto do chat.** O assistente usa até 24 mensagens recentes com janela de 24 KiB para o histórico, mantém a abertura e o último rascunho e consulta um resumo incremental. O PostgreSQL guarda o histórico original, que continua acessível por paginação. `CHAT_COMPACTION_LLM=false` usa a compactação local, sem chamadas ao modelo para resumir.
- **Memória entre chats.** Vincule conversas ao mesmo projeto usando o seletor no chat. A busca respeita o usuário e a área. Em **Memória do assistente**, revise, confirme, esqueça ou desligue o uso entre conversas. **Chat temporário** conserva os turnos apenas na sessão da tela e permite consultas autorizadas sem salvar conversas, preferências ou tarefas.
- **Extensões de dados.** Com `GITHUB_MODE=real`, o gateway abre um PR com a definição e os SELECTs aprovados em `portal/extensions/<área>/<id>.json`. A tarefa acompanha o check `verify` no SHA do PR. Quando o check passa e as regras da main permitem, o gateway faz squash merge e confirma o check e os bytes na main antes de concluir. O portal usa o artefato publicado e novos builds também carregam os arquivos integrados. Com GitHub em modo mock, a publicação da extensão é local.
- **Aprovação automática de merge.** `AUTO_MERGE_GENERATED_APPS=true` autoriza o gateway a integrar extensões geradas de baixo risco após aprovação no chat, QA e CI. Com `false`, um administrador autoriza a integração do SHA revisado pelo Development Hub. As regras do repositório valem nos dois modos.

## Integração com o portal da Okubo

| Componente | O que transportar |
| --- | --- |
| Identidade | Autenticação e permissões corporativas que resolvam usuário, papel, área de origem e filiais. O sandbox usa contas sintéticas. |
| Persistência | Migrações do portal, incluindo histórico, projetos, preferências, resumos, tarefas, revisões, jobs, leases e uso. Separe este PostgreSQL do acesso ao espelho. |
| Espelho | Credencial `ERP_DATABASE_URL` com acesso somente leitura às fontes de dados expostas. Mapeie as views de `data_app` e o cadastro de filiais para o esquema real. Preserve os filtros e os limites de consulta no servidor. |
| Chat e memória | Chave `OPENAI_CHAT_API_KEY`, modelos `OPENAI_CHAT_MODEL` e `OPENAI_CHAT_ANALYSIS_MODEL`, e controles de memória por usuário. O histórico e os resumos ficam no PostgreSQL do portal. |
| Especificação e Dev | Chave `OPENAI_AGENTS_API_KEY`, modelos `OPENAI_SPEC_MODEL` e `OPENAI_DEV_MODEL`, limites de custo e política de `skills/technical-specification.md`. O Dev recebe o plano e o catálogo do espelho. |
| QA, CI e merge | Validação do manifesto e dos SELECTs, GitHub App com credenciais no gateway e check obrigatório `verify` nas regras da branch base. O gateway publica o manifesto no caminho autorizado da área e confirma o merge. |

O Dev gera um manifesto de extensão com datasets, filtros, gráficos e ações suportadas pela interface. O arquivo fica em `portal/extensions/<área>/<id>.json`. Alterações no runtime compartilhado do portal passam pelo fluxo de código da plataforma.

O recurso `invoice_pdf` exibe o botão de download por nota emitida em uma tabela de notas. No sandbox, a rota confere a sessão, a área, a filial e o identificador da nota e entrega um PDF de demonstração gerado do espelho somente leitura. Para uso com clientes, ligue a rota à fonte oficial de DANFE existente na Okubo e mantenha as verificações de identidade e acesso. A aplicação não envia e-mail.

Extensões com regras próprias podem incluir arquivos JavaScript no manifesto. A especificação e o Dev recebem o inventário da área e o contrato dos componentes compartilhados. O portal resolve as filiais e executa os SELECTs antes de passar os dados ao código. O executor roda no servidor com limites de tempo e memória, sem acesso ao banco, a disco ou a rede a partir do JavaScript da extensão. O portal renderiza a resposta por meio dos componentes compartilhados.

No upload CSV, os dados passam temporariamente pelo navegador e pelo servidor para calcular a resposta. O portal guarda no repositório apenas o CSV sintético incluído pelo Dev para validar o programa no QA e no CI.

Para aceitar o fluxo em outro ambiente, teste com um keyuser e uma conta de TI. Aprove um rascunho no chat, confirme o plano técnico e o andamento do card, acompanhe o PR até a integração e compare os dados publicados com uma consulta independente no espelho. Teste também a retomada de decisões em outro chat do projeto, a confirmação de memória e o modo temporário.
