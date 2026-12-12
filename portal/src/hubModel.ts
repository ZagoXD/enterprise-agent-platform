export type WorkerActivity = {
  profile: string
  worker_id: string
  started_at: string
  completed_at: string | null
  active: boolean
}

export const workerProfiles: Record<string, string> = {
  spec: 'Especificação', dev: 'Dev', qa: 'QA', ci: 'Gateway GitHub', merge: 'Integração',
}

export function workerLabel(profile: string, id: string) {
  const name = workerProfiles[profile] ?? 'Worker'
  const slot = /^(?:dev|qa)-(\d+)-/.exec(id)
  return slot ? `${name} ${Number(slot[1]) + 1}` : name
}

export type Task = {
  id: string
  code: string
  area: string
  requester_id: string
  title: string
  description: string
  status: string
  kind: string
  revision: number
  nonce?: string
  priority: string
  risk: string
  spec: Record<string, unknown>
  spent_cents: number | null
  budget_cents: number
  branch?: string
  base_sha?: string
  head_sha?: string
  merged_sha?: string
  pr_number?: number
  pr_url?: string
  blocked_reason?: string
  created_at: string
  updated_at: string
  triage_submitted_at?: string | null
  mode: string
  activity?: WorkerActivity | null
  dispatch_held?: boolean
  dispatch_worker?: string | null
  dispatch_requested_at?: string | null
  technical_plan?: { summary: string; implementation: string[]; validation: string[]; paths: string[] }
}

export type TaskEvent = {
  id: string | number
  from_status?: string
  status: string
  reason: string
  details: unknown
  created_at: string
}

export type TaskComment = { id: string; actor_id: string; body: string; created_at: string }
export type TaskList = { tasks: Task[] }
export type TaskDetails = { task: Task; events: TaskEvent[]; comments: TaskComment[] }

export function stageMatch(selected: string, actual: string) {
  return selected === '' || selected === actual
}
