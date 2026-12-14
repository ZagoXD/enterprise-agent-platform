import { expect, test, type Page } from '@playwright/test'

async function signIn(page: Page, username: string) {
  await page.goto('/')
  await page.getByLabel('Usuário').fill(username)
  await page.getByLabel('Senha').fill('SandboxDemo!2026')
  await page.getByRole('button', { name: 'Entrar no portal' }).click()
  await expect(page.getByRole('navigation', { name: 'Áreas autorizadas' })).toBeVisible()
  return (await (await page.request.get('/api/me')).json()).csrf as string
}

test('somente editor de área pode iniciar o planejamento de tela pelo chat', async ({ page }) => {
  const csrf = await signIn(page, 'comercial.employee')
  const headers = { 'x-csrf-token': csrf }
  for (const temporary of [false, true]) {
    const response = await page.request.post('/api/chat', {
      headers, data: { area: 'comercial', text: 'Quero criar uma tela de previsão de vendas', temporary },
    })
    expect(response.ok()).toBe(true)
    const result = await response.json()
    expect(result.text).toContain('Você não tem permissão')
    expect(result.draft).toBeUndefined()
    expect(result.model).toBeUndefined()
  }
})

test('consulta por MCP e confirma uma resposta no assistente geral', async ({ page, browser }) => {
  const csrf = await signIn(page, 'financeiro.keyuser')
  const headers = { 'x-csrf-token': csrf }
  const status = await (await page.request.get('/api/outlook')).json()
  test.skip(status.mode !== 'mock', 'O teste usa somente o Outlook simulado.')
  await page.goto('/#/vinculos')
  await page.getByRole('button', { name: 'Vincular Outlook', exact: true }).click()
  await page.getByRole('link', { name: 'Abrir no assistente' }).click()
  const submit = async (prompt: string) => {
    await page.getByRole('textbox', { name: 'Mensagem para o assistente', exact: true }).fill(prompt)
    await page.getByRole('button', { name: 'Enviar mensagem', exact: true }).click()
  }
  const catalog = await page.request.post('/api/outlook/mcp', { headers, data: {
    jsonrpc: '2.0', id: 1, method: 'tools/list',
  } })
  expect((await catalog.json()).result.tools.map((tool: { name: string }) => tool.name))
    .toContain('list_outlook_messages')
  await submit('Pode checar meus ultimos 5 emails?')
  const mail = page.getByRole('listitem').filter({ hasText: 'Prazo da planilha' })
  await expect(mail).toBeVisible()
  await expect(page.getByText('Consulta ao ERP')).toHaveCount(0)
  await mail.getByRole('button', { name: 'Ler e-mail' }).click()
  await expect(page.getByText('Olá! Você consegue encaminhar a planilha até amanhã?')).toBeVisible()
  const text = 'Confirmo o envio amanhã. Teste ' + Date.now()
  await page.getByLabel('Instrução para a resposta').fill('Responda com: ' + text)
  const prepared = page.waitForResponse((response) => response.url().endsWith('/api/chat') &&
    response.request().postDataJSON()?.outlook?.kind === 'prepare')
  await page.getByRole('button', { name: 'Preparar resposta' }).click()
  const frames = (await (await prepared).text()).split(/\r?\n\r?\n/)
  const result = frames.find((frame) => frame.startsWith('event: result'))
  const { outlook: { draft } } = JSON.parse(result!.split('\n').find((line) => line.startsWith('data: '))!.slice(6))
  await expect(page.getByRole('region', { name: 'Resultado do Outlook' }).getByText('ana@cliente.exemplo.test', { exact: true })).toBeVisible()
  await expect(page.getByLabel('Mensagem para revisar')).toHaveValue(text)
  const destination = '/api/outlook/drafts/' + draft.id + '/send'
  const other = await browser.newPage({ baseURL: new URL(page.url()).origin })
  try {
    const otherCsrf = await signIn(other, 'compras.keyuser')
    const otherHeaders = { 'x-csrf-token': otherCsrf }
    expect((await other.request.post('/api/outlook/connect', { headers: otherHeaders })).ok()).toBe(true)
    const attempt = await other.request.post(destination, { headers: otherHeaders, data: { body: text } })
    expect(attempt.status()).toBe(409)
  } finally {
    await other.close()
  }
  await page.getByRole('button', { name: 'Confirmar envio' }).click()
  await expect(page.getByText('Envio simulado registrado em Itens enviados.')).toBeVisible()
  const duplicate = await page.request.post(destination, { headers, data: { body: text } })
  expect(duplicate.status()).toBe(409)
  await submit('Liste os últimos e-mails enviados no Outlook')
  await expect(page.getByRole('listitem').filter({ hasText: 'Re: Prazo da planilha' })).not.toHaveCount(0)
  const history = await (await page.request.get('/api/chat?area=financeiro')).json()
  expect(JSON.stringify(history)).not.toContain(text)
  await page.getByRole('link', { name: 'Vínculos', exact: true }).click()
  await page.getByRole('button', { name: 'Desvincular Outlook' }).click()
  await expect(page.getByText('Desvinculado', { exact: true })).toBeVisible()
  const after = await page.request.post('/api/outlook/mcp', { headers, data: {
    jsonrpc: '2.0', id: 2, method: 'tools/call', params: { name: 'list_outlook_messages', arguments: { limit: 5 } },
  } })
  expect((await after.json()).result.structuredContent.code).toBe(409)
})

test('prepara OAuth e aceita o cancelamento somente da sessão que iniciou o vínculo', async ({ page, browser }) => {
  const csrf = await signIn(page, 'financeiro.keyuser')
  const status = await (await page.request.get('/api/outlook')).json()
  test.skip(status.mode !== 'real' || !status.available, 'Requer a configuração local do OAuth.')
  const prepared = await page.request.post('/api/outlook/connect', { headers: { 'x-csrf-token': csrf } })
  expect(prepared.ok()).toBe(true)
  const authorization = new URL((await prepared.json()).authorize_url)
  expect(authorization.origin).toBe('https://login.microsoftonline.com')
  expect(authorization.searchParams.get('code_challenge_method')).toBe('S256')
  expect(authorization.searchParams.get('code_challenge')).toMatch(/^[\w-]{43}$/)
  const state = authorization.searchParams.get('state')
  expect(state).toMatch(/^[\w-]{43}$/)
  expect(authorization.searchParams.has('client_secret')).toBe(false)
  const callback = new URL(authorization.searchParams.get('redirect_uri')!)
  expect(callback.pathname).toBe('/api/outlook/callback')
  callback.searchParams.set('state', state!)
  callback.searchParams.set('error', 'access_denied')
  const path = callback.pathname + callback.search

  const other = await browser.newPage({ baseURL: new URL(page.url()).origin })
  try {
    await signIn(other, 'compras.keyuser')
    const unexpected = await other.request.get(path, { maxRedirects: 0 })
    expect(unexpected.headers().location).toBe('/#/vinculos/erro')
  } finally {
    await other.close()
  }
  const canceled = await page.request.get(path, { maxRedirects: 0 })
  expect(canceled.status()).toBe(303)
  expect(canceled.headers().location).toBe('/#/vinculos/cancelado')
  expect(canceled.headers()['cache-control']).toBe('no-store')
  const replayed = await page.request.get(path, { maxRedirects: 0 })
  expect(replayed.headers().location).toBe('/#/vinculos/erro')
  expect((await (await page.request.get('/api/outlook')).json()).connected).toBe(false)
})
