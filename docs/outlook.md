# Vínculo do Outlook

No sandbox, abra **Vínculos** no menu da conta. Depois de conectar, use o **Assistente** geral. Por exemplo, pergunte “Pode checar meus últimos 5 e-mails?” e depois “Responda ao primeiro com ‘Recebido’”. Você também pode identificar a mensagem pelo título ou remetente. Para escrever um e-mail novo, diga no chat para quem é e o que quer dizer. O Assistente pergunta pelas informações que faltarem. A prévia mostra remetente, destinatários, assunto e texto. Peça ajustes no chat e confirme o envio pelo botão **Confirmar envio** da prévia atual. O modo `mock` oferece uma caixa de entrada fictícia e guarda os envios de teste no banco do portal.

## Piloto com conta pessoal

Faça o registro quando estiver no PC. O navegador do Windows pode abrir o diálogo de chave de acesso durante a entrada na Microsoft.

1. No [Microsoft Entra](https://entra.microsoft.com/), abra **Registros de aplicativo → Novo registro** em um tenant em que a sua conta possa registrar apps. Use o nome **Okubo Sandbox Outlook** e selecione **Somente contas Microsoft pessoais** para este piloto. Se a conta pessoal não conseguir administrar um tenant, é possível registrar o app em um tenant existente autorizado e usar o Hotmail para consentir e testar. A Microsoft documenta os pré-requisitos do tenant e do acesso ao Azure no [guia de registro](https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app).
2. Em **Autenticação**, adicione a plataforma **Aplicativos móveis e de área de trabalho** com o endereço `http://localhost:8080/api/outlook/callback`. Mantenha esse endereço como o único callback localhost com esse caminho. Entre no sandbox pela mesma origem `http://localhost:8080`. Confira as [regras para endereços de retorno](https://learn.microsoft.com/en-us/entra/identity-platform/reply-url).
3. Em **Permissões de API → Microsoft Graph**, adicione as permissões **delegadas** `User.Read`, `Mail.Read` e `Mail.Send`. O consentimento para a caixa pessoal acontece em **Vincular Outlook**. O servidor solicita também `offline_access` para renovar o token enquanto a sessão existir.
4. Em **Visão geral**, copie **ID do aplicativo (cliente)**. O piloto local usa PKCE com cliente público e deixa `OUTLOOK_CLIENT_SECRET` vazio.

No piloto preparado, preencha somente o ID pelo script. Ele valida as demais configurações em um contêiner descartável e recria apenas o portal.

```powershell
.\scripts\sandbox.ps1 outlook -OutlookClientId 'COLE-AQUI-O-ID-DO-APLICATIVO'
```

Para outra instalação, prepare `OUTLOOK_AUTHORITY=consumers`, `OUTLOOK_ALLOWED_EMAIL` com a conta do piloto e `OUTLOOK_TOKEN_KEY` no `.env`. Gere a chave localmente e mantenha o valor entre reinícios.

```powershell
$outlookTokenKey = [Convert]::ToBase64String([Security.Cryptography.RandomNumberGenerator]::GetBytes(32)).TrimEnd('=').Replace('+','-').Replace('/','_')
```

Em [Vínculos](http://localhost:8080/#/vinculos), clique em **Vincular Outlook**, faça o login e revise as permissões apresentadas pela Microsoft. O servidor verifica a conta pela API `/me`. Para validar a caixa, no Assistente peça os cinco e-mails mais recentes. Para testar envio, use um texto de teste e a própria conta como destinatário, confirme a prévia e peça ao Assistente os últimos itens enviados. Conferir a integração local com `.\scripts\sandbox.ps1 outlook` dispensa login e funciona também no modo simulado.

## Aplicação na Okubo

O sandbox usa login local e um endereço autorizado para o piloto. Na Okubo, use o tenant corporativo como autoridade e associe a identidade delegada do Graph à identidade Entra do usuário autenticado pelo portal. Para a implantação web, registre o callback HTTPS na plataforma **Web** e forneça a credencial do app pelo gerenciador de segredos. Preserve a confirmação de cada envio e o vínculo por sessão.

O servidor usa Authorization Code com PKCE e criptografa as credenciais armazenadas no banco do portal. A vinculação fica associada à sessão e é removida ao sair ou desvincular. O Assistente e o endpoint autenticado `/api/outlook/mcp` usam o mesmo executor de ferramentas para listar, buscar, ler, preparar e revisar. A lista visível serve de referência para pedidos como “o terceiro”. Se o assunto ou remetente não estiver nela, o Assistente pode buscar na caixa de entrada. Prévia e confirmação ficam ligadas à sessão. Uma revisão substitui a prévia anterior, e o envio usa o corpo da prévia confirmada. Pedidos e respostas do Outlook não entram no histórico persistido ou na memória. Ao pedir resumo ou ajuda para escrever uma resposta, o modelo OpenAI recebe os trechos necessários ao pedido. [Busca de mensagens no Microsoft Graph](https://learn.microsoft.com/en-us/graph/search-query-parameter#use-search-on-message-collections)

## Validação no sandbox

Em 13/12/2026, uma conta Hotmail foi vinculada ao sandbox por consentimento delegado. No Assistente geral, a consulta devolveu cinco mensagens pelo Microsoft Graph. O Assistente preparou uma mensagem de teste para a mesma conta, o Graph aceitou após a confirmação e o conteúdo foi conferido em Itens enviados. O teste Playwright com caixa simulada também verificou isolamento entre sessões, bloqueio de envio repetido, ausência da mensagem no histórico e bloqueio de consulta depois do desvínculo.

Referências da Microsoft sobre [registro de apps](https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app), [Authorization Code e PKCE](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow), [consulta de mensagens](https://learn.microsoft.com/en-us/graph/api/user-list-messages?view=graph-rest-1.0) e [envio de respostas](https://learn.microsoft.com/en-us/graph/api/message-reply?view=graph-rest-1.0).
