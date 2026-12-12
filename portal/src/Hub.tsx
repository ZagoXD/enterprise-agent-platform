import { useCallback, useEffect, useState, type FormEvent } from 'react'
import {
  ArrowLeft, ArrowRight, ArrowUpRight, CirclePause, CirclePlay, ClipboardList, Columns3,
  GitBranch, GitPullRequest, LayoutList, MessageCircle, Plus, Radio, ShieldCheck, Timer, X,
} from 'lucide-react'
import { download, query } from './api'
import { areaNames, areas } from './areas'
import { workerLabel, type Task, type TaskDetails, type TaskList } from './hubModel'
import { dateTime, dollars, externalUrl, priorityLabel, stages, statusLabel, statusTone } from './model'
import { ArrowLink, Badge, DataTable, Empty, ErrorBox, Loading, PageHead, SectionHead, Stat, Success, useQuery } from './shared'
import { canDevelop, isAdmin, useWorkspace } from './workspace'

type Filters = {
  area?: string
  status?: string
  priority?: string
  requester_id?: string
  created_from?: string
  created_to?: string
  max_cost?: string
}

function Stage({ status, local = false }: { status: string; local?: boolean }) {
  return <Badge tone={statusTone(status)}>{local && status === 'DONE' ? 'Publicada' : statusLabel[status] ?? status}</Badge>
}

function Cost({ task }: { task: Task }) {
  if (task.mode === 'mock') return <span title="Consumo simulado">{task.spent_cents == null ? '—' : dollars(task.spent_cents)} <small>mock</small></span>
  return task.spent_cents == null ? <span>Apuração pendente</span> : <span>{dollars(task.spent_cents)}</span>
}

function isInTriage(task: Task) {
  return task.status === 'BACKLOG' && (task.kind === 'generated_app' ||
    task.kind === 'design_review' && Boolean(task.triage_submitted_at))
}

const taskActivityLabels: Record<string, string> = {
  SPEC_QUEUED: 'Aguardando especificação técnica', SPECIFYING: 'Especificação em execução',
  READY: 'Aguardando um Dev', PLANNING: 'Planejando a execução', DEVELOPING: 'Desenvolvimento em execução',
  QA_QUEUED: 'Aguardando QA', QA_REVIEW: 'Revisão em execução', CHANGES_REQUESTED: 'Aguardando correção',
  PR_OPEN: 'Preparando pull request', CI_RUNNING: 'Acompanhando checks', MERGE_READY: 'Aguardando integração',
  MERGING: 'Confirmando integração',
}
const waitingForWorkerLabels: Record<string, string> = {
  PLANNING: 'Aguardando retomada do planejamento', DEVELOPING: 'Aguardando retomada do Dev',
  QA_REVIEW: 'Aguardando retomada do QA', CI_RUNNING: 'Aguardando próxima verificação',
  MERGING: 'Aguardando reconciliação do merge',
}

function ExecutionStatus({ task }: { task: Task }) {
  if (task.dispatch_held) return <div className="execution-status"><span>Retirada dos bots</span></div>
  if (task.dispatch_requested_at) return <div className="execution-status"><span>
    {task.dispatch_worker ? 'Atribuída a ' + workerLabel('dev', task.dispatch_worker) : 'Prioridade na fila dos bots'}
  </span></div>
  if (isInTriage(task)) {
    return <div className="execution-status"><span>
      {task.kind === 'generated_app' ? 'Capacidade adicional pendente' : 'Aguardando triagem da TI'}
    </span></div>
  }
  const activity = task.activity
  const active = activity?.active ?? false
  const state = active ? taskActivityLabels[task.status] ?? 'Em execução' :
    waitingForWorkerLabels[task.status] ?? taskActivityLabels[task.status]
  if (!state && !activity) return null
  return <div className={'execution-status' + (active ? ' execution-active' : '')}>
    {state && <span><span className={'stage-dot ' + (active ? 'stage-green' : 'stage-slate')} />{state}</span>}
    {activity && <small><strong>{active ? workerLabel(activity.profile, activity.worker_id) + ' assumiu' : 'Último: ' + workerLabel(activity.profile, activity.worker_id)}</strong>
      {' · '}<time dateTime={activity.started_at}>{dateTime(activity.started_at)}</time></small>}
  </div>
}

function TaskCard({ task }: { task: Task }) {
  return <a className="task-card" href={'#/hub/' + task.id}>
    <div className="task-card-top"><span>{task.code}</span><ArrowUpRight size={15} /></div>
    <strong>{task.title}</strong>
    <ExecutionStatus task={task} />
    <div className="badges"><Badge tone="purple">{areaNames[task.area] ?? task.area}</Badge><Badge>{priorityLabel[task.priority] ?? task.priority}</Badge>
      {task.kind === 'generated_app' && <Badge>{task.mode === 'real' ? 'GitHub' : 'Publicação local'}</Badge>}</div>
    {task.blocked_reason && <p className="blocked-reason">{task.blocked_reason}</p>}
    <div className="task-card-foot"><span>{dateTime(task.updated_at)}</span><Cost task={task} /></div>
  </a>
}

function CreateTask({ onClose }: { onClose: () => void }) {
  const { api, session } = useWorkspace()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>()
  const options = [
    { value: 'invoice_dashboard', label: 'Dashboard de notas fiscais', area: 'comercial' },
    { value: 'purchase_export', label: 'Excel de pedidos de compra', area: 'compras' },
  ].filter((option) => session.areas.includes(option.area) && (isAdmin(session.role) || session.area === option.area))

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = new FormData(event.currentTarget)
    const option = options.find((item) => item.value === form.get('kind'))
    if (!option) return
    setBusy(true)
    setError(undefined)
    try {
      const task = await api.json<Task>('/tasks', 'POST', {
        title: String(form.get('title')).trim(), description: String(form.get('description')).trim(),
        kind: option.value, area: option.area,
      })
      window.location.hash = '/hub/' + task.id
    } catch (caught) {
      setError(caught)
    } finally {
      setBusy(false)
    }
  }

  return <section className="panel content-panel">
    <SectionHead title="Novo rascunho" action={<button className="icon-button" aria-label="Fechar novo rascunho" onClick={onClose}><X size={18} /></button>} />
    {options.length === 0 ? <Empty title="Nenhum modelo disponível para seu perfil" action={<ArrowLink href="#/chat">Refinar com o assistente</ArrowLink>} /> :
      <form className="stacked-form" onSubmit={(event) => void submit(event)}>
        <label>Tipo<select name="kind" required>{options.map((option) => <option key={option.value} value={option.value}>{option.label}</option>)}</select></label>
        <label>Título<input name="title" required minLength={4} maxLength={140} /></label>
        <label>Descrição<textarea name="description" required rows={4} maxLength={4000} /></label>
        {error !== undefined && <ErrorBox error={error} />}
        <button className="button primary form-action" type="submit" disabled={busy}>Salvar rascunho</button>
      </form>}
  </section>
}

export function Hub() {
  const { api, session } = useWorkspace()
  const [layout, setLayout] = useState<'board' | 'list'>('board')
  const [filters, setFilters] = useState<Filters>({})
  const [creating, setCreating] = useState(false)
  const [board, setBoard] = useState<HTMLDivElement | null>(null)
  useEffect(() => {
    if (!board) return
    function wheel(event: WheelEvent) {
      if (!(event.target instanceof Element) || !event.target.closest('.kanban-title') ||
          Math.abs(event.deltaX) >= Math.abs(event.deltaY) || event.ctrlKey) return
      event.preventDefault()
      const scale = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? board!.clientWidth : 1
      board!.scrollLeft += event.deltaY * scale
    }
    board.addEventListener('wheel', wheel, { passive: false })
    return () => board.removeEventListener('wheel', wheel)
  }, [board])
  const load = useCallback(() => api.json<TaskList>('/tasks' + query(filters)), [api, filters])
  const tasks = useQuery(load, 4_000)
  const rows = tasks.data?.tasks ?? []
  const byStage = (statuses: string[]) => rows.filter((task) => statuses.includes(task.status))

  function filter(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const fields = new FormData(event.currentTarget)
    const filters = Object.fromEntries([...fields].map(([key, value]) => [key, String(value)]))
    setFilters({
      ...filters,
      requester_id: filters.requester_id ? session.id : undefined,
      max_cost: filters.max_cost ? String(Math.round(Number(filters.max_cost) * 100)) : undefined,
    })
  }

  return <>
    <PageHead title="Development Hub" description="Do rascunho à integração, acompanhe a fila e as evidências de cada entrega."
      actions={<>{isAdmin(session.role) && <><a className="button" href="#/workers"><Radio size={16} />Workers</a>
        <a className="button" href="#/agent-logs"><ClipboardList size={16} />Logs dos agentes</a></>}
        {canDevelop(session.role) && <button className="button primary" onClick={() => setCreating(!creating)}><Plus size={18} />Nova tarefa</button>}</>} />
    {creating && <CreateTask onClose={() => setCreating(false)} />}
    <div className="stat-grid">
      <Stat label="Na fila" value={tasks.data ? byStage(['READY']).length : '—'} caption="Aguardando um Dev disponível" icon={ClipboardList} />
      <Stat label="Em desenvolvimento" value={tasks.data ? byStage(['PLANNING', 'DEVELOPING']).length : '—'} caption="Planejamento e implementação" icon={GitBranch} tone="blue" />
      <Stat label="Em revisão" value={tasks.data ? byStage(['QA_QUEUED', 'QA_REVIEW', 'CHANGES_REQUESTED']).length : '—'} caption="Validação e ajustes" icon={ShieldCheck} tone="amber" />
      <Stat label="Concluídas" value={tasks.data ? byStage(['DONE']).length : '—'} caption={session.mode.github === 'mock' ? 'Integração simulada' : 'Integração confirmada'} icon={GitPullRequest} tone="green" />
    </div>
    <section className="hub-work">
      <div className="hub-toolbar"><div><h2>Tarefas</h2><Badge tone={session.mode.github === 'mock' ? 'amber' : 'green'}>{session.mode.github === 'mock' ? 'GitHub mock' : 'GitHub real'}</Badge></div>
        <div className="segmented" aria-label="Visualização">
          <button aria-pressed={layout === 'board'} onClick={() => setLayout('board')}><Columns3 size={17} />Quadro</button>
          <button aria-pressed={layout === 'list'} onClick={() => setLayout('list')}><LayoutList size={17} />Lista</button>
        </div>
      </div>
      <form className="panel filterbar hub-filter" onSubmit={filter}>
        <label>Área<select name="area"><option value="">Todas</option>{areas.filter((area) => session.areas.includes(area.id)).map((area) => <option key={area.id} value={area.id}>{area.name}</option>)}</select></label>
        <label>Prioridade<select name="priority"><option value="">Todas</option>{Object.entries(priorityLabel).map(([value, label]) => <option key={value} value={value}>{label}</option>)}</select></label>
        <label>Etapa<select name="status"><option value="">Todas</option>{Object.entries(statusLabel).map(([value, label]) => <option key={value} value={value}>{label}</option>)}</select></label>
        <label>Solicitante<select name="requester_id"><option value="">Todos</option><option value="mine">Minhas tarefas</option></select></label>
        <button className="button" type="submit">Filtrar</button>
        <details className="extra-filters"><summary>Mais filtros</summary><div>
          <label>Desde<input name="created_from" type="date" /></label>
          <label>Até<input name="created_to" type="date" /></label>
          <label>Custo máximo (US$)<input name="max_cost" type="number" min="0" step="0.01" /></label>
        </div></details>
      </form>
      {tasks.pending && <Loading label="Buscando tarefas…" />}
      {tasks.error !== undefined && <ErrorBox error={tasks.error} retry={tasks.reload} />}
      {tasks.data && layout === 'board' && <>
        {rows.length === 0 && <div className="board-empty"><p>Nenhuma tarefa nos filtros atuais.</p>{canDevelop(session.role) && <ArrowLink href="#/chat">Discutir uma solicitação</ArrowLink>}</div>}
        <div className="kanban" aria-label="Quadro de tarefas" ref={setBoard} tabIndex={0}>
          {stages.map((stage) => {
            const items = byStage(stage.statuses).filter((task) => (stage.id === 'triage') === isInTriage(task))
            return <section className="kanban-column" key={stage.id} aria-label={stage.title}>
              <div className="kanban-title"><span className={'stage-dot stage-' + stage.tone} /><h3>{stage.title}</h3><Badge>{items.length}</Badge></div>
              <div className="kanban-cards" aria-label={'Tarefas em ' + stage.title} tabIndex={0}>
                {items.map((task) => <TaskCard task={task} key={task.id} />)}
                {items.length === 0 && <p className="kanban-empty">Sem tarefas</p>}
              </div>
            </section>
          })}
        </div>
      </>}
      {tasks.data && layout === 'list' && <section className="panel content-panel">
        {rows.length === 0 ? <Empty title="Nenhuma tarefa encontrada" icon={ClipboardList} /> :
          <DataTable columns={['Tarefa', 'Área', 'Etapa', 'Prioridade', 'Última atividade', 'Custo']} rows={rows.map((task) => [
            <ArrowLink href={'#/hub/' + task.id}>{task.code} · {task.title}</ArrowLink>, areaNames[task.area] ?? task.area, <div><Stage status={task.status} local={task.mode === 'local'} /><ExecutionStatus task={task} /></div>,
            priorityLabel[task.priority] ?? task.priority, dateTime(task.updated_at), <Cost task={task} />,
          ])} />}
      </section>}
    </section>
  </>
}

function Spec({ task }: { task: Task }) {
  const labels: Record<string, string> = {
    objective: 'Objetivo', scope: 'Escopo', out_of_scope: 'Fora do escopo', data_sources: 'Fontes',
    acceptance_criteria: 'Critérios de aceite', allowed_paths: 'Arquivos autorizados', dependencies: 'Dependências e pendências',
  }
  return <div className="spec">{Object.entries(labels).map(([key, label]) => {
    const value = task.spec?.[key]
    if (typeof value === 'string' && value) return <div key={key}><h3>{label}</h3><p>{value}</p></div>
    if (Array.isArray(value) && value.length > 0) return <div key={key}><h3>{label}</h3><ul>{value.map((item, index) => <li key={index}>{String(item)}</li>)}</ul></div>
  })}</div>
}

function CodeField({ label, value }: { label: string; value?: string | number | null }) {
  return value == null || value === '' ? null : <div><dt>{label}</dt><dd><code>{String(value)}</code></dd></div>
}

export function TaskDetail({ id }: { id: string }) {
  const { api, session } = useWorkspace()
  const [connected, setConnected] = useState(false)
  const [error, setError] = useState<unknown>()
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState('')
  const [dialog, setDialog] = useState<'cancel' | 'retry' | 'approve' | 'assign' | 'remove' | 'to-fix' | ''>('')
  const [devWorkers, setDevWorkers] = useState<Worker[]>([])
  const load = useCallback(() => api.json<TaskDetails>('/tasks/' + id), [api, id])
  const detail = useQuery(load, connected ? 15_000 : 3_000)
  const task = detail.data?.task

  useEffect(() => {
    const stream = new EventSource('/api/tasks/' + encodeURIComponent(id) + '/events')
    stream.onopen = () => setConnected(true)
    stream.onerror = () => setConnected(false)
    stream.addEventListener('task', detail.reload)
    return () => stream.close()
  }, [id, detail.reload])

  async function action(work: () => Promise<unknown>, message: string) {
    setBusy(true)
    setError(undefined)
    setNotice('')
    try {
      await work()
      setNotice(message)
      setDialog('')
      detail.reload()
    } catch (caught) {
      setError(caught)
    } finally {
      setBusy(false)
    }
  }

  if (detail.error !== undefined) return <><ArrowLink href="#/hub">Development Hub</ArrowLink><ErrorBox error={detail.error} retry={detail.reload} /></>
  if (!task || !detail.data) return <Loading label="Abrindo tarefa…" />

  const generated = task.kind === 'generated_app'
  const generatedLocal = generated && task.mode === 'local'
  const mayEdit = canDevelop(session.role) && (task.requester_id === session.id || isAdmin(session.role))
  const editable = !generated && mayEdit && ['DRAFT', 'BACKLOG', 'READY', 'BLOCKED'].includes(task.status)
  const reviewOnly = task.spec?.review_only === true
  const awaitingTriage = isInTriage(task)
  const canPublishProposal = mayEdit && reviewOnly && !awaitingTriage && ['DRAFT', 'BACKLOG'].includes(task.status)
  const canSubmit = !generated && !reviewOnly && mayEdit && ['DRAFT', 'BACKLOG'].includes(task.status) && task.nonce
  const stopped = ['DONE', 'FAILED', 'CANCELLED'].includes(task.status)
  const prUrl = task.mode === 'real' ? externalUrl(task.pr_url) : undefined
  const admin = isAdmin(session.role)
  const publishing = ['PR_OPEN', 'CI_RUNNING', 'MERGE_READY'].includes(task.status)
  const specifying = ['SPEC_QUEUED', 'SPECIFYING'].includes(task.status) || generated && task.status === 'CHANGES_REQUESTED' && !task.technical_plan
  const canRetry = admin && !task.pr_number && (['BLOCKED', 'FAILED'].includes(task.status) || generated && task.status === 'BACKLOG')
  const canAssign = admin && ((publishing || specifying) && task.dispatch_held || !task.pr_number && ['READY', 'CHANGES_REQUESTED'].includes(task.status))
  const canRemove = admin && !task.dispatch_held && (publishing || specifying || !task.pr_number &&
    ['READY', 'PLANNING', 'DEVELOPING', 'QA_QUEUED', 'QA_REVIEW', 'CHANGES_REQUESTED'].includes(task.status))
  const canFix = generated && canDevelop(session.role) && (!task.pr_number || task.status === 'DONE') &&
    ['READY', 'PLANNING', 'DEVELOPING', 'QA_QUEUED', 'QA_REVIEW', 'CHANGES_REQUESTED', 'DONE', 'BLOCKED', 'FAILED'].includes(task.status)
  const dialogLabels = { cancel: 'Cancelar tarefa', retry: 'Voltar para a fila', approve: 'Autorizar integração', assign: publishing ? 'Retomar publicação' : specifying ? 'Retomar especificação' : 'Atribuir ao Dev', remove: 'Retirar dos bots', 'to-fix': 'Enviar para To fix' }

  function edit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!task) return
    const fields = new FormData(event.currentTarget)
    void action(() => api.json('/tasks/' + id, 'PATCH', {
      title: fields.get('title'), description: fields.get('description'), priority: fields.get('priority'), revision: task.revision,
    }), 'Nova revisão registrada.')
  }

  function submitComment(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = event.currentTarget
    const body = String(new FormData(form).get('body')).trim()
    if (body) void action(async () => {
      await api.json('/tasks/' + id + '/comments', 'POST', { body })
      form.reset()
    }, 'Comentário publicado.')
  }

  function decide(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!dialog) return
    const fields = new FormData(event.currentTarget)
    const reason = String(fields.get('reason')).trim()
    const dispatch = dialog === 'assign' || dialog === 'remove'
    const worker_id = fields.get('worker_id') || undefined
    void action(() => api.json('/tasks/' + id + '/' + (dispatch ? 'dispatch' : dialog), 'POST',
      dispatch ? { reason, action: dialog, worker_id } : { reason }), 'Ação registrada.')
  }

  return <>
    <a className="link-button back-link" href="#/hub"><ArrowLeft size={16} />Development Hub</a>
    <PageHead title={task.title} description={task.code + ' · ' + (areaNames[task.area] ?? task.area) + ' · Revisão ' + task.revision}
      actions={<>
        <Stage status={task.status} local={generatedLocal} />
        {reviewOnly && ['DRAFT', 'BACKLOG'].includes(task.status) && <Badge tone="amber">{awaitingTriage ? 'Triagem da TI' : 'Para revisão'}</Badge>}
        {generatedLocal && <Badge>Publicação local</Badge>}
        {!generatedLocal && !reviewOnly && task.mode === 'mock' && <Badge tone="amber">Mock</Badge>}
        {generated && task.status === 'DONE' && <a className="button primary" href={'#/app/' + id}>Abrir aplicação publicada<ArrowRight size={17} /></a>}
      </>} />
    {task.blocked_reason && <div className="notice error" role="alert">{task.blocked_reason}</div>}
    {error !== undefined && <ErrorBox error={error} />}
    {notice && <Success>{notice}</Success>}
    <div className="detail-grid">
      <div className="detail-primary">
        <section className="panel content-panel"><SectionHead title="Especificação" />
          <p className="preline">{task.description}</p><Spec task={task} />
          {canPublishProposal && <div className="detail-block">
            <p className="muted">Envie esta proposta para a TI avaliar o escopo e as dependências antes de iniciar o desenvolvimento.</p>
            <button className="button primary" disabled={busy} onClick={() => void action(
              () => api.json('/tasks/' + id + '/triage', 'POST', { revision: task.revision }), 'Proposta publicada para triagem da TI.',
            )}><ArrowRight size={17} />Publicar para TI</button>
          </div>}
          {canSubmit && <button className="button primary" disabled={busy} onClick={() => void action(
            () => api.json('/tasks/' + id + '/submit', 'POST', { revision: task.revision, nonce: task.nonce }), 'Tarefa aceita na fila.',
          )}><ArrowRight size={17} />Confirmar e colocar na fila</button>}
          {editable && <details className="detail-block">
            <summary>Editar requisitos</summary><form className="stacked-form" key={task.revision} onSubmit={edit}>
              {awaitingTriage && <p className="muted">Salvar alterações devolve a proposta para rascunho. Depois, publique a nova revisão para TI.</p>}
              <label>Título<input name="title" defaultValue={task.title} required maxLength={140} /></label>
              <label>Descrição<textarea name="description" defaultValue={task.description} required maxLength={4000} rows={4} /></label>
              <label>Prioridade<select name="priority" defaultValue={task.priority}>{Object.entries(priorityLabel).map(([value, label]) => <option key={value} value={value}>{label}</option>)}</select></label>
              <button className="button" type="submit" disabled={busy}>Salvar revisão</button>
            </form>
          </details>}
        </section>
        {task.technical_plan && <section className="panel content-panel">
          <SectionHead title="Plano técnico" />
          <p>{task.technical_plan.summary}</p>
          <h3>Implementação</h3>
          <ol>{task.technical_plan.implementation.map((step, index) => <li key={index}>{step}</li>)}</ol>
          <h3>Validação</h3>
          <ul>{task.technical_plan.validation.map((check, index) => <li key={index}>{check}</li>)}</ul>
        </section>}
        <section className="panel content-panel">
          <SectionHead title="Linha do tempo" action={<Badge tone={connected ? 'green' : 'slate'}><Radio size={14} />{connected ? 'Ao vivo' : 'Consultando'}</Badge>} />
          {detail.data.events.length === 0 && <Empty title="Sem eventos da tarefa" icon={Timer} />}
          <ol className="timeline">{[...detail.data.events].reverse().map((entry) => <li key={entry.id}>
            <span className={'stage-dot stage-' + statusTone(entry.status)} />
              <div className="timeline-info"><div className="inline-actions"><Stage status={entry.status} local={generatedLocal} /><time dateTime={entry.created_at}>{dateTime(entry.created_at)}</time></div>
              <p>{entry.reason}</p>{entry.details != null && typeof entry.details === 'object' && Object.keys(entry.details).length > 0 &&
                <details className="detail-block"><summary>Evidências e resultados</summary><pre className="event-code">{JSON.stringify(entry.details, null, 2)}</pre></details>}
            </div>
          </li>)}</ol>
        </section>
        <section className="panel content-panel">
          <SectionHead title="Comentários" />
          {detail.data.comments.length === 0 && <p className="muted">Nenhum comentário registrado.</p>}
          {detail.data.comments.map((comment) => <article key={comment.id} className="comment">
            <div><MessageCircle size={16} /><strong>{comment.actor_id === session.id ? 'Você' : comment.actor_id}</strong><time dateTime={comment.created_at}>{dateTime(comment.created_at)}</time></div>
            <p>{comment.body}</p>
          </article>)}
          {canDevelop(session.role) && <form className="inline-form" onSubmit={submitComment}>
            <input className="grow" aria-label="Adicionar comentário" name="body" required maxLength={2000} placeholder="Adicionar comentário…" />
            <button type="submit" className="button" disabled={busy}>Publicar</button>
          </form>}
        </section>
      </div>
      <aside className="detail-aside">
        <section className="panel content-panel"><SectionHead title="Execução" />
          <ExecutionStatus task={task} />
          {isAdmin(session.role) && <ArrowLink href={'#/agent-logs/' + task.id}>Ver logs desta tarefa</ArrowLink>}
          <dl className="facts">
            <div><dt>Prioridade</dt><dd>{priorityLabel[task.priority] ?? task.priority}</dd></div>
            <div><dt>Risco</dt><dd>{task.risk === 'low' ? 'Baixo' : task.risk}</dd></div>
            <div><dt>Custo acumulado</dt><dd><Cost task={task} /></dd></div>
            <div><dt>Orçamento</dt><dd>{dollars(task.budget_cents)}</dd></div>
            {!generatedLocal && <>
              <CodeField label="Branch" value={task.branch} />
              <CodeField label="SHA da base" value={task.base_sha} />
              <CodeField label="SHA do patch" value={task.head_sha} />
              <CodeField label="SHA da integração" value={task.merged_sha} />
              <CodeField label={task.mode === 'mock' ? 'PR simulado' : 'Pull request'} value={task.pr_number} />
            </>}
          </dl>
          {prUrl && <a className="link-button" href={prUrl} target="_blank" rel="noreferrer">Ver PR no GitHub <ArrowUpRight size={15} /></a>}
          {task.status === 'DONE' && <div className="pull-note">
            {generated ? <strong>Artefato da aplicação</strong> : <><strong>Atualização local</strong><code>git pull --ff-only origin main</code>
              <p>{task.mode === 'mock' ? 'Aplique o artefato da demo conforme o README e reconstrua o portal.' : 'Reconstrua o portal após atualizar o checkout.'}</p></>}
            <button className="button compact" disabled={busy} onClick={() => void action(
              () => download(api, '/tasks/' + id + '/artifact', task.code + '-artefato.json'), 'Artefato baixado.',
            )}>Baixar artefato</button>
          </div>}
        </section>
        {(mayEdit && !stopped || canAssign || canRemove || canFix || canRetry || admin && task.status === 'MERGE_READY') && <section className="panel content-panel">
          <SectionHead title="Ações" />
          <div className="stacked-form">
            {mayEdit && !stopped && <button className="button danger" onClick={() => setDialog('cancel')}>Cancelar tarefa</button>}
            {canRetry && <button className="button" onClick={() => setDialog('retry')}>
              {generated && !task.technical_plan ? 'Reprocessar especificação' : 'Voltar para Pronta'}</button>}
            {canAssign && <button className="button" onClick={() => {
              setDialog('assign')
              if (!publishing && !specifying) void api.json<WorkerData>('/admin/workers').then((data) => setDevWorkers(data.workers.filter((worker) => worker.kind === 'dev' && worker.online)))
                .catch(() => setDevWorkers([]))
            }}>{dialogLabels.assign}</button>}
            {canRemove && <button className="button" onClick={() => setDialog('remove')}>Retirar dos bots</button>}
            {canFix && <button className="button" onClick={() => setDialog('to-fix')}>Enviar para To fix</button>}
            {!generatedLocal && isAdmin(session.role) && task.status === 'MERGE_READY' && <button className="button" onClick={() => setDialog('approve')}>Autorizar integração</button>}
          </div>
          {dialog && <form className="stacked-form confirm-form" onSubmit={decide}><label>Justificativa<input name="reason" maxLength={500} required /></label>
            {dialog === 'assign' && !publishing && !specifying && <label>Bot<select name="worker_id"><option value="">Primeiro Dev disponível</option>
              {devWorkers.map((worker) => <option key={worker.id} value={worker.id}>{workerLabel(worker.kind, worker.id)}</option>)}
            </select></label>}
            <button className="button primary" type="submit" disabled={busy}>{dialogLabels[dialog]}</button><button type="button" className="button" onClick={() => setDialog('')}>Voltar</button>
          </form>}
        </section>}
      </aside>
    </div>
  </>
}

type Worker = { id: string; kind: string; online: boolean; last_seen: string; task_id?: string }
type WorkerUsage = { area: string; profile: string; actual_cents: number | null; reserved_cents: number; unpriced_runs: number }
type WorkerData = { workers: Worker[]; jobs: Array<{ kind: string; state: string; count: number }>; usage: WorkerUsage[]; control: { paused: boolean; publishing_paused: boolean } }

export function Workers() {
  const { api } = useWorkspace()
  const [error, setError] = useState<unknown>()
  const [notice, setNotice] = useState('')
  const [busy, setBusy] = useState(false)
  const [change, setChange] = useState<Partial<WorkerData['control']>>()
  const load = useCallback(() => api.json<WorkerData>('/admin/workers'), [api])
  const workers = useQuery(load, 4_000)

  async function update(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!workers.data) return
    const reason = String(new FormData(event.currentTarget).get('reason')).trim()
    if (!reason) return
    setBusy(true)
    setError(undefined)
    setNotice('')
    try {
      await api.json('/admin/orchestration', 'PATCH', {
        paused: change?.paused ?? workers.data.control.paused,
        publishing_paused: change?.publishing_paused ?? workers.data.control.publishing_paused,
        reason,
      })
      setNotice('Controle atualizado.')
      setChange(undefined)
      workers.reload()
    } catch (caught) {
      setError(caught)
    } finally {
      setBusy(false)
    }
  }

  return <>
    <PageHead title="Workers e fila" description="Acompanhe a capacidade, a fila e os controles de publicação do Development Hub."
      actions={<a className="button" href="#/hub"><ArrowLeft size={17} />Development Hub</a>} />
    {workers.pending && <Loading />}
    {workers.error !== undefined && <ErrorBox error={workers.error} retry={workers.reload} />}
    {error !== undefined && <ErrorBox error={error} />}
    {notice && <Success>{notice}</Success>}
    {workers.data && <div className="detail-grid">
      <section className="panel content-panel">
        <SectionHead title="Workers registrados" />
        {Array.isArray(workers.data.workers) && workers.data.workers.length ? <DataTable
          columns={['Worker', 'Perfil', 'Estado', 'Último heartbeat']}
          rows={workers.data.workers.map((worker) => [
            worker.id, worker.kind.toUpperCase(),
            <Badge tone={worker.online ? (worker.task_id ? 'purple' : 'green') : 'slate'}>
              {worker.online ? (worker.task_id ? 'Em execução' : 'Disponível') : 'Offline'}
            </Badge>,
            worker.last_seen ? dateTime(worker.last_seen) : '—',
          ])} /> : <Empty title="Sem workers registrados" icon={Radio} />}
        {workers.data.jobs?.length > 0 && <details className="detail-block"><summary>Resumo de jobs</summary>
          <DataTable columns={['Perfil', 'Estado', 'Total']} rows={workers.data.jobs.map((job) => [job.kind.toUpperCase(), job.state, job.count])} />
        </details>}
        {workers.data.usage?.length > 0 && <details className="detail-block"><summary>Consumo dos agentes neste mês</summary>
          <DataTable columns={['Área', 'Perfil', 'Apurado', 'Reservado', 'Sem preço']} rows={workers.data.usage.map((item) => [
            areaNames[item.area] ?? item.area, item.profile, item.actual_cents !== null ? dollars(item.actual_cents) : 'Pendente', dollars(item.reserved_cents), item.unpriced_runs,
          ])} />
        </details>}
      </section>
      <section className="panel content-panel">
        <SectionHead title="Controles operacionais" />
        <div className="stacked-form">
          <button className="button" onClick={() => setChange({ paused: !workers.data?.control.paused })}>
            {workers.data.control.paused ? <CirclePlay size={17} /> : <CirclePause size={17} />}{workers.data.control.paused ? 'Retomar fila' : 'Pausar fila'}
          </button>
          <button className="button" onClick={() => setChange({ publishing_paused: !workers.data?.control.publishing_paused })}>
            <ShieldCheck size={17} />{workers.data.control.publishing_paused ? 'Retomar publicação' : 'Suspender publicação'}
          </button>
        </div>
        {change && <form className="stacked-form confirm-form" onSubmit={(event) => void update(event)}>
          <label>Justificativa<input name="reason" required maxLength={500} /></label>
          <button className="button primary" type="submit" disabled={busy}>Aplicar</button><button type="button" className="button" onClick={() => setChange(undefined)}>Cancelar</button>
        </form>}
      </section>
    </div>}
  </>
}
