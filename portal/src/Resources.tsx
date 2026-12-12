import { useCallback, useState, type FormEvent } from 'react'
import { BookOpen, Brain, Download, File as FileIcon, FilePlus2, Pencil, Plus, Search, ShieldCheck, Trash2 } from 'lucide-react'
import { download, query } from './api'
import { areaNames } from './areas'
import { dateTime } from './model'
import { Badge, DataTable, Empty, ErrorBox, Loading, PageHead, SectionHead, Success, useQuery } from './shared'
import { canDevelop, isAdmin, useWorkspace } from './workspace'

type Document = { id: string; title: string; area: string; body: string; version: number; tags: string[]; status: string }
type Entry = { id: string; body: string; area: string; scope: string; status: string; source_conversation_id?: string | null }
type FileEntry = { id: string; name: string; size: number }

function Markdown({ content }: { content: string }) {
  return <div className="prose">{content.split(/\n\s*\n/).map((block, index) => {
    const title = /^#{1,6}\s+(.+)$/.exec(block)
    if (title) return <h3 key={index}>{title[1]}</h3>
    const lines = block.split('\n')
    if (lines.every((line) => /^[-*]\s+/.test(line))) {
      return <ul key={index}>{lines.map((line, row) => <li key={row}>{line.slice(2).replace(/\*\*/g, '')}</li>)}</ul>
    }
    return <p key={index}>{block.replace(/\*\*/g, '')}</p>
  })}</div>
}

export function Playbook() {
  const { api, area, session } = useWorkspace()
  const [search, setSearch] = useState('')
  const [selected, setSelected] = useState('')
  const [pendingVersion, setPendingVersion] = useState<{ id: string; version: number }>()
  const [notice, setNotice] = useState('')
  const [actionError, setActionError] = useState<unknown>()
  const [busy, setBusy] = useState(false)
  const load = useCallback(() => api.json<{ documents: Document[] }>('/playbook' + query({ area, q: search })), [api, area, search])
  const book = useQuery(load)
  const docs = book.data?.documents ?? []
  const active = docs.find((doc) => doc.id === selected) ?? docs[0]

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    setSearch(String(new FormData(event.currentTarget).get('q')).trim())
  }

  async function suggest(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!active) return
    const body = String(new FormData(event.currentTarget).get('body')).trim()
    if (!body) return
    setBusy(true)
    setActionError(undefined)
    setNotice('')
    try {
      const draft = await api.json<{ id: string; version: number }>('/playbook', 'POST', { id: active.id, body })
      setPendingVersion(draft)
      setNotice('Versão ' + draft.version + ' registrada como rascunho para revisão.')
    } catch (caught) {
      setActionError(caught)
    } finally {
      setBusy(false)
    }
  }

  async function approve(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!active) return
    const version = Number(new FormData(event.currentTarget).get('version'))
    if (!Number.isInteger(version) || version < 1) return
    setBusy(true)
    setActionError(undefined)
    setNotice('')
    try {
      await api.json('/playbook/' + encodeURIComponent(active.id) + '/approve', 'POST', { version })
      setPendingVersion(undefined)
      setNotice('Versão aprovada e publicada no playbook.')
      book.reload()
    } catch (caught) {
      setActionError(caught)
    } finally {
      setBusy(false)
    }
  }

  return <>
    <PageHead title="Playbook" description="Encontre as orientações e critérios aprovados para sua área." />
    <form className="panel filterbar" onSubmit={submit}>
      <label className="grow">Buscar no playbook<input type="search" name="q" placeholder="Ex. contagem de notas fiscais" maxLength={120} /></label>
      <button className="button primary" type="submit"><Search size={16} />Buscar</button>
    </form>
    {book.pending && <Loading label="Consultando playbook…" />}
    {book.error !== undefined && <ErrorBox error={book.error} retry={book.reload} />}
    {book.data && !docs.length && <Empty title="Nenhum documento encontrado" description="Tente outro termo de busca." icon={BookOpen} />}
    {active && <div className="resource-split">
      <section className="panel content-panel doc-list" aria-label="Documentos">
        <SectionHead title="Documentos" />
        {docs.map((doc) => <button key={doc.id} className={'doc-link' + (doc.id === active.id ? ' selected' : '')} onClick={() => setSelected(doc.id)}>
          <BookOpen size={17} /><span><strong>{doc.title}</strong><small>{areaNames[doc.area] ?? 'Política transversal'}</small></span></button>)}
      </section>
      <article className="panel content-panel document">
        <SectionHead title={active.title} action={<Badge tone="green">Versão {active.version}</Badge>} />
        <div className="badges">{active.tags?.map((tag) => <Badge key={tag}>{tag}</Badge>)}</div>
        <Markdown content={active.body} />
        {notice && <Success>{notice}</Success>}
        {actionError !== undefined && <ErrorBox error={actionError} />}
        {canDevelop(session.role) && <details className="detail-block" key={active.id + '-' + active.version}>
          <summary>Propor nova versão</summary>
          <form className="stacked-form" onSubmit={(event) => void suggest(event)}>
            <label>Conteúdo do rascunho<textarea name="body" defaultValue={active.body} rows={7} required maxLength={10000} /></label>
            <button className="button form-action" disabled={busy} type="submit">Enviar para revisão</button>
          </form>
        </details>}
        {isAdmin(session.role) && <details className="detail-block" key={active.id + '-' + pendingVersion?.version}>
          <summary>Aprovar versão revisada</summary>
          <form className="inline-form" onSubmit={(event) => void approve(event)}>
            <label>Versão<input type="number" name="version" min={1} max={10000} required defaultValue={pendingVersion?.id === active.id ? pendingVersion.version : undefined} /></label>
            <button className="button" disabled={busy} type="submit">Publicar versão</button>
          </form>
        </details>}
      </article>
    </div>}
  </>
}

type AuditRecord = { id: number; action: string; area: string | null; date: string; detail?: unknown }
type AuditUsage = { area: string; model: string; calls: number; reserved_micros: number; actual_micros: number | null }

export function Audit() {
  const { api } = useWorkspace()
  const load = useCallback(() => api.json<{ entries: AuditRecord[]; usage: AuditUsage[] }>('/admin/audit'), [api])
  const audit = useQuery(load, 10_000)
  const usd = new Intl.NumberFormat('pt-BR', { style: 'currency', currency: 'USD', maximumFractionDigits: 6 })
  return <>
    <PageHead title="Auditoria" description="Consulte eventos do portal e o consumo de processamento de linguagem." />
    {audit.pending && <Loading />}
    {audit.error !== undefined && <ErrorBox error={audit.error} retry={audit.reload} />}
    {audit.data && <>
      <section className="panel content-panel"><SectionHead title="Consumo do assistente neste mês" />
        {audit.data.usage.length === 0 ? <Empty title="Sem processamento real registrado" icon={Brain} /> : <DataTable
          columns={['Área', 'Modelo', 'Chamadas', 'Reservado', 'Valor apurado']}
          rows={audit.data.usage.map((row) => [areaNames[row.area] ?? row.area, row.model, row.calls, usd.format(row.reserved_micros / 1_000_000),
            row.actual_micros === null ? 'Pendente' : usd.format(row.actual_micros / 1_000_000)])} />}
      </section>
      <section className="panel content-panel"><SectionHead title="Atividade auditada" />
        {audit.data.entries.length === 0 ? <Empty title="Nenhum evento registrado" icon={ShieldCheck} /> : <DataTable
          columns={['Horário', 'Área', 'Ação', 'Evento']}
          rows={audit.data.entries.map((entry) => [dateTime(entry.date), entry.area ? areaNames[entry.area] ?? entry.area : 'Geral', entry.action,
            entry.detail && typeof entry.detail === 'object' ? <details className="detail-block"><summary>#{entry.id}</summary><pre className="event-code">{JSON.stringify(entry.detail, null, 2)}</pre></details> : '#' + entry.id])} />}
      </section>
    </>}
  </>
}

export function Memory({ selectedId }: { selectedId?: string }) {
  const { api, area } = useWorkspace()
  const [error, setError] = useState<unknown>()
  const [notice, setNotice] = useState('')
  const [busy, setBusy] = useState(false)
  const [editing, setEditing] = useState<Entry | null>(null)
  const [deleting, setDeleting] = useState('')
  const load = useCallback(() => api.json<{ entries: Entry[] }>('/memory'), [api])
  const memory = useQuery(load)
  const loadPreferences = useCallback(() => api.json<{ enabled: boolean }>('/memory/preferences'), [api])
  const preferences = useQuery(loadPreferences)

  async function action(work: () => Promise<unknown>, message: string) {
    setBusy(true)
    setError(undefined)
    setNotice('')
    try {
      await work()
      setNotice(message)
      setEditing(null)
      setDeleting('')
      memory.reload()
    } catch (caught) {
      setError(caught)
    } finally {
      setBusy(false)
    }
  }

  function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = event.currentTarget
    const body = String(new FormData(form).get('body')).trim()
    if (!body) return
    void action(async () => {
      if (editing) await api.json('/memory/' + editing.id, 'PATCH', { body })
      else await api.json('/memory', 'POST', { area, body })
      form.reset()
    }, editing ? 'Memória atualizada.' : 'Sugestão registrada. Revise antes de confirmar.')
  }

  return <>
    <PageHead title="Memória do assistente" description="Consulte, confirme e remova preferências associadas à sua conta." />
    <section className="panel content-panel">
      <SectionHead title="Memória entre chats" description="Use preferências confirmadas e conversas relacionadas no mesmo projeto." />
      {preferences.error !== undefined && <ErrorBox error={preferences.error} retry={preferences.reload} />}
      {preferences.data && <label className="inline-actions memory-switch">
        <input type="checkbox" checked={preferences.data.enabled} disabled={busy} onChange={(event) => {
          const enabled = event.target.checked
          void action(async () => {
            await api.json('/memory/preferences','PATCH',{ enabled })
            preferences.reload()
          }, enabled ? 'Memória entre chats ligada.' : 'Memória entre chats desligada.')
        }} /> Usar memória entre chats
      </label>}
    </section>
    <section className="panel content-panel">
      <SectionHead title={editing ? 'Editar preferência' : 'Sugerir preferência'} description={editing ? undefined : 'Exemplo de preferência: prefiro gráficos diários.'} />
      <form className="inline-form" key={editing?.id ?? 'new'} onSubmit={save}>
        <input name="body" className="grow" aria-label="Preferência" placeholder="Digite uma preferência de trabalho…" required maxLength={300} defaultValue={editing?.body} />
        <button type="submit" className="button primary" disabled={busy}>{editing ? <Pencil size={16} /> : <Plus size={16} />}{editing ? 'Salvar' : 'Sugerir'}</button>
        {editing && <button type="button" className="button" onClick={() => setEditing(null)}>Cancelar edição</button>}
      </form>
    </section>
    {error !== undefined && <ErrorBox error={error} />}
    {notice && <Success>{notice}</Success>}
    {memory.pending && <Loading />}
    {memory.error !== undefined && <ErrorBox error={memory.error} retry={memory.reload} />}
    {memory.data && <section className="panel content-panel">
      <SectionHead title="Preferências registradas" />
      {memory.data.entries.length === 0 && <Empty title="Sem memórias registradas" icon={Brain} />}
      {memory.data.entries.slice().sort((left, right) => Number(right.id === selectedId) - Number(left.id === selectedId)).map((entry) => <article className={entry.id === selectedId ? 'entry selected-memory' : 'entry'} key={entry.id}>
        <div><p>{entry.body}</p><span>{areaNames[entry.area] || 'Pessoal'} · {entry.scope === 'individual' ? 'Individual' : entry.scope}</span></div>
        {entry.source_conversation_id && <a href={'#/chat/' + entry.area + '/' + entry.source_conversation_id}>Abrir chat de origem</a>}
        <Badge tone={entry.status === 'approved' ? 'green' : 'amber'}>{entry.status === 'approved' ? 'Confirmada' : 'A confirmar'}</Badge>
        <div className="inline-actions">
          {entry.status !== 'approved' && <button className="button compact" disabled={busy} onClick={() => void action(
            () => api.json('/memory/' + entry.id, 'PATCH', { status: 'approved' }), 'Preferência confirmada.',
          )}><ShieldCheck size={16} />Confirmar</button>}
          <button aria-label="Editar memória" className="icon-button" disabled={busy} onClick={() => setEditing(entry)}><Pencil size={16} /></button>
          {entry.id === deleting ? <><button className="button danger compact" disabled={busy} onClick={() => void action(
            () => api.json('/memory/' + entry.id, 'DELETE'), 'Memória removida.',
          )}>Confirmar exclusão</button><button className="button compact" onClick={() => setDeleting('')}>Cancelar</button></> :
            <button className="button compact" disabled={busy} onClick={() => setDeleting(entry.id)}><Trash2 size={16} />Esquecer</button>}
        </div>
      </article>)}
    </section>}
  </>
}

function fileSize(bytes: number) {
  if (bytes < 1024) return String(bytes) + ' B'
  return new Intl.NumberFormat('pt-BR', { maximumFractionDigits: 1 }).format(bytes / 1024) + ' KB'
}

export function Files() {
  const { api, area, session } = useWorkspace()
  const [error, setError] = useState<unknown>()
  const [notice, setNotice] = useState('')
  const [busy, setBusy] = useState(false)
  const [deleting, setDeleting] = useState('')
  const load = useCallback(() => api.json<{ files: FileEntry[] }>('/files' + query({ area })), [api, area])
  const result = useQuery(load)

  async function action(work: () => Promise<unknown>, message: string, reload = false) {
    setBusy(true)
    setError(undefined)
    setNotice('')
    try {
      await work()
      setNotice(message)
      if (reload) result.reload()
    } catch (caught) {
      setError(caught)
    } finally {
      setBusy(false)
    }
  }

  function upload(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = event.currentTarget
    const file = new FormData(form).get('file')
    if (!(file instanceof File) || !file.size) return
    void action(async () => {
      await api.request('/files' + query({ area }), {
        method: 'POST', body: file,
        headers: {
          'Content-Type': file.type || 'application/octet-stream',
          'X-Filename': file.name.normalize('NFKD').replace(/[^\w. -]/g, '_'),
        },
      })
      form.reset()
    }, 'Arquivo armazenado.', true)
  }

  return <section className="panel content-panel">
    <SectionHead title="Arquivos da área" description="Consulte arquivos registrados para este setor." />
    {canDevelop(session.role) && <form className="inline-form upload-form" onSubmit={upload}>
      <label className="grow">Selecionar arquivo<input type="file" name="file" accept=".csv,.xlsx" required /></label>
      <button className="button primary" type="submit" disabled={busy}><FilePlus2 size={16} />Enviar arquivo</button>
    </form>}
    {error !== undefined && <ErrorBox error={error} />}
    {notice && <Success>{notice}</Success>}
    {result.pending && <Loading />}
    {result.error !== undefined && <ErrorBox error={result.error} retry={result.reload} />}
    {result.data && (result.data.files.length === 0 ? <Empty title="Nenhum arquivo disponível" icon={FileIcon} /> :
      <DataTable columns={['Arquivo', 'Tamanho', 'Ações']} rows={result.data.files.map((file) => [
        file.name, fileSize(file.size), <div className="inline-actions">
          <button className="button compact" disabled={busy} onClick={() => void action(() => download(api, '/files/' + file.id, file.name), 'Download iniciado.')}><Download size={16} />Baixar</button>
          {canDevelop(session.role) && (deleting === file.id ? <>
            <button className="button danger compact" disabled={busy} onClick={() => void action(
              () => api.json('/files/' + file.id, 'DELETE'), 'Arquivo removido.', true,
            )}>Confirmar exclusão</button><button className="button compact" onClick={() => setDeleting('')}>Cancelar</button>
          </> : <button aria-label={'Remover ' + file.name} className="icon-button" disabled={busy} onClick={() => setDeleting(file.id)}><Trash2 size={16} /></button>)}
        </div>,
      ])} />)}
  </section>
}
