import { execFileSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { expect, test, type BrowserContext, type Page } from '@playwright/test'
import { dateKey } from '../../src/model'

const demoPassword = 'SandboxDemo!2026'
const apiScope = '/api/me'

async function signIn(page: Page, username: string) {
  await page.goto('/')
  await page.getByLabel('Usuário').fill(username)
  await page.getByLabel('Senha').fill(demoPassword)
  await page.getByRole('button', { name: 'Entrar no portal' }).click()
  await expect(page.getByRole('navigation', { name: 'Áreas autorizadas' })).toBeVisible()
  const response = await page.request.get(apiScope)
  expect(response.ok()).toBeTruthy()
  return await response.json() as { csrf: string; mode: { github: string } }
}

async function newChat(page: Page, area: string) {
  await page.goto('/#/chat/' + area)
  await page.getByRole('button', { name: 'Nova conversa' }).click()
}

async function message(page: Page, text: string) {
  await page.getByRole('textbox', { name: 'Mensagem para o assistente' }).fill(text)
  await page.getByRole('button', { name: 'Enviar mensagem' }).click()
}

async function propose(page: Page, text: string) {
  await message(page, text)
  const approval = page.getByRole('button', { name: 'Confirmar e colocar na fila' })
  await expect(approval).toBeEnabled()
  await approval.click()
  const link = page.getByRole('link', { name: /Abrir tarefa/ }).last()
  await expect(link).toBeVisible()
  return (await link.getAttribute('href'))!.split('/').at(-1)!
}

test('consults real MCP from the browser and enforces area, branch and CSRF independently', async ({ page }) => {
  const session = await signIn(page, 'comercial.keyuser')
  const nav = page.getByRole('navigation', { name: 'Áreas autorizadas' })
  await expect(nav.getByRole('link', { name: 'Comercial' })).toBeVisible()
  await expect(nav.getByRole('link', { name: 'RH', exact: true })).toHaveCount(0)

  const today = dateKey()
  const filters = { area: 'comercial', branch_id: '01', date_from: today, date_to: today }
  const result = await page.request.post('/api/erp/count_invoices', { data: filters, headers: { 'X-CSRF-Token': session.csrf } })
  expect(result.ok()).toBeTruthy()
  const count = (await result.json()).count
  expect(count).toBeGreaterThan(0)
  expect((await page.request.post('/api/erp/count_invoices', { data: filters })).status()).toBe(403)

  await newChat(page, 'comercial')
  await message(page, 'Quantas notas fiscais foram emitidas hoje na filial 01?')
  await expect(page.getByRole('log').getByText(new RegExp(count + ' notas fiscais válidas'))).toBeVisible()
  await expect(page.getByRole('log').getByText('MCP', { exact: true })).toBeVisible()
  await expect(page.getByRole('log').getByText(/Fonte SF2/)).toBeVisible()

  await message(page, 'Quantas notas fiscais foram emitidas hoje na filial 02?')
  await expect(page.getByRole('log').getByText('MCP', { exact: true })).toHaveCount(2)
  const denied = await page.request.post('/api/erp/count_invoices', {
    data: { ...filters, branch_id: '99' }, headers: { 'X-CSRF-Token': session.csrf },
  })
  expect(denied.status()).toBe(403)
  await page.goto('/#/area/rh')
  await expect(page.getByText('Acesso restrito', { exact: true })).toBeVisible()
  expect((await page.request.get('/api/areas/rh')).status()).toBe(403)
})

test('scrolls the Hub horizontally from the header and vertically inside one column', async ({ page }) => {
  await signIn(page, 'ti.admin')
  await page.setViewportSize({ width: 1100, height: 760 })
  await page.route('**/api/tasks', (route) => route.fulfill({ json: {
    tasks: Array.from({ length: 32 }, (_, index) => ({
      id: String(index), code: 'REV-' + index, title: 'Tarefa de teste ' + index,
      area: 'comercial', status: 'DRAFT', kind: 'design_review', mode: 'mock',
      priority: 'normal', updated_at: '2026-01-01T12:00:00Z',
    })),
  } }))
  await page.goto('/#/hub')
  const board = page.getByLabel('Quadro de tarefas')
  const column = page.getByLabel('Tarefas em Rascunho')
  await expect(column.getByText('Tarefa de teste 0', { exact: true })).toBeVisible()
  await column.getByText('Tarefa de teste 0', { exact: true }).hover()
  await page.mouse.wheel(0, 400)
  await expect.poll(() => column.evaluate((element) => element.scrollTop)).toBeGreaterThan(0)
  expect(await board.evaluate((element) => element.scrollLeft)).toBe(0)
  await page.getByRole('heading', { name: 'Rascunho', exact: true }).hover()
  await page.mouse.wheel(0, 450)
  await expect.poll(() => board.evaluate((element) => element.scrollLeft)).toBeGreaterThan(0)
  expect(await board.evaluate((element) => element.clientHeight)).toBeLessThan(650)
})

test('sends Comercial and Compras proposals in separate sessions and observes mock integration', async ({ page, browser, baseURL }) => {
  test.setTimeout(110_000)
  const commercial = await signIn(page, 'comercial.keyuser')
  test.skip(commercial.mode.github !== 'mock', 'Fluxo de integração simulado')
  const contexts: BrowserContext[] = []
  try {
    const purchasesContext = await browser.newContext({ baseURL })
    const adminContext = await browser.newContext({ baseURL })
    contexts.push(purchasesContext, adminContext)
    const purchasesPage = await purchasesContext.newPage()
    const adminPage = await adminContext.newPage()
    const [, admin] = await Promise.all([signIn(purchasesPage, 'compras.keyuser'), signIn(adminPage, 'ti.admin')])
    await Promise.all([newChat(page, 'comercial'), newChat(purchasesPage, 'compras')])
    const [dashboardId, exportId] = await Promise.all([
      propose(page, 'Quero um dashboard das notas fiscais em tempo real com filtro de filial, total e gráfico diário.'),
      propose(purchasesPage, 'Quero exportar os pedidos de compra para Excel.'),
    ])
    expect(dashboardId).not.toEqual(exportId)
    expect((await page.request.get('/api/tasks/' + exportId)).status()).toBe(403)

    await message(page, 'Alguma atualização dessa tarefa que criamos?')
    await expect(page.getByRole('log').getByText(/Último registro no Development Hub/)).toBeVisible()
    await expect(page.getByRole('log').getByText('Consulta ao ERP', { exact: true })).toHaveCount(0)

    await page.getByRole('link', { name: /Abrir tarefa/ }).last().click()
    await expect(page.getByRole('heading', { name: 'Dashboard de notas fiscais' })).toBeVisible()
    await expect(page.getByRole('heading', { name: 'Linha do tempo' })).toBeVisible()

    for (const id of [dashboardId, exportId]) {
      await expect.poll(async () => {
        const result = await adminPage.request.get('/api/tasks/' + id)
        if (!result.ok()) return 'GET failure ' + result.status()
        const { task } = await result.json()
        if (!['MERGE_READY', 'DONE'].includes(task.status)) return task.status
        if (task.status === 'MERGE_READY') {
          const approval = await adminPage.request.post('/api/tasks/' + id + '/approve', {
            data: { reason: 'Confirmação do teste de navegador em modo mock.' },
            headers: { 'X-CSRF-Token': admin.csrf },
          })
          if (!approval.ok() && approval.status() !== 409) return 'approval failure ' + approval.status()
        }
        return task.status
      }, { timeout: 70_000 }).toBe('DONE')
      const detail = await (await adminPage.request.get('/api/tasks/' + id)).json()
      expect(detail.events.filter((event: { status: string; from_status: string }) =>
        event.from_status === 'DRAFT' && event.status === 'READY')).toHaveLength(1)
      expect(detail.events.map((event: { status: string }) => event.status)).toEqual(expect.arrayContaining(['DEVELOPING', 'QA_REVIEW', 'PR_OPEN', 'CI_RUNNING', 'DONE']))
      expect(detail.task.mode).toBe('mock')
      expect(detail.task.merged_sha).toBeTruthy()
      expect((await adminPage.request.get('/api/tasks/' + id + '/artifact')).ok()).toBeTruthy()
    }

    await expect(page.getByRole('heading', { name: 'Dashboard de notas fiscais' })).toBeVisible()
    await expect(page.getByText('Atualização local', { exact: true })).toBeVisible({ timeout: 15000 })
    await adminPage.goto('/#/hub')
    await expect(adminPage.getByRole('heading', { name: 'Development Hub', exact: true })).toBeVisible()
    await adminPage.getByRole('button', { name: 'Lista', exact: true }).click()
    await expect(adminPage.getByRole('link', { name: /Dashboard de notas fiscais/ }).first()).toBeVisible()
    await expect(adminPage.getByRole('link', { name: /Exportação Excel de pedidos/ }).first()).toBeVisible()
  } finally {
    await Promise.all(contexts.map((context) => context.close()))
  }
})

test('confirms a memory, persists it across reload and authorizes private file actions', async ({ page, browser, baseURL }) => {
  const unique = Date.now()
  const session = await signIn(page, 'comercial.keyuser')
  await page.goto('/#/memory')
  const preference = 'Preferência E2E ' + unique
  await page.getByRole('textbox', { name: 'Preferência' }).fill(preference)
  await page.getByRole('button', { name: 'Sugerir', exact: true }).click()
  const entry = page.locator('article').filter({ hasText: preference })
  await expect(entry).toBeVisible()
  await entry.getByRole('button', { name: 'Confirmar', exact: true }).click()
  await expect(entry.getByText('Confirmada', { exact: true })).toBeVisible()
  await page.reload()
  await expect(entry.getByText('Confirmada', { exact: true })).toBeVisible()
  await entry.getByRole('button', { name: 'Esquecer' }).click()
  await entry.getByRole('button', { name: 'Confirmar exclusão' }).click()
  await expect(entry).toHaveCount(0)

  await page.goto('/#/area/comercial/files')
  const filename = 'portal-e2e-' + unique + '.csv'
  await page.getByLabel('Selecionar arquivo').setInputFiles({ name: filename, mimeType: 'text/csv', buffer: Buffer.from('item,total\nDemo,15\n') })
  const uploaded = page.waitForResponse((response) => response.url().includes('/api/files?') && response.request().method() === 'POST', { timeout: 10_000 })
  await page.getByRole('button', { name: 'Enviar arquivo' }).click()
  const response = await uploaded
  expect(response.ok()).toBeTruthy()
  const row = page.getByRole('row', { name: new RegExp(filename) })
  await expect(row).toBeVisible()
  const catalog: { files: Array<{ name: string; id: string }> } = await (await page.request.get('/api/files?area=comercial')).json()
  const id = catalog.files.find((file) => file.name === filename)?.id
  expect(id).toBeTruthy()
  try {
    const download = page.waitForEvent('download', { timeout: 10_000 })
    await row.getByRole('button', { name: 'Baixar' }).click()
    expect((await download).suggestedFilename()).toBe(filename)

    const other = await browser.newContext({ baseURL })
    try {
      const rh = await other.newPage()
      await signIn(rh, 'rh.keyuser')
      const forbidden = await rh.request.get('/api/files/' + id)
      expect([403, 404]).toContain(forbidden.status())
    } finally {
      await other.close()
    }

    await row.getByRole('button', { name: 'Remover ' + filename }).click()
    await row.getByRole('button', { name: 'Confirmar exclusão' }).click()
    await expect(row).toHaveCount(0)
  } finally {
    await page.request.delete('/api/files/' + id, { headers: { 'X-CSRF-Token': session.csrf } })
  }
})

test('exposes agent logs and assistant administration only to the administrative profile', async ({ page, browser, baseURL }) => {
  await signIn(page, 'ti.admin')
  const ti = page.getByRole('navigation', { name: 'Ferramentas de TI' })
  await ti.getByRole('link', { name: 'Assistente e memória' }).click()
  await expect(page.getByRole('heading', { name: 'Assistente e memória' })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Memória por área' })).toBeVisible()
  await expect(page.getByRole('link', { name: 'Minha memória' })).toBeVisible()
  await ti.getByRole('link', { name: 'Logs dos agentes' }).click()
  await expect(page.getByRole('heading', { name: 'Logs dos agentes' })).toBeVisible()
  await page.getByLabel('Perfil').selectOption('qa')
  const response = await page.request.get('/api/admin/agent-logs?profile=qa')
  expect(response.ok()).toBeTruthy()
  const { logs } = await response.json() as { logs: { profile: string; created_at: string }[] }
  expect(logs.every((entry) => entry.profile === 'qa')).toBeTruthy()
  expect(logs.every((entry) => Date.now() - Date.parse(entry.created_at) <= 7 * 86400_000 + 1000)).toBeTruthy()

  const other = await browser.newContext({ baseURL })
  try {
    const commercial = await other.newPage()
    await signIn(commercial, 'comercial.keyuser')
    await expect(commercial.getByRole('navigation', { name: 'Ferramentas de TI' })).toHaveCount(0)
    expect((await commercial.request.get('/api/admin/assistant')).status()).toBe(403)
    expect((await commercial.request.get('/api/admin/agent-logs')).status()).toBe(403)
  } finally {
    await other.close()
  }
})

test('renders the dashboard and exports Excel after rebuilding with both approved artifacts', async ({ page, browser, baseURL }) => {
  test.skip(process.env.E2E_EXTENSIONS !== '1', 'Exige rebuild do portal com os dois artefatos aprovados.')
  test.setTimeout(90_000)
  const commercial = await signIn(page, 'comercial.keyuser')
  await page.goto('/#/area/comercial/dashboard')
  await expect(page.getByRole('link', { name: 'Dashboard de notas', exact: true })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Emissões por dia' })).toBeVisible()
  await expect(page.getByText('Atualiza a cada 30s')).toBeVisible()
  const filters = await page.locator('.filterbar').evaluate((element) =>
    Object.fromEntries(new FormData(element as HTMLFormElement)),
  )
  const snapshot = await (await page.request.post('/api/erp/invoice_summary', {
    data: { area: 'comercial', ...filters }, headers: { 'X-CSRF-Token': commercial.csrf },
  })).json()
  const count = page.locator('.stat').filter({ hasText: 'Notas emitidas' }).locator('strong')
  const format = (value: number) => new Intl.NumberFormat('pt-BR').format(value)
  await expect(count).toHaveText(format(snapshot.count))
  await expect(page.getByRole('heading', { name: 'Notas por status' })).toBeVisible()
  await expect(page.locator('.invoice-status-chart dd')).toHaveText([format(snapshot.count), format(snapshot.cancelled_count)])
  if (process.env.E2E_MUTATE_FIXTURE === '1') {
    const id = 'PORTAL-E2E-' + Date.now()
    const fixture = (sql: string) => execFileSync('docker', [
      'compose', 'exec', '-T', 'postgres', 'psql', '-v', 'ON_ERROR_STOP=1', '-U', 'postgres', '-d', 'erp_mock_db', '-tA', '-c', sql,
    ], { cwd: fileURLToPath(new URL('../../../', import.meta.url)), timeout: 15_000, encoding: 'utf8' })
    fixture("SELECT fixture.add_demo_invoice('01',(now() AT TIME ZONE 'America/Sao_Paulo')::date,'" + id + "',12345)")
    try {
      await expect(count).toHaveText(format(snapshot.count + 1), { timeout: 35_000 })
    } finally {
      fixture("DELETE FROM fixture.sf2 WHERE f2_filial='01' AND f2_doc='DEMO-" + id + "' AND f2_serie='DEMO'")
    }
  }
  const purchases = await browser.newContext({ baseURL })
  try {
    const orders = await purchases.newPage()
    await signIn(orders, 'compras.keyuser')
    await orders.goto('/#/area/compras/orders')
    const download = orders.waitForEvent('download')
    await orders.getByRole('button', { name: 'Exportar Excel' }).click()
    expect((await download).suggestedFilename()).toMatch(/\.xlsx$/)
  } finally {
    await purchases.close()
  }
})
