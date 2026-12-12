import { expect, test, type Page } from '@playwright/test'

async function signIn(page: Page, username: string) {
  await page.goto('/')
  await page.getByLabel('Usuário').fill(username)
  await page.getByLabel('Senha').fill('SandboxDemo!2026')
  await page.getByRole('button', { name: 'Entrar no portal' }).click()
  await expect(page.getByRole('navigation', { name: 'Áreas autorizadas' })).toBeVisible()
  return await (await page.request.get('/api/me')).json() as { csrf: string; mode: { llm: string } }
}

test('retoma projeto, compacta o histórico e mantém o chat temporário fora da memória', async ({ page, browser, baseURL }) => {
  test.setTimeout(90_000)
  const session = await signIn(page, 'comercial.keyuser')
  test.skip(session.mode.llm !== 'mock', 'O contrato cobre o fluxo sem chamadas pagas à OpenAI.')
  const headers = { 'x-csrf-token': session.csrf }
  const area = 'comercial'
  const marker = Date.now().toString()
  const title = 'Projeto NF ' + marker
  const send = async (data: Record<string, unknown>) => {
    const response = await page.request.post('/api/chat', { headers, data: { area, ...data } })
    expect(response.status()).toBe(200)
    return await response.json()
  }
  await page.goto('/#/chat/comercial')
  await page.getByRole('button', { name: 'Nova conversa' }).click()
  await page.getByRole('button', { name: 'Novo projeto' }).click()
  await page.getByRole('textbox', { name: 'Nome do projeto' }).fill(title)
  await page.getByRole('button', { name: 'Criar projeto' }).click()
  await expect(page.getByRole('combobox', { name: 'Projeto da conversa' }).locator('option:checked')).toHaveText(title)
  const project = await page.getByRole('combobox', { name: 'Projeto da conversa' }).inputValue()
  const opened = await send({ text: 'Decidimos manter a pizza na tela NF ' + marker, project_id: project })
  const first = opened.conversation_id as string
  const preference = 'Prefiro resultados em tabelas na rotina ' + marker
  const single = await send({ conversation_id: first, text: preference })
  expect(single.memory_candidate).toBeUndefined()

  for (let index = 0; index < 51; index++) {
    await send({ conversation_id: first, text: 'Detalhe do planejamento ' + index })
  }
  await expect.poll(async () => {
    const answer = await send({ conversation_id: first, text: 'Revisão da continuidade' })
    return answer.context_sources?.some((source: { kind: string }) => source.kind === 'chat') ?? false
  }, { timeout: 30_000, intervals: [1000, 2000, 3000] }).toBe(true)
  const history = await (await page.request.get('/api/chat?area=comercial&conversation_id=' + first)).json()
  expect(history.has_older).toBe(true)
  expect(history.checkpoint.summary.decisions.some((note: { text: string }) => note.text.includes('manter a pizza'))).toBe(true)
  const early = await (await page.request.get('/api/chat?area=comercial&conversation_id=' + first + '&before=' + history.messages[0].id)).json()
  expect(early.messages[0].text).toContain('Decidimos manter a pizza')

  const linked = await send({ text: 'Quero retomar ' + title, project_id: project })
  const second = linked.conversation_id as string
  expect(linked.context_sources).toEqual(expect.arrayContaining([expect.objectContaining({ kind: 'project_chat', id: first })]))
  const suggestion = await send({ conversation_id: second, text: preference })
  expect(suggestion.memory_candidate.status).toBe('pending')
  const memoryId = suggestion.memory_candidate.id as string
  await page.goto('/#/memory/' + memoryId)
  const entry = page.locator('article').filter({ hasText: preference })
  await entry.getByRole('button', { name: 'Confirmar', exact: true }).click()
  await expect(entry.getByText('Confirmada', { exact: true })).toBeVisible()
  const personalized = await send({ conversation_id: second, text: 'Como apresentar os resultados?' })
  expect(personalized.context_sources).toEqual(expect.arrayContaining([expect.objectContaining({ kind: 'memory', id: memoryId })]))
  await entry.getByRole('button', { name: 'Esquecer' }).click()
  await entry.getByRole('button', { name: 'Confirmar exclusão' }).click()
  await expect(entry).toHaveCount(0)
  const afterForget = await send({ conversation_id: second, text: preference })
  expect(afterForget.memory_candidate).toBeUndefined()
  const useMemory = page.getByRole('checkbox', { name: 'Usar memória entre chats' })
  await useMemory.click()
  await expect(useMemory).not.toBeChecked()
  const disabled = await send({ conversation_id: second, text: 'Quero retomar ' + title })
  expect(disabled.context_sources).toEqual([])
  await useMemory.click()
  await expect(useMemory).toBeChecked()

  const other = await browser.newContext({ baseURL })
  try {
    const colleague = await other.newPage()
    const colleagueSession = await signIn(colleague, 'comercial.employee')
    const denied = await colleague.request.post('/api/chat', { headers: { 'x-csrf-token': colleagueSession.csrf },
      data: { area, text: 'Continuar NF', project_id: project } })
    expect(denied.status()).toBe(403)
    expect((await colleague.request.get('/api/chat?area=comercial&conversation_id=' + first)).status()).toBe(404)
  } finally { await other.close() }

  await page.goto('/#/chat/comercial/' + second)
  await expect(page.getByText('Contexto consultado').first()).toBeVisible()
  await page.getByRole('button', { name: 'Chat temporário' }).click()
  await page.getByRole('textbox', { name: 'Mensagem para o assistente' }).fill('Lembre que prefiro o teste temporário ' + marker)
  await page.getByRole('button', { name: 'Enviar mensagem' }).click()
  await expect(page.getByText('Você está em um chat temporário.', { exact: false })).toBeVisible()
  await expect(page.getByText('Sugestão de memória')).toHaveCount(0)
  const invalid = await page.request.post('/api/chat', { headers, data: { area, text: 'Inválido', temporary: true, conversation_id: first } })
  expect(invalid.status()).toBe(400)
  const chats = await (await page.request.get('/api/chat?area=comercial')).json()
  expect(chats.conversations.some((conversation: { title: string }) => conversation.title.includes('teste temporário'))).toBe(false)
  const returning = await browser.newContext({ baseURL })
  try {
    const reopened = await returning.newPage()
    await signIn(reopened, 'comercial.keyuser')
    await reopened.goto('/#/chat/comercial/' + first)
    const checkpoint = reopened.locator('.chat-checkpoint')
    await checkpoint.locator('summary').click()
    await expect(checkpoint.getByText('Decidimos manter a pizza na tela NF ' + marker, { exact: true }).first()).toBeVisible()
  } finally { await returning.close() }
})
