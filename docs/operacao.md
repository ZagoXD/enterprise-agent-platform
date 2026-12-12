# Operação local

| Comando | Função |
| --- | --- |
| `pwsh -File scripts/sandbox.ps1 setup` | Cria .env quando ausente e valida configuração |
| `pwsh -File scripts/sandbox.ps1 up` | Compila e aguarda os serviços |
| `pwsh -File scripts/sandbox.ps1 down` | Encerra a pilha com volumes preservados |
| `pwsh -File scripts/sandbox.ps1 seed` | Repõe páginas padrão e adiciona fixtures ausentes do ERP |
| `pwsh -File scripts/sandbox.ps1 demo` | Exibe o roteiro do piloto |
| `pwsh -File scripts/sandbox.ps1 preflight` | Verifica serviços e integrações habilitadas |
| `pwsh -File scripts/sandbox.ps1 reset-demo -ConfirmReset` | Apaga volumes do sandbox local e recria os dados |
| `docker compose logs --tail=100 portal mcp dev qa gateway merge` | Consulta logs dos processos |

O volume PostgreSQL recebe o período de 90 dias no primeiro start. Para trazer os fixtures para a data local, execute:

```powershell
docker compose exec -T postgres psql -U postgres -d erp_mock_db -c "SELECT fixture.seed_demo((now() AT TIME ZONE 'America/Sao_Paulo')::date);"
```

Para testar atualização do dashboard com nova nota sintética, use uma referência inédita e aguarde o refresh em até 30 segundos. Repetir a referência preserva o total.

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
