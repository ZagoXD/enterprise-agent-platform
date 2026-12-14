import { useCallback, useState, type FormEvent } from 'react'
import { ArrowRight, Link2, Mail, Send, Unlink } from 'lucide-react'
import type { OutlookAction, OutlookDraft, OutlookTurn } from './chatProtocol'
import { dateTime } from './model'
import { Badge, ErrorBox, Loading, PageHead, SectionHead, Success, useQuery } from './shared'
import { useWorkspace } from './workspace'

type OutlookStatus = { mode: string; connected: boolean; mailbox: string | null; available: boolean }

export function Connections({ result }: { result?: string }) {
  const { api } = useWorkspace()
  const linked = useQuery(useCallback(() => api.json<OutlookStatus>('/outlook'), [api]))
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>()
  const info = linked.data

  async function change() {
    setBusy(true)
    setError(undefined)
    try {
      if (info?.connected) {
        await api.json('/outlook', 'DELETE')
      } else {
        const result = await api.json<{ authorize_url?: string }>('/outlook/connect', 'POST')
        if (result.authorize_url) {
          window.location.assign(result.authorize_url)
          return
        }
      }
      linked.reload()
    } catch (caught) { setError(caught) }
    finally { setBusy(false) }
  }

  return <>
    <PageHead title="Vínculos" description="Gerencie as contas que o assistente pode acessar nesta sessão." />
    <section className="panel content-panel outlook-connection">
      <SectionHead title="Microsoft Outlook" />
      {linked.pending && <Loading />}
      {linked.error !== undefined && <ErrorBox error={linked.error} retry={linked.reload} />}
      {error !== undefined && <ErrorBox error={error} />}
      {result === 'erro' && !info?.connected && <p className="notice error" role="alert">O vínculo expirou ou foi interrompido. Tente conectar novamente.</p>}
      {result === 'cancelado' && <p className="muted" role="status">O vínculo foi cancelado na Microsoft.</p>}
      {result === 'conta-incorreta' && <p className="notice error" role="alert">Entre com a conta Microsoft autorizada para o teste.</p>}
      {info && <>
        <div className="tool-head"><Mail size={18} /><Badge tone={info.connected ? 'green' : 'slate'}>{info.connected ? 'Conectado' : 'Desvinculado'}</Badge>
          {info.mode === 'mock' && <Badge tone="amber">Caixa simulada</Badge>}</div>
        {info.mailbox && <p>{info.mailbox}</p>}
        <p>{info.available ? 'O Assistente pode consultar mensagens e preparar respostas. Cada envio exige sua confirmação.' : 'A integração precisa ser configurada no servidor.'}</p>
        {info.available && <div className="inline-actions">
          <button type="button" className="button" disabled={busy} onClick={() => void change()}>
            {info.connected ? <Unlink size={16} /> : <Link2 size={16} />}
            {info.connected ? 'Desvincular Outlook' : 'Vincular Outlook'}
          </button>
          {info.connected && <a className="button primary" href="#/chat">Abrir no assistente <ArrowRight size={16} /></a>}
        </div>}
      </>}
    </section>
  </>
}

function Preview({ draft }: { draft: OutlookDraft }) {
  const { api } = useWorkspace()
  const [body, setBody] = useState(draft.body)
  const [status, setStatus] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>()
  async function complete(send: boolean) {
    if (busy || status) return
    setBusy(true)
    setError(undefined)
    const endpoint = '/outlook/drafts/' + draft.id
    try {
      if (send) {
        const outcome = await api.json<{ mode: string }>(endpoint + '/send', 'POST', { body })
        setStatus(outcome.mode === 'mock' ? 'Envio simulado registrado em Itens enviados.' : 'A Microsoft aceitou a mensagem para envio.')
      } else {
        await api.json(endpoint, 'DELETE')
        setStatus('Prévia descartada.')
      }
    } catch (caught) { setError(caught) }
    finally { setBusy(false) }
  }
  return status ? <Success>{status}</Success> :
    <div className="stacked-form confirm-form">
      <SectionHead title="Prévia do e-mail" />
      <dl className="facts"><div><dt>De</dt><dd>{draft.from}</dd></div><div><dt>Para</dt><dd>{draft.to.join(', ')}</dd></div>
        <div><dt>Assunto</dt><dd>{draft.subject}</dd></div></dl>
      <label>Mensagem para revisar<textarea value={body} maxLength={5000} rows={5}
        onChange={(event) => setBody(event.target.value)} /></label>
      {error !== undefined && <ErrorBox error={error} />}
      <div className="inline-actions">
        <button type="button" className="button primary" disabled={busy || !body.trim()} onClick={() => void complete(true)}><Send size={16} />Confirmar envio</button>
        <button type="button" className="button" disabled={busy} onClick={() => void complete(false)}>Descartar prévia</button>
      </div>
    </div>
}

export function OutlookCard({ result, ask, busy }: { result: OutlookTurn; ask?: (text: string, action: OutlookAction) => void; busy: boolean }) {
  const reply = result.detail && !result.sent ? result.messages?.[0] : undefined
  function prepare(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const fields = new FormData(event.currentTarget)
    const body = String(fields.get('body') ?? '').trim()
    if (!body || busy) return
    ask?.(body, reply ? { kind: 'prepare', message_id: reply.id } : {
      kind: 'prepare', to: String(fields.get('to')), subject: String(fields.get('subject')),
    })
  }
  return <section className="tool-card outlook-card" aria-label="Resultado do Outlook">
    <div className="tool-head"><Mail size={16} /><strong>Outlook</strong><Badge tone="purple">MCP</Badge></div>
    {result.link_required && <a className="button compact" href="#/vinculos">Abrir Vínculos</a>}
    {result.messages && <ol className="outlook-messages" aria-label="Mensagens do Outlook">
      {result.messages.map((mail) => <li key={mail.id} className="outlook-message">
        <strong>{mail.subject || 'Sem assunto'}</strong>
        <small>{mail.from}{mail.received_at && ' · ' + dateTime(mail.received_at)}</small>
        {result.detail
          ? <p className="outlook-mail-body">{mail.body}</p>
          : <button className="button compact" type="button" disabled={!ask || busy}
            onClick={() => ask?.('Ler e-mail selecionado', { kind: 'read', message_id: mail.id })}>Ler e-mail</button>}
      </li>)}
    </ol>}
    {(result.compose || reply) && <form className="stacked-form" onSubmit={prepare}>
      {result.compose && <>
        <label>Destinatário<input name="to" type="email" required /></label>
        <label>Assunto<input name="subject" maxLength={180} required /></label>
      </>}
      <label>{reply ? 'Instrução para a resposta' : 'Mensagem'}
        <textarea name="body" rows={3} maxLength={2500} required
          placeholder={reply ? 'Ex. Responda com: Recebi, obrigada.' : undefined} />
      </label>
      <button type="submit" className="button primary" disabled={!ask || busy}>{reply ? 'Preparar resposta' : 'Revisar e-mail'}</button>
    </form>}
    {result.draft && <Preview draft={result.draft} />}
  </section>
}
