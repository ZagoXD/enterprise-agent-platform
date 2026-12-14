import { ApiError } from './api.ts'

export type Draft = {
  id?: string
  title: string
  description?: string
  objective?: string
  area?: string
  revision?: number
  nonce?: string
  scope?: string[]
  acceptance_criteria?: string[]
  spec?: {
    objective?: string
    scope?: string[]
    out_of_scope?: string[]
    acceptance_criteria?: string[]
    data_sources?: string[]
    dependencies?: string[]
    review_only?: boolean
  }
}
export type ToolResult = { name: string; data: Record<string, unknown> }
export type QuerySource = {
  source?: string | null
  as_of?: string | null
  filters?: { branch_id?: string; branch_ids?: string[]; date_from?: string | null; date_to?: string | null } | null
  count?: number | null
  truncated?: boolean | null
}
export type ContextSource = { kind: 'chat' | 'project_chat' | 'memory' | 'playbook'; id: string; title: string; area: string }
export type OutlookAction = { kind: 'read'; message_id: string }
export type OutlookDraft = { id: string; from: string; to: string[]; subject: string; body: string; replaces?: string | null }
export type OutlookMessage = { id: string; subject: string; from: string; sender_name: string; received_at: string; body: string }
export type OutlookTurn = {
  messages?: OutlookMessage[]
  draft?: OutlookDraft
  pending?: Record<string, unknown>
  detail?: boolean
  sent?: boolean
  link_required?: boolean
}
export type ChatResult = {
  text: string
  conversation_id: string | null
  draft?: Draft | null
  proposal_discussion?: boolean
  source?: 'openai' | 'catalog' | 'hub' | 'outlook'
  private?: boolean
  outlook?: OutlookTurn
  task?: { id: string; code?: string; title?: string; status?: string; kind?: string } | null
  tool?: ToolResult | null
  model?: string
  analysis?: boolean
  planning?: boolean
  query_sources?: QuerySource[]
  context_sources?: ContextSource[] | null
  memory_candidate?: { id: string; body: string; status: string } | null
}
export type ChatMessage = Omit<ChatResult, 'conversation_id'> & { id?: number; role: string }

export async function readChat(response: Response, onDelta: (text: string) => void): Promise<ChatResult> {
  if (!response.headers.get('content-type')?.includes('text/event-stream')) return response.json()
  const reader = response.body?.pipeThrough(new TextDecoderStream()).getReader()
  if (!reader) throw new Error('Streaming body missing')
  let pending = ''
  let result: ChatResult | undefined
  const parse = (frame: string) => {
    const lines = frame.split(/\r?\n/)
    const type = lines.find((line) => line.startsWith('event:'))?.slice(6).trim()
    const payload = lines.filter((line) => line.startsWith('data:')).map((line) => line.slice(5).trimStart()).join('\n')
    if (!payload) return
    if (type === 'delta') onDelta((JSON.parse(payload) as { text: string }).text)
    if (type === 'result') result = JSON.parse(payload) as ChatResult
    if (type === 'error') {
      const error = JSON.parse(payload) as { status?: number; message?: string }
      throw new ApiError(error.status ?? 500, error.message ?? 'O assistente não pôde responder.')
    }
  }
  try {
    for (;;) {
      const part = await reader.read()
      if (part.done) break
      pending += part.value
      const frames = pending.split(/\r?\n\r?\n/)
      pending = frames.pop() ?? ''
      frames.forEach(parse)
    }
  } finally {
    await reader.cancel().catch(() => undefined)
    reader.releaseLock()
  }
  if (!result) throw new Error('Chat result missing')
  return result
}
