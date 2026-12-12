# Configurar a GitHub App

1. Em **Settings → Developer settings → GitHub Apps**, crie uma App privada e desative o webhook para a operação por polling.
2. Conceda **Metadata Read**, **Contents Read & write**, **Pull requests Read & write**, **Checks Read** e **Actions Read**. Instale somente no repositório de demonstração. Copie **App ID** e **Installation ID**.
3. Salve a chave privada PEM fora da pasta do projeto. Informe o caminho absoluto do host em `GITHUB_PEM_HOST_PATH` no `.env`. Prefira caminho com barras normais no Windows, como `C:/Users/voce/.secrets/sandbox-app.pem`. O processo do contêiner precisa de acesso de leitura ao arquivo.
4. Configure a main com ruleset ativo que exige PR e o job `verify`, de GitHub Actions, com branch atualizada antes do merge. Bloqueie force push e exclusão. Habilite squash merge. Confirme que o workflow **Sandbox CI** rodou após o primeiro push humano.
5. Preencha os campos da App e rode `up` seguido de `preflight`.

```dotenv
GITHUB_MODE=real
GITHUB_OWNER=seu-usuario
GITHUB_REPO=enterprise-agent-platform
GITHUB_BASE_BRANCH=main
GITHUB_APP_ID=
GITHUB_INSTALLATION_ID=
GITHUB_PEM_HOST_PATH=
GITHUB_REQUIRED_CHECK=verify
AUTO_MERGE_LOW_RISK=false
```

O polling usa tokens curtos emitidos para o único repositório. A verificação da etapa de PR correlaciona workflow, job, origem e SHA. O gateway confirma a presença do merge na main e o check do evento push. A aprovação de TI vale para a revisão, hash e head exibidos no cartão. Se o GitHub exigir aprovação humana própria, cumpra essa etapa no PR. [GitHub Apps e tokens de instalação](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-an-installation-access-token-for-a-github-app) · [Rulesets no GitHub](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/about-rulesets).

Para as extensões geradas no chat, `AUTO_MERGE_GENERATED_APPS=true` permite a integração automática de tarefas de baixo risco sob as regras da main. O primeiro PR de uma extensão requer que a main já contenha o suporte a `portal/extensions/`. Quando o CI reprova uma extensão, o gateway encerra aquele PR e envia a evidência ao Dev. Se a main avançar, o gateway abre outro PR a partir da base atual com o mesmo arquivo revisado pelo QA.
