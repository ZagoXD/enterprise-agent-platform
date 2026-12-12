import { expect, test } from '@playwright/test'
import { dateKey } from '../../src/model'

const id = '8fe9e762-daf7-4d67-81ab-beb98ee33d0d'
const app = { id, title: 'Indicadores publicados' }
const publishedPath = '/api/generated-apps'
const appPath = publishedPath + '/' + id
const referenceDate = new Date('2026-12-12T12:00:00Z')

const definition = {
  ...app,
  area: 'comercial',
  default_days: 30,
  refresh_seconds: 30,
  widgets: [
    { kind: 'metric', title: 'Valor faturado', dataset: 'totals', category: '', value: 'cents', format: 'brl' },
    { kind: 'bar', title: 'Notas por dia', dataset: 'daily', category: 'day', value: 'total', format: 'number' },
    { kind: 'bar', title: 'Comparação por filial', dataset: 'branches', category: 'branch', value: 'total', format: 'number', branch_comparison: true },
    { kind: 'pie', title: 'Distribuição por status', dataset: 'states', category: 'status', value: 'total', format: 'number' },
    { kind: 'table', title: 'Resumo detalhado', dataset: 'daily', category: '', value: 'total', format: 'number' },
  ],
}

type Filters = { branch_id: string | null; branch_ids?: string[]; date_from: string; date_to: string }

for (const { label, viewport } of [
  { label: 'desktop', viewport: { width: 1440, height: 900 } },
  { label: 'mobile', viewport: { width: 390, height: 844 } },
]) {
  test(`published data app renders and refreshes the authorized filters on ${label}`, async ({ page }) => {
    const login = await page.request.post('/api/login', { data: { username: 'ti.admin', password: 'SandboxDemo!2026' } })
    expect(login.ok()).toBeTruthy()
    await page.setViewportSize(viewport)
    await page.clock.install({ time: referenceDate })

    const reads: Filters[] = []
    const mcpRequests: string[] = []
    page.on('request', (request) => {
      const path = new URL(request.url()).pathname
      if (/^\/(?:api\/)?(?:erp|mcp)(?:\/|$)/.test(path)) mcpRequests.push(path)
    })
    await page.route((url) => url.pathname === publishedPath && url.searchParams.get('area') === 'comercial',
      (route) => route.fulfill({ json: { apps: [app] } }))
    await page.route((url) => url.pathname === appPath, (route) => {
      if (route.request().method() === 'GET') return route.fulfill({ json: definition })
      const filters = route.request().postDataJSON() as Filters
      reads.push(filters)
      const allBranches = !filters.branch_ids
      return route.fulfill({
        json: {
          datasets: {
            totals: [{ cents: allBranches ? 56125 : 77200 }],
            daily: [{ day: filters.date_from, total: allBranches ? 7 : 12, grupo: 'Atacado <Sul>' }],
            states: [{ status: 'issued', total: allBranches ? 7 : 12 }, { status: 'cancelled', total: 3 }],
            branches: (filters.branch_ids ?? ['01', '02', '03']).map((branch) => ({ branch, total: 7 })),
          },
          as_of: referenceDate.toISOString(),
        },
      })
    })

    await page.goto('/#/area/comercial/app-' + id)
    const tab = page.getByRole('link', { name: app.title, exact: true })
    await expect(tab).toHaveAttribute('aria-current', 'page')
    await expect(page.getByRole('heading', { name: app.title })).toBeVisible()
    await expect(page.getByText('Atualiza a cada 30s')).toBeVisible()
    await expect(page.getByText(/R\$\s*561,25/)).toBeVisible()
    const bars = page.getByRole('list', { name: 'Notas por dia' })
    await expect(bars.getByText('12/11/2026')).toBeVisible()
    await expect(bars.getByText('7', { exact: true })).toBeVisible()
    await expect(page.getByText('Válidas')).toBeVisible()
    await expect(page.getByText('Canceladas')).toBeVisible()
    await expect(page.locator('.invoice-pie')).toHaveCSS('background-image', /conic-gradient/)
    const table = page.getByRole('table', { name: 'Resumo detalhado' })
    await expect(table.getByRole('cell', { name: 'Atacado <Sul>', exact: true })).toBeVisible()
    expect(reads.at(-1)).toEqual({ branch_id: null, date_from: dateKey(30, referenceDate), date_to: dateKey(1, referenceDate) })
    const comparison = page.getByRole('list', { name: 'Comparação por filial' })
    await expect(comparison.getByText('01')).toBeVisible()
    await expect(comparison.getByText('03')).toBeVisible()

    await page.getByText('Filiais · 3 selecionadas').click()
    await page.getByRole('checkbox', { name: 'Filial 01' }).uncheck()
    await page.getByRole('checkbox', { name: 'Filial 03' }).uncheck()
    await page.getByLabel('De', { exact: true }).fill('2026-11-20')
    await page.getByLabel('Até', { exact: true }).fill('2026-11-26')
    await page.getByRole('button', { name: 'Aplicar filtros' }).click()
    await expect(page.getByText(/R\$\s*772,00/)).toBeVisible()
    await expect(bars.getByText('12', { exact: true })).toBeVisible()
    await expect(table.getByRole('cell', { name: '20/11/2026' })).toBeVisible()
    await expect(comparison).toHaveCount(0)

    const expectedFilters = { branch_id: null, branch_ids: ['02'], date_from: '2026-11-20', date_to: '2026-11-26' }
    expect(reads.at(-1)).toEqual(expectedFilters)
    const readCount = reads.length
    await page.clock.fastForward(30_001)
    await expect.poll(() => reads.length).toBeGreaterThan(readCount)
    expect(reads.at(-1)).toEqual(expectedFilters)
    expect(mcpRequests).toEqual([])
    await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(1)
  })
}
