export const clock = new Intl.DateTimeFormat('en-CA', {
  timeZone: 'America/Sao_Paulo',
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
})

export function dateKey(daysAgo = 0, now = new Date()) {
  const date = new Date(now.getTime() - daysAgo * 86_400_000)
  const parts = Object.fromEntries(clock.formatToParts(date).map(({ type, value }) => [type, value]))
  return [parts.year, parts.month, parts.day].join('-')
}

const money = new Intl.NumberFormat('pt-BR', { style: 'currency', currency: 'BRL' })
const usd = new Intl.NumberFormat('pt-BR', { style: 'currency', currency: 'USD' })
const integer = new Intl.NumberFormat('pt-BR')

export const brl = (cents: number) => money.format(cents / 100)
export const dollars = (cents: number) => usd.format(cents / 100)
export const number = (value: number) => integer.format(value)
export const shortDate = (value: string) => /^\d{4}-\d{2}-\d{2}$/.test(value)
  ? value.split('-').reverse().join('/') : value

export const dateTime = (value: string) => new Intl.DateTimeFormat('pt-BR', {
  timeZone: 'America/Sao_Paulo', dateStyle: 'short', timeStyle: 'short',
}).format(new Date(value))

export const stages = [
  { id: 'draft', title: 'Rascunho', statuses: ['DRAFT', 'BACKLOG'], tone: 'slate' },
  { id: 'triage', title: 'Triagem da TI', statuses: ['BACKLOG'], tone: 'amber' },
  { id: 'spec', title: 'Especificação', statuses: ['SPEC_QUEUED', 'SPECIFYING'], tone: 'purple' },
  { id: 'ready', title: 'Prontas', statuses: ['READY'], tone: 'blue' },
  { id: 'work', title: 'Em desenvolvimento', statuses: ['PLANNING', 'DEVELOPING'], tone: 'purple' },
  { id: 'review', title: 'Revisão', statuses: ['QA_QUEUED', 'QA_REVIEW'], tone: 'amber' },
  { id: 'fix', title: 'To fix', statuses: ['CHANGES_REQUESTED'], tone: 'amber' },
  { id: 'ci', title: 'CI e integração', statuses: ['PR_OPEN', 'CI_RUNNING', 'MERGE_READY', 'MERGING'], tone: 'blue' },
  { id: 'done', title: 'Concluídas', statuses: ['DONE'], tone: 'green' },
  { id: 'blocked', title: 'Bloqueadas', statuses: ['FAILED', 'BLOCKED', 'CANCELLED'], tone: 'red' },
]

export const statusLabel: Record<string, string> = {
  DRAFT: 'Rascunho', BACKLOG: 'Backlog', SPEC_QUEUED: 'Na fila de especificação', SPECIFYING: 'Em especificação',
  READY: 'Pronta', PLANNING: 'Planejamento',
  DEVELOPING: 'Em desenvolvimento', QA_QUEUED: 'Na fila de QA', QA_REVIEW: 'Em revisão QA',
  CHANGES_REQUESTED: 'To fix', PR_OPEN: 'PR aberto', CI_RUNNING: 'CI em execução',
  MERGE_READY: 'Pronta para integrar', MERGING: 'Integrando', DONE: 'Concluída',
  FAILED: 'Falhou', BLOCKED: 'Bloqueada', CANCELLED: 'Cancelada',
}

export const priorityLabel: Record<string, string> = { low: 'Baixa', normal: 'Normal', high: 'Alta', urgent: 'Urgente' }

export function statusTone(status: string) {
  return stages.find((stage) => stage.statuses.includes(status))?.tone || 'slate'
}

export function externalUrl(value?: string | null) {
  if (!value) return undefined
  try {
    const parsed = new URL(value)
    if (parsed.protocol === 'https:' && parsed.hostname === 'github.com') return parsed.href
  } catch {
    return undefined
  }
}
