import { useCallback, useState } from 'react'
import { Brain, ClipboardList, BookOpen } from 'lucide-react'
import { query } from './api'
import { areaNames } from './areas'
import { workerLabel, workerProfiles } from './hubModel'
import { dateTime } from './model'
import { ArrowLink, Badge, DataTable, Empty, ErrorBox, Loading, PageHead, SectionHead, Stat, useQuery } from './shared'
import { useWorkspace } from './workspace'

type AssistantInfo = {
  mode: string
  model: string | null
  approved_documents: number
  history?: { bytes: number; checkpoints: number; queued: number }
  memory_counts: { area: string; scope: string; status: string; count: number }[]
  shared_memories: { id: string; area: string; scope: string; body: string; updated_at: string }[]
}

const scopes: Record<string, string> = {
  individual: 'Pessoal', setorial: 'Setorial', corporativo: 'Corporativa', tecnico: 'Técnica',
}

export function AssistantAdmin() {
  const { api } = useWorkspace()
  const load = useCallback(() => api.json<AssistantInfo>('/admin/assistant'), [api])
  const dashboard = useQuery(load)
  const data = dashboard.data
  return <>
    <PageHead title="Assistente e memória" description="Veja o modelo em uso e as fontes de conhecimento do assistente."
      actions={<><ArrowLink href="#/playbook">Abrir playbook</ArrowLink><ArrowLink href="#/memory">Minha memória</ArrowLink><ArrowLink href="#/audit">Auditoria</ArrowLink></>} />
    {dashboard.pending && <Loading label="Consultando o assistente…" />}
    {dashboard.error !== undefined && <ErrorBox error={dashboard.error} retry={dashboard.reload} />}
    {data && <>
      <div className="stat-grid">
        <Stat label="Modelo do assistente" value={data.mode === 'mock' ? 'Simulado' : data.model || 'A definir'} caption={data.mode === 'mock' ? 'Modo mock' : 'OpenAI'} icon={Brain} />
        <Stat label="Documentos aprovados" value={data.approved_documents} caption="Playbook" icon={BookOpen} tone="green" />
        {data.history && <Stat label="Histórico e memória"
          value={new Intl.NumberFormat('pt-BR', { maximumFractionDigits: 2, style: 'unit', unit: 'megabyte' }).format(data.history.bytes / 1_000_000)}
          caption={data.history.checkpoints + ' chats resumidos · ' + data.history.queued + ' na fila'} icon={ClipboardList} />}
      </div>
      <section className="panel content-panel">
        <SectionHead title="Memória por área" />
        <p className="muted">As entradas pessoais aparecem apenas como contagens por área.</p>
        {!data.memory_counts.length ? <Empty title="Nenhuma entrada de memória" icon={Brain} /> :
          <DataTable columns={['Área', 'Escopo', 'Estado', 'Entradas']} rows={data.memory_counts.map((entry) => [
            areaNames[entry.area] ?? entry.area, scopes[entry.scope] ?? entry.scope,
            entry.status === 'approved' ? 'Aprovada' : 'Pendente', entry.count,
          ])} />}
      </section>
      <section className="panel content-panel">
        <SectionHead title="Memórias compartilhadas aprovadas" />
        {!data.shared_memories.length ? <Empty title="Nenhuma memória compartilhada aprovada" icon={Brain} /> :
          <DataTable columns={['Conteúdo', 'Área', 'Escopo', 'Atualização']} rows={data.shared_memories.map((entry) => [
            entry.body, areaNames[entry.area] ?? entry.area, scopes[entry.scope] ?? entry.scope, dateTime(entry.updated_at),
          ])} />}
      </section>
    </>}
  </>
}

type AgentLog = { id: number; task_id: string; task_code: string; revision: number; profile: string; worker_id: string; event: string; created_at: string }
const events: Record<string, { label: string; tone: 'blue' | 'green' | 'amber' | 'red' }> = {
  started: { label: 'Execução assumida', tone: 'blue' },
  finished: { label: 'Etapa finalizada', tone: 'green' },
  waiting: { label: 'Aguardando nova verificação', tone: 'amber' },
  interrupted: { label: 'Execução interrompida', tone: 'amber' },
  error: { label: 'Falha registrada', tone: 'red' },
}

export function AgentLogs({ taskId }: { taskId?: string }) {
  const { api } = useWorkspace()
  const [profile, setProfile] = useState('')
  const load = useCallback(() => api.json<{ logs: AgentLog[] }>('/admin/agent-logs' + query({ profile, task_id: taskId })), [api, profile, taskId])
  const report = useQuery(load, 5_000)
  return <>
    <PageHead title="Logs dos agentes" description="Até 120 eventos de execução dos últimos sete dias."
      actions={<><ArrowLink href={taskId ? '#/hub/' + taskId : '#/hub'}>{taskId ? 'Voltar à tarefa' : 'Development Hub'}</ArrowLink>
        {taskId && <ArrowLink href="#/agent-logs">Ver todos os logs</ArrowLink>}</>} />
    <section className="panel content-panel">
      <div className="filterbar"><label>Perfil<select value={profile} onChange={(event) => setProfile(event.target.value)}>
        <option value="">Todos</option>{Object.entries(workerProfiles).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
      </select></label></div>
      {report.pending && <Loading label="Buscando eventos…" />}
      {report.error !== undefined && <ErrorBox error={report.error} retry={report.reload} />}
      {report.data && (report.data.logs.length === 0 ? <Empty title="Nenhum evento neste filtro" icon={ClipboardList} /> :
        <DataTable columns={['Horário', 'Tarefa', 'Revisão', 'Worker', 'Evento']} rows={report.data.logs.map((entry) => {
          const event = events[entry.event]
          return [dateTime(entry.created_at), <ArrowLink href={'#/hub/' + entry.task_id}>{entry.task_code}</ArrowLink>, entry.revision,
            workerLabel(entry.profile, entry.worker_id), <Badge tone={event?.tone ?? 'slate'}>{event?.label ?? entry.event}</Badge>]
        })} />)}
    </section>
  </>
}
