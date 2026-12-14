import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react'
import { ArrowUp, Bot, ClipboardCheck, FileText, GitPullRequest, History, Plus, Sparkles, StopCircle, X } from 'lucide-react'
import { query } from './api'
import { areaNames } from './areas'
import { readChat, type ChatMessage, type ContextSource, type Draft, type OutlookAction, type ToolResult } from './chatProtocol'
import { brl, dateTime, externalUrl, number, shortDate, statusLabel, statusTone } from './model'
import { OutlookCard } from './Outlook'
import { Badge, Empty, ErrorBox, Loading, PageHead, useQuery } from './shared'
import { canDevelop, useWorkspace } from './workspace'

type Conversation = { id: string; title: string; project_id?: string | null }
type Project = { id: string; title: string }
type SummaryNote = { message_id: number; text: string }
type Summary = { objective: string; decisions: SummaryNote[]; open_items: SummaryNote[]; details: SummaryNote[] }
type HistoryResult = { conversations: Conversation[]; messages: ChatMessage[]; conversation_id?: string; project_id?: string | null; has_older: boolean; checkpoint?: { through_id: number; summary: Summary } | null }
type ProposalApproval = { proposal_id: string; proposal_revision: number }

const defaultSuggestions = [
  'Quais são as regras de acesso ao portal?',
  'Como funciona o Development Hub?',
]
const suggestions: Record<string, string[]> = {
  comercial: ['Quantas notas fiscais foram emitidas hoje na filial 01?', 'Quero um dashboard das notas fiscais em tempo real com filtro de filial, total e gráfico diário.'],
  compras: ['Quero exportar os pedidos de compra para Excel.', 'Como são organizados os pedidos de compra?'],
}

function ToolCard({ tool }: { tool: ToolResult }) {
  const data = tool.data
  const count = typeof data.count === 'number' ? number(data.count) : undefined
  const amount = typeof data.total_cents === 'number' ? brl(data.total_cents) : undefined
  const listLength = Array.isArray(data.items) ? data.items.length : undefined
  const source = typeof data.source === 'string' ? data.source : 'Catálogo de filiais'
  const filters = data.filters as Record<string, unknown> | undefined
  const asOf = typeof data.as_of === 'string' ? data.as_of : undefined
  return <div className="tool-card"><div className="tool-head"><FileText size={16} /><strong>Consulta ao ERP</strong><Badge tone="purple">MCP</Badge></div>
    {count && <p><strong>{count}</strong> {tool.name.includes('invoice') ? 'notas' : 'registros'}</p>}
    {amount && <p>{amount} em valor bruto</p>}
    {!count && listLength !== undefined && <p>{number(listLength)} registros retornados</p>}
    {filters && typeof filters.branch_id === 'string' && <p>Filial {filters.branch_id} · {shortDate(String(filters.date_from))} a {shortDate(String(filters.date_to))}</p>}
    <small>Fonte {source}{asOf && ' · ' + dateTime(asOf)}</small>
  </div>
}

function DraftCard({ draft, approve, disabled, execute }: { draft: Draft; approve: () => void; disabled: boolean; execute: boolean }) {
  const scope = draft.spec?.scope ?? draft.scope ?? []
  const criteria = draft.spec?.acceptance_criteria ?? draft.acceptance_criteria ?? []
  const excluded = draft.spec?.out_of_scope ?? []
  const dependencies = draft.spec?.dependencies ?? []
  const reviewOnly = draft.spec?.review_only === true
  return <div className="draft-card">
    <div className="tool-head"><ClipboardCheck size={17} /><strong>Proposta de desenvolvimento</strong><Badge tone="amber">{reviewOnly ? 'Para revisão' : 'Rascunho'}</Badge></div>
    <h3>{draft.title}</h3>
    {(draft.spec?.objective || draft.objective || draft.description) && <p>{draft.spec?.objective || draft.objective || draft.description}</p>}
    {scope.length > 0 && <><strong>Escopo</strong><ul>{scope.map((item) => <li key={item}>{item}</li>)}</ul></>}
    {excluded.length > 0 && <><strong>Fora desta entrega</strong><ul>{excluded.map((item) => <li key={item}>{item}</li>)}</ul></>}
    {criteria.length > 0 && <><strong>Critérios de aceite</strong><ul>{criteria.map((item) => <li key={item}>{item}</li>)}</ul></>}
    {dependencies.length > 0 && <><strong>Dependências e pendências</strong><ul>{dependencies.map((item) => <li key={item}>{item}</li>)}</ul></>}
    {reviewOnly
      ? draft.id && <div className="inline-actions">
        <a className="task-link" href={'#/hub/' + draft.id}><ClipboardCheck size={16} />Abrir proposta no Development Hub</a>
        {!disabled && <button className="button primary" onClick={approve}>{execute ? 'Aprovar e executar' : 'Publicar para TI'}</button>}
      </div>
      : <button className="button primary" disabled={disabled} onClick={approve}><ClipboardCheck size={16} /> Confirmar e colocar na fila</button>}
  </div>
}

function GeneratedTaskProgress({ id }: { id: string }) {
  const { api } = useWorkspace()
  const [finished, setFinished] = useState(false)
  const load = useCallback(async () => {
    const { task, events } = await api.json<{
      task: { status: string; blocked_reason?: string; pr_url?: string }
      events: Array<{ status: string; reason: string; details?: { review?: { summary?: string } } }>
    }>('/tasks/' + encodeURIComponent(id))
    const latest = events.findLast((event) => event.status === task.status)
    setFinished(['DONE', 'FAILED', 'BLOCKED', 'CANCELLED'].includes(task.status))
    return { ...task, triageReason: task.status === 'BACKLOG' ? latest?.details?.review?.summary || latest?.reason : undefined }
  }, [api, id])
  const progress = useQuery(load, finished ? 0 : 4_000)
  if (!progress.data) return null
  const { status, blocked_reason } = progress.data
  const prUrl = externalUrl(progress.data.pr_url)
  return <div className="inline-actions">
    <Badge tone={statusTone(status)}>{status === 'BACKLOG' ? 'Aguardando triagem da TI' : statusLabel[status] ?? status}</Badge>
    {(blocked_reason || progress.data.triageReason) && <span>{blocked_reason || progress.data.triageReason}</span>}
    {prUrl && <a className="button compact" href={prUrl} target="_blank" rel="noreferrer">Ver PR no GitHub</a>}
    {status === 'DONE' && <a className="button primary compact" href={'#/app/' + id}>Abrir aplicação publicada</a>}
  </div>
}

function contextHref(source: ContextSource) {
  if (source.kind === 'memory') return '#/memory/' + source.id
  if (source.kind === 'playbook') return '#/playbook/' + source.area
  return '#/chat/' + source.area + '/' + source.id
}

function Message({ message, action, askOutlook, supersededOutlook = false, busy = false, execute = false, track = false }: {
  message: ChatMessage; action?: () => void; askOutlook?: (text: string, action: OutlookAction) => void;
  supersededOutlook?: boolean; busy?: boolean; execute?: boolean; track?: boolean;
}) {
  const own = message.role === 'user'
  return <div className={'message' + (own ? ' user-message' : '')}>
    {!own && <div className="bot-avatar"><Bot size={17} /></div>}
    <div className="message-body">
      {message.text && <div className="bubble">{message.text.split(/(\*\*[^*]+\*\*)/g).map((part, index) =>
        part.startsWith('**') && part.endsWith('**') ? <strong key={index}>{part.slice(2, -2)}</strong> : part,
      )}</div>}
      {message.source && message.source !== 'outlook' && <Badge>{{ openai: 'OpenAI', catalog: 'Catálogo do sandbox', hub: 'Development Hub' }[message.source]}</Badge>}
      {message.model && <Badge>{message.planning ? 'Planejamento · ' + message.model : message.analysis ? 'Análise · ' + message.model : message.model}</Badge>}
      {message.tool && <ToolCard tool={message.tool} />}
      {message.outlook && <OutlookCard result={message.outlook} ask={askOutlook} busy={busy} superseded={supersededOutlook} />}
      {message.query_sources && message.query_sources.length > 0 && <details className="detail-block">
        <summary>Consultas ao espelho ({message.query_sources.length})</summary>
        <ul>{message.query_sources.map(({ source, filters, as_of, truncated }, index) => {
          const branches = filters?.branch_ids?.join(', ') ?? filters?.branch_id
          return <li key={index}>
            {source ?? 'Espelho BI'}{branches && ' · Filiais ' + branches}
            {filters?.date_from && filters.date_to && ' · ' + shortDate(filters.date_from) + ' a ' + shortDate(filters.date_to)}
            {as_of && ' · ' + dateTime(as_of)}{truncated && ' · Resultado parcial'}
          </li>
        })}</ul>
      </details>}
      {message.context_sources && message.context_sources.length > 0 && <details className="detail-block">
        <summary>Contexto consultado</summary>
        <ul>{message.context_sources.map((source) => <li key={source.kind + ':' + source.id}>
          <a href={contextHref(source)}>{source.title}</a>
        </li>)}</ul>
      </details>}
      {message.memory_candidate && <div className="tool-card">
        <strong>Sugestão de memória</strong>
        <p>{message.memory_candidate.body}</p>
        <a href={'#/memory/' + message.memory_candidate.id}>Revisar em Memória</a>
      </div>}
      {message.draft && <DraftCard draft={message.draft} approve={() => action?.()} disabled={!action} execute={execute} />}
      {message.task?.id && <a className="task-link" href={'#/hub/' + message.task.id}><GitPullRequest size={16} />Abrir tarefa {message.task.code ?? ''}</a>}
      {track && message.task?.kind === 'generated_app' && <GeneratedTaskProgress key={message.task.id} id={message.task.id} />}
    </div>
  </div>
}

export function Chat({ embedded = false, onClose, initialConversation = '' }: { embedded?: boolean; onClose?: () => void; initialConversation?: string }) {
  const { api, area, session } = useWorkspace()
  const [conversation, setConversation] = useState(initialConversation)
  const [temporary, setTemporary] = useState(false)
  const [projectId, setProjectId] = useState('')
  const [projectBusy, setProjectBusy] = useState(false)
  const [projectForm, setProjectForm] = useState(false)
  const [older, setOlder] = useState<ChatMessage[]>([])
  const [olderRemaining, setOlderRemaining] = useState<boolean>()
  const [paging, setPaging] = useState(false)
  const [draftText, setDraftText] = useState('')
  const [local, setLocal] = useState<ChatMessage[] | undefined>()
  const [streaming, setStreaming] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>()
  const [confirmed, setConfirmed] = useState(false)
  const [historyOpen, setHistoryOpen] = useState(!embedded)
  const controller = useRef<AbortController | null>(null)
  const bottom = useRef<HTMLDivElement>(null)
  const conversationRef = useRef(initialConversation)
  const mounted = useRef(false)

  const load = useCallback(() => api.json<HistoryResult>('/chat' + query({ area, conversation_id: conversation === 'new' ? undefined : conversation })), [api, area, conversation])
  const history = useQuery(load)
  const loadProjects = useCallback(() => api.json<{ projects: Project[] }>('/chat/projects' + query({ area })), [api, area])
  const projects = useQuery(loadProjects)
  const recent = local ?? (conversation === 'new' ? [] : history.data?.messages ?? [])
  const messages = [...older, ...recent]
  const supersededOutlook = new Set(recent.map((message) => message.outlook?.draft?.replaces).filter(Boolean))
  const activeConversation = temporary || conversation === 'new' ? undefined : conversation || history.data?.conversation_id
  const activeProject = activeConversation && history.data?.conversation_id === activeConversation ? history.data.project_id ?? '' : projectId
  const summary = activeConversation && history.data?.conversation_id === activeConversation ? history.data.checkpoint?.summary : undefined
  const latestProposal = messages.map((message) => Boolean(message.draft)).lastIndexOf(true)
  const latestDiscussion = messages.map((message) => Boolean(message.proposal_discussion)).lastIndexOf(true)
  const proposal = latestProposal > latestDiscussion ? messages[latestProposal]?.draft : undefined
  const execute = session.mode.llm === 'real'
  const latestGenerated = messages.map((message) => message.task?.kind === 'generated_app').lastIndexOf(true)
  const taskExists = Boolean(proposal?.id && messages.slice(latestProposal + 1).some(({ task }) =>
    task && task.id === proposal.id && (!execute || task.kind !== 'design_review')))

  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
      controller.current?.abort()
    }
  }, [])

  useEffect(() => {
    bottom.current?.scrollIntoView({ block: 'nearest' })
  }, [recent.length, streaming])

  function select(id: string, ephemeral = false) {
    conversationRef.current = id === 'new' ? '' : id
    setConversation(id)
    setTemporary(ephemeral)
    setProjectId('')
    setOlder([])
    setOlderRemaining(undefined)
    setLocal(undefined)
    setDraftText('')
    setConfirmed(false)
    setError(undefined)
  }

  async function assignProject(id: string) {
    if (!activeConversation) {
      setProjectId(id)
      return
    }
    await api.json('/chat/conversations/' + activeConversation + '/project', 'PATCH', { area, project_id: id || null })
    setProjectId(id)
    history.reload()
  }

  async function changeProject(id: string) {
    setError(undefined)
    setProjectBusy(true)
    try { await assignProject(id) }
    catch (caught) { setError(caught) }
    finally { setProjectBusy(false) }
  }

  async function createProject(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const title = String(new FormData(event.currentTarget).get('title') ?? '').trim()
    if (!title) return
    setError(undefined)
    setProjectBusy(true)
    try {
      const project = await api.json<Project>('/chat/projects', 'POST', { title, area })
      await assignProject(project.id)
      projects.reload()
      setProjectForm(false)
    } catch (caught) { setError(caught) }
    finally { setProjectBusy(false) }
  }

  async function loadOlder() {
    const before = messages[0]?.id
    if (!activeConversation || before == null || paging) return
    setPaging(true)
    setError(undefined)
    try {
      const page = await api.json<HistoryResult>('/chat' + query({ area, conversation_id: activeConversation, before }))
      setOlder((current) => [...page.messages, ...current])
      setOlderRemaining(page.has_older)
    } catch (caught) { setError(caught) }
    finally { setPaging(false) }
  }

  async function send(text: string, approval?: ProposalApproval, outlook?: OutlookAction) {
    const value = text.trim()
    if (!value || controller.current || projectBusy || paging) return
    const signal = new AbortController()
    controller.current = signal
    const previous = recent
    const lastAnswer = previous.findLast((message) => message.role === 'assistant')?.outlook
    const lastResult = previous.findLast((message) => message.outlook?.messages)?.outlook
    const lastList = previous.findLast((message) => message.outlook?.messages && !message.outlook.detail)?.outlook?.messages
    const outlookReference = (lastAnswer || lastResult) && {
      listed: lastList?.slice(0, 20).map(({ id, subject, from, sender_name }) => ({ id, subject, from, sender_name })) ?? [],
      selected_id: lastResult?.detail ? lastResult.messages?.[0]?.id : undefined,
      pending: lastAnswer?.pending,
      draft_id: lastAnswer?.draft?.id,
    }
    setBusy(true)
    setError(undefined)
    setDraftText('')
    setStreaming('')
    setLocal([...previous, { role: 'user', text: value }])
    try {
      const response = await api.request('/chat', {
        method: 'POST',
        headers: { Accept: 'text/event-stream', 'Content-Type': 'application/json' },
        body: JSON.stringify(temporary ? {
          area, text: value, temporary: true,
          temporary_history: previous.filter((message) => !message.private).slice(-24).map(({ role, text }) => ({ role, text })),
          outlook, outlook_reference: outlookReference,
        } : { area, text: value, conversation_id: activeConversation, project_id: activeConversation ? undefined : projectId || undefined, outlook, outlook_reference: outlookReference, ...approval }),
        signal: signal.signal,
      })
      const result = await readChat(response, (piece) => {
        if (mounted.current) setStreaming((current) => current + piece)
      })
      if (mounted.current) {
        if (result.conversation_id && result.conversation_id !== conversationRef.current) {
          conversationRef.current = result.conversation_id
          setConversation(result.conversation_id)
        }
        setLocal([...previous, { role: 'user', text: value, private: result.private }, { ...result, role: 'assistant' }])
        if (result.draft) setConfirmed(false)
      }
    } catch (caught) {
      if (mounted.current) {
        if (!signal.signal.aborted) setError(caught)
        const reload = signal.signal.aborted || Boolean(approval)
        setDraftText(reload ? '' : value)
        setLocal(reload && !temporary ? undefined : previous)
        if (reload) history.reload()
      }
    } finally {
      controller.current = null
      if (mounted.current) {
        setBusy(false)
        setStreaming('')
      }
    }
  }

  async function confirm() {
    if (busy || confirmed || !proposal?.id || proposal.revision == null) return
    // The conversation binds the confirmation to its tracked proposal and records the resulting task in history.
    setConfirmed(true)
    await send(proposal.spec?.review_only ? (execute ? 'Aprovar e executar' : 'Enviar para TI') : 'Gostei, pode implementar', {
      proposal_id: proposal.id,
      proposal_revision: proposal.revision,
    })
    setConfirmed(false)
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    void send(draftText)
  }

  return <div className={embedded ? 'chat-embedded' : 'chat-page'}>
    {!embedded && <PageHead title="Assistente" description="Consulte o ERP, o playbook e seu Outlook vinculado." actions={<Badge tone="purple">{areaNames[area]}</Badge>} />}
    {embedded && <header className="drawer-head"><div className="tool-head"><div className="bot-avatar"><Sparkles size={17} /></div><div><strong>Assistente</strong><p>{areaNames[area]}</p></div></div>
      <button className="icon-button" type="button" aria-label="Fechar assistente" onClick={onClose}><X size={19} /></button></header>}
    <div className="panel chat-panel">
      <div className="chat-toolbar">
        <button className={'icon-button' + (historyOpen ? ' selected' : '')} title="Histórico" aria-label="Histórico de conversas" aria-pressed={historyOpen} onClick={() => setHistoryOpen(!historyOpen)}><History size={17} /></button>
        <button className="button compact" disabled={busy || paging || projectBusy} onClick={() => select('new')}><Plus size={16} />Nova conversa</button>
        <button className="button compact" aria-pressed={temporary} disabled={busy || paging || projectBusy}
          onClick={() => { select('new', !temporary); setProjectForm(false) }}>Chat temporário</button>
        <a href="#/vinculos" className="button compact">Vínculos</a>
        <span className="spacer" /><Badge tone={session.mode.llm === 'mock' ? 'amber' : 'green'}>{session.mode.llm === 'mock' ? 'LLM mock' : 'LLM ativo'}</Badge>
      </div>
      <div className="chat-grid">
        {historyOpen && <aside className="chat-history"><h2>Conversas</h2>
          {history.pending && <Loading />}
          {!history.pending && !history.data?.conversations?.length && <p>Nenhuma conversa recente.</p>}
          {history.data?.conversations?.map((item) => <button key={item.id} disabled={busy || paging || projectBusy} className={item.id === activeConversation ? 'selected' : ''} onClick={() => { select(item.id); setProjectForm(false) }}>
            {item.title || 'Conversa'}{item.project_id && <small className="chat-project-name">{projects.data?.projects.find((project) => project.id === item.project_id)?.title}</small>}
          </button>)}
        </aside>}
        <div className="chat-thread">
          {temporary ? <p className="chat-mode-note">Chat temporário. As mensagens ficam nesta sessão.</p> : <div className="chat-project-tools">
            <label>Projeto <select aria-label="Projeto da conversa" value={activeProject} disabled={busy || projectBusy || paging}
              onChange={(event) => void changeProject(event.target.value)}>
              <option value="">Sem projeto</option>
              {projects.data?.projects.map((project) => <option key={project.id} value={project.id}>{project.title}</option>)}
            </select></label>
            <button className="button compact" disabled={busy || projectBusy} onClick={() => setProjectForm(!projectForm)}>Novo projeto</button>
            {projectForm && <form className="inline-form" onSubmit={(event) => void createProject(event)}>
              <input name="title" aria-label="Nome do projeto" maxLength={80} minLength={2} required />
              <button type="submit" className="button compact primary" disabled={busy || projectBusy}>Criar projeto</button>
            </form>}
            {summary && <details className="detail-block chat-checkpoint">
              <summary>Resumo deste chat</summary>
              {summary.objective && <p>{summary.objective}</p>}
              {([
                ['Decisões', summary.decisions], ['Pendências', summary.open_items], ['Detalhes', summary.details],
              ] as const).map(([label, notes]) => notes.length > 0 && <div key={label}>
                <strong>{label}</strong><ul>{notes.map((note, index) => <li key={note.message_id + ':' + index}>{note.text}</li>)}</ul>
              </div>)}
            </details>}
          </div>}
          <div className="chat-messages" role="log" aria-label="Mensagens da conversa" aria-live="polite">
            {activeConversation && (olderRemaining ?? history.data?.has_older) && messages[0]?.id != null &&
              <button className="button compact" disabled={busy || paging} onClick={() => void loadOlder()}>Carregar mensagens anteriores</button>}
            {history.pending && !messages.length && conversation !== 'new' && <Loading label="Buscando conversa…" />}
            {history.error !== undefined && <ErrorBox error={history.error} retry={history.reload} />}
            {!messages.length && (!history.pending || conversation === 'new') && <div className="chat-intro">
              <Empty title="Como posso ajudar?" description={'Consultas e propostas em ' + areaNames[area] + '.'} icon={Sparkles} />
              <div className="suggestions">{(suggestions[area] ?? defaultSuggestions).map((text) => <button className="button" key={text} onClick={() => void send(text)}>{text}</button>)}</div>
            </div>}
            {messages.map((message, index) => <Message key={message.id ?? index} message={message} execute={execute} track={index === latestGenerated} busy={busy}
              supersededOutlook={supersededOutlook.has(message.outlook?.draft?.id)}
              askOutlook={(text, outlook) => void send(text, undefined, outlook)}
              action={proposal?.id && proposal.revision != null && index === latestProposal &&
                !busy && !confirmed && !taskExists && canDevelop(session.role) ? () => void confirm() : undefined} />)}
            {streaming && <Message message={{ role: 'assistant', text: streaming }} />}
            {busy && !streaming && <Loading label="Preparando resposta…" />}
            <div ref={bottom} />
          </div>
          {error !== undefined && <ErrorBox error={error} />}
          <form className="compose" onSubmit={submit}>
            <textarea aria-label="Mensagem para o assistente" placeholder="Digite uma pergunta ou solicitação…" value={draftText} maxLength={4000} rows={2}
              onChange={(event) => setDraftText(event.target.value)} onKeyDown={(event) => {
                if (event.key === 'Enter' && !event.shiftKey) {
                  event.preventDefault()
                  void send(draftText)
                }
              }} />
            {busy ? <button type="button" className="button" aria-label="Cancelar resposta" onClick={() => controller.current?.abort()}><StopCircle size={19} /></button> :
              <button type="submit" className="button primary" disabled={!draftText.trim() || projectBusy || paging} aria-label="Enviar mensagem"><ArrowUp size={20} /></button>}
          </form>
        </div>
      </div>
    </div>
  </div>
}
