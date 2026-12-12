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
  mode: string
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
