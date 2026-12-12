import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { setTimeout as sleep } from 'node:timers/promises'

const base = process.env.SANDBOX_BASE_URL ?? 'http://localhost:8080'
const today = new Intl.DateTimeFormat('sv-SE', { timeZone: 'America/Sao_Paulo', dateStyle: 'short' }).format(new Date())

async function expectStatus(response, expected) {
  if (response.status !== expected) {
    assert.fail(`${response.status} instead of ${expected}: ${response.url} ${(await response.text()).slice(0, 300)}`)
  }
  return response
}

async function login(username) {
  const response = await expectStatus(await fetch(`${base}/api/login`, {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ username, password: 'SandboxDemo!2026' }),
  }), 200)
  assert.match(response.headers.get('set-cookie'), /HttpOnly; SameSite=Lax/)
  const user = await response.json()
  const cookie = response.headers.get('set-cookie').split(';')[0]
  return {
    user,
    async call(path, method = 'GET', body, status = 200, headers = {}) {
      const raw = body instanceof Uint8Array
      return expectStatus(await fetch(base + '/api' + path, {
        method, headers: { cookie, 'X-CSRF-Token': user.csrf,
          ...(body !== undefined && !raw ? { 'Content-Type': 'application/json' } : {}), ...headers },
        body: body === undefined || raw ? body : JSON.stringify(body),
      }), status)
    },
  }
}

const ready = await expectStatus(await fetch(base + '/ready'), 200)
assert.equal((await ready.json()).status, 'ready')
await expectStatus(await fetch(base + '/up'), 200)
await expectStatus(await fetch(base + '/api/me'), 401)
const [commercial, buyers, humanResources, admin, employee] = await Promise.all(
  ['comercial.keyuser', 'compras.keyuser', 'rh.keyuser', 'ti.admin', 'comercial.employee'].map(login),
)
assert.deepEqual(commercial.user.areas, ['comercial'])
assert.equal(admin.user.areas.length, 15)
await commercial.call('/areas/rh', 'GET', undefined, 403)
await commercial.call('/memory', 'POST', { body: 'Invalida', area: 'comercial' }, 403, { 'X-CSRF-Token': 'invalid' })
await commercial.call('/memory', 'POST', { body: 'Invalida', area: 'comercial' }, 403, { Origin: 'https://example.invalid' })

const filters = { branch_id: '01', date_from: today, date_to: today }
const count = await (await commercial.call('/erp/count_invoices', 'POST', { area: 'comercial', ...filters })).json()
assert.ok(count.count >= 15)
assert.equal(count.source, 'SF2')
assert.equal(count.timezone, 'America/Sao_Paulo')
const summary = await (await commercial.call('/erp/invoice_summary', 'POST', { area: 'comercial', ...filters })).json()
assert.equal(summary.count, count.count)
assert.ok(Number.isSafeInteger(summary.total_cents))
await commercial.call('/erp/count_invoices', 'POST', { area: 'comercial', ...filters, branch_id: '02' }, 200)
await commercial.call('/erp/count_invoices', 'POST', { area: 'comercial', ...filters, branch_id: '99' }, 403)
await humanResources.call('/erp/count_invoices', 'POST', { area: 'rh', ...filters }, 200)
await commercial.call('/erp/search_customers', 'POST', { area: 'comercial', query: "' OR TRUE --", limit: 50 })
const chat = await (await commercial.call('/chat', 'POST', {
  area: 'comercial', text: 'Quantas notas fiscais foram emitidas hoje na filial 01?',
})).json()
assert.equal(chat.tool.name, 'count_invoices')
assert.equal(chat.tool.data.count, count.count)
assert.match(chat.text, new RegExp(`${count.count} notas`))
const streamed = await commercial.call('/chat', 'POST', {
  area: 'comercial', text: 'Explique o playbook',
}, 200, { Accept: 'text/event-stream' })
assert.match(await streamed.text(), /event: result/)

const document = await (await commercial.call('/playbook?area=comercial')).json()
assert.ok(document.documents.some(document => document.area === 'comercial' && document.status === 'approved'))
assert.ok(document.documents.every(document => ['global', 'comercial'].includes(document.area)))
await humanResources.call('/playbook?area=comercial', 'GET', undefined, 403)
const preference = await (await commercial.call('/memory', 'POST', { body: `Preferência sintética ${Date.now()}`, area: 'comercial' })).json()
assert.equal(preference.status, 'pending')
await commercial.call('/memory/' + preference.id, 'PATCH', { status: 'approved' })
await humanResources.call('/memory/' + preference.id, 'GET', undefined, 404)
await commercial.call('/memory/' + preference.id, 'DELETE', undefined, 204)

const csv = new TextEncoder().encode('pedido,valor\nordem1,1')
const headers = { 'X-Filename': 'exemplo.csv', 'Content-Type': 'text/csv' }
const file = await (await buyers.call('/files?area=compras', 'POST', csv, 201, headers)).json()
await humanResources.call('/files/' + file.id, 'GET', undefined, 404)
await buyers.call('/files?area=compras', 'POST', csv, 400, { ...headers, 'X-Filename': '../fora.csv' })
await buyers.call('/files?area=compras', 'POST', csv, 400, { ...headers, 'X-Filename': 'texto.xlsx' })
assert.deepEqual(new Uint8Array(await (await buyers.call('/files/' + file.id)).arrayBuffer()), csv)
await buyers.call('/files/' + file.id, 'DELETE', undefined, 204)
await buyers.call('/files/' + file.id, 'GET', undefined, 404)

const range = new URLSearchParams(filters)
const exportFile = await buyers.call('/exports/purchases?' + range)
assert.match(exportFile.headers.get('content-type'), /spreadsheet/)
assert.equal(Buffer.from(await exportFile.arrayBuffer()).subarray(0, 2).toString(), 'PK')
await commercial.call('/exports/purchases?' + range, 'GET', undefined, 403)

const [proposal, purchase] = await Promise.all([
  commercial.call('/chat', 'POST', { area: 'comercial', conversation_id: chat.conversation_id,
    text: 'Quero um dashboard das notas fiscais em tempo real com filtro de filial e gráfico diário.' }),
  buyers.call('/chat', 'POST', { area: 'compras', text: 'Quero exportação Excel de pedidos de compra.' }),
].map(async response => (await response).json()))
assert.equal(proposal.draft.status, 'DRAFT')
assert.equal(purchase.draft.status, 'DRAFT')
const concurrent = await Promise.all([
  commercial.call('/chat', 'POST', { area: 'comercial', conversation_id: chat.conversation_id, text: 'Gostei, pode implementar' }),
  commercial.call('/chat', 'POST', { area: 'comercial', conversation_id: chat.conversation_id, text: 'Gostei, pode implementar' }),
  buyers.call(`/tasks/${purchase.draft.id}/submit`, 'POST', { revision: purchase.draft.revision, nonce: purchase.draft.nonce }),
])
const approved = await Promise.all(concurrent.map(response => response.json()))
assert.equal(approved[0].task.id, proposal.draft.id)
assert.equal(approved[1].task.id, proposal.draft.id)
assert.equal(approved[2].id, purchase.draft.id)
await employee.call('/tasks', 'POST', { kind: 'invoice_dashboard', title: 'Inválido', description: 'Não pode' }, 403)
await humanResources.call(`/tasks/${proposal.draft.id}`, 'GET', undefined, 403)
await admin.call(`/tasks/${proposal.draft.id}`)
await admin.call('/admin/workers')

async function awaitDone(client, id) {
  for (let round = 0; round < 100; round++) {
    const detail = await (await client.call('/tasks/' + id)).json()
    if (detail.task.status === 'DONE') return detail
    assert.ok(!['FAILED', 'BLOCKED', 'CANCELLED'].includes(detail.task.status), JSON.stringify(detail))
    await sleep(700)
  }
  assert.fail(`Task did not reach DONE: ${id}`)
}

const completed = await Promise.all([awaitDone(commercial, proposal.draft.id), awaitDone(buyers, purchase.draft.id)])
for (const [index, detail] of completed.entries()) {
  const client = [commercial, buyers][index]
  assert.equal(detail.task.mode, 'mock')
  assert.match(detail.task.merged_sha, /^mock-/)
  assert.ok(detail.events.length > 6)
  const artifact = await (await client.call(`/tasks/${detail.task.id}/artifact`)).json()
  assert.equal(artifact.sha256, createHash('sha256').update(artifact.content).digest('hex'))
}

console.log(JSON.stringify({ pass: true, erp_count: count.count, invoice_task: proposal.draft.id, purchases_task: purchase.draft.id }))
