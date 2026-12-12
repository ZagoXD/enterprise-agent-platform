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
| `docker compose logs --tail=100 portal mcp dev qa gateway merge` | Consulta logs dos processos |

O volume PostgreSQL recebe o período de 90 dias no primeiro start. Para trazer os fixtures para a data local, execute:

```powershell
docker compose exec -T postgres psql -U postgres -d erp_mock_db -c "SELECT fixture.seed_demo((now() AT TIME ZONE 'America/Sao_Paulo')::date);"
```

Para testar atualização do dashboard com nova nota sintética, use uma referência inédita e aguarde o refresh em até 30 segundos. Repetir a referência preserva o total.

Para criar um dashboard, peça um rascunho no chat de Comercial e clique em **Aprovar e executar**. O Dev recebe o rascunho e o esquema de leitura do espelho, define os datasets e o layout, compila os SELECTs e testa os dados. A aplicação publicada aparece como aba em Comercial e o cartão oferece o código da extensão. O runtime usa os mesmos filtros de filial e período em todos os datasets e consulta o PostgreSQL diretamente.

```powershell
docker compose exec -T postgres psql -U postgres -d erp_mock_db -c "SELECT fixture.add_demo_invoice('01', (now() AT TIME ZONE 'America/Sao_Paulo')::date, 'refresh-check-1', 12345);"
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
- **Propostas no assistente.** Com OpenAI em modo real, o botão **Aprovar e executar** no chat coloca o rascunho aprovado na fila do Dev. Os checks automáticos verificam a definição, os critérios estruturados, as consultas autorizadas e os resultados que chegam aos componentes. A etapa QA não usa uma segunda chamada ao modelo para essas extensões. O botão **Publicar para TI** no Hub continua disponível para triagem manual.
- **Extensões de dados.** Com `GITHUB_MODE=real`, o gateway abre um PR com a definição e os SELECTs aprovados em `portal/extensions/<área>/<id>.json`. A tarefa acompanha o check `verify` no SHA do PR. Quando o check passa e as regras da main permitem, o gateway faz squash merge e confirma o check e os bytes na main antes de concluir. O portal usa o artefato publicado e novos builds também carregam os arquivos integrados. Com GitHub em modo mock, a publicação da extensão é local.
- **Aprovação automática de merge.** `AUTO_MERGE_GENERATED_APPS=true` autoriza o gateway a integrar extensões geradas de baixo risco após aprovação no chat, QA e CI. Com `false`, um administrador autoriza a integração do SHA revisado pelo Development Hub. As regras do repositório valem nos dois modos.
