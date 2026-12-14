import { useCallback, useRef, useState } from 'react'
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

function Preview({ draft, superseded, waiting }: { draft: OutlookDraft; superseded: boolean; waiting: boolean }) {
  const { api } = useWorkspace()
  const [status, setStatus] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>()
  const submitting = useRef(false)
  async function complete() {
    if (submitting.current || status || superseded || waiting) return
    submitting.current = true
    setBusy(true)
    setError(undefined)
    try {
      const outcome = await api.json<{ mode: string }>('/outlook/drafts/' + draft.id + '/send', 'POST', {})
      setStatus(outcome.mode === 'mock' ? 'Envio simulado registrado em Itens enviados.' : 'A Microsoft aceitou a mensagem para envio.')
    } catch (caught) { setError(caught) }
    finally { submitting.current = false; setBusy(false) }
  }
  return status ? <Success>{status}</Success> :
    <div className="stacked-form confirm-form">
      <SectionHead title={superseded ? 'Prévia substituída' : 'Prévia do e-mail'} />
      <dl className="facts"><div><dt>De</dt><dd>{draft.from}</dd></div><div><dt>Para</dt><dd>{draft.to.join(', ')}</dd></div>
        <div><dt>Assunto</dt><dd>{draft.subject}</dd></div></dl>
      <p className="outlook-mail-body">{draft.body}</p>
      {error !== undefined && <ErrorBox error={error} />}
      {!superseded && <button type="button" className="button primary" disabled={busy || waiting} onClick={() => void complete()}><Send size={16} />Confirmar envio</button>}
    </div>
}

export function OutlookCard({ result, ask, busy, superseded }: { result: OutlookTurn; ask?: (text: string, action: OutlookAction) => void; busy: boolean; superseded: boolean }) {
  if (!result.messages && !result.draft && !result.link_required) return null
  return <section className="tool-card outlook-card" aria-label="Resultado do Outlook">
    <div className="tool-head"><Mail size={16} /><strong>Outlook</strong><Badge tone="purple">MCP</Badge></div>
    {result.link_required && <a className="button compact" href="#/vinculos">Abrir Vínculos</a>}
    {result.messages && <ol className="outlook-messages" aria-label="Mensagens do Outlook">
      {result.messages.map((mail) => <li key={mail.id} className="outlook-message">
        <strong>{mail.subject || 'Sem assunto'}</strong>
        <small>{mail.sender_name && mail.sender_name !== mail.from && mail.sender_name + ' · '}{mail.from}{mail.received_at && ' · ' + dateTime(mail.received_at)}</small>
        {result.detail
          ? <p className="outlook-mail-body">{mail.body}</p>
          : <button className="button compact" type="button" disabled={!ask || busy}
            onClick={() => ask?.('Ler e-mail selecionado', { kind: 'read', message_id: mail.id })}>Ler e-mail</button>}
      </li>)}
    </ol>}
    {result.draft && <Preview draft={result.draft} superseded={superseded} waiting={busy} />}
  </section>
}
