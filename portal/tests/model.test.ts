import assert from 'node:assert/strict'
import { test } from 'node:test'
import { dateKey, externalUrl, shortDate, statusTone } from '../src/model.ts'
import { readChat } from '../src/chatProtocol.ts'
import { ApiError, query } from '../src/api.ts'

test('uses São Paulo date at UTC midnight and formats date without timezone drift', () => {
  const now = new Date('2026-12-12T00:25:00Z')
  assert.equal(dateKey(0, now), '2026-12-11')
  assert.equal(dateKey(1, now), '2026-12-10')
  assert.equal(shortDate(dateKey(0, now)), '11/12/2026')
})

test('only renders external pull request URLs for the authenticated GitHub host', () => {
  assert.equal(externalUrl('https://github.com/owner/repo/pull/1'), 'https://github.com/owner/repo/pull/1')
  assert.equal(externalUrl('https://github.com.invalid/owner/repo/pull/1'), undefined)
  assert.equal(externalUrl('javascript:alert(1)'), undefined)
  assert.equal(statusTone('QA_REVIEW'), 'amber')
})

test('omits empty Hub filters and encodes filter input as a query value', () => {
  assert.equal(query({ area: '', status: undefined, q: 'filial 01 & notas', limit: 0 }), '?q=filial+01+%26+notas&limit=0')
})

test('chat parser preserves SSE frames split across multiple network chunks', async () => {
  const chunks = ['event: delta\r\n', 'data: {"text":"Olá"}\r\n\r', '\nevent: result\ndata: {"text":"Olá","conversation_id":"conversation"}\n\n']
  const encoder = new TextEncoder()
  const stream = new ReadableStream<Uint8Array>({ start(controller) {
    for (const chunk of chunks) controller.enqueue(encoder.encode(chunk))
    controller.close()
  } })
  const output: string[] = []
  const result = await readChat(new Response(stream, { headers: { 'Content-Type': 'text/event-stream' } }), (piece) => output.push(piece))
  assert.equal(output.join(''), 'Olá')
  assert.equal(result.conversation_id, 'conversation')
})

test('chat displays server-side scope denial received in the SSE stream', async () => {
  const response = new Response('event: error\ndata: {"status":403,"message":"Filial fora do escopo."}\n\n', {
    headers: { 'Content-Type': 'text/event-stream' },
  })
  await assert.rejects(readChat(response, () => {}), (error) =>
    error instanceof ApiError && error.status === 403 && error.message === 'Filial fora do escopo.')
})
