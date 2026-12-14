import { useCallback, useState, type FormEvent } from 'react'
import { ArrowRight, Link2, Mail, Send, Unlink } from 'lucide-react'
import { dateTime } from './model'
import { Badge, ErrorBox, Loading, PageHead, SectionHead, Success, useQuery } from './shared'
import { useWorkspace } from './workspace'

type OutlookStatus = { mode: string; connected: boolean; mailbox: string | null; available: boolean }
type Mail = { id: string; subject: string; from: string; received_at: string; body: string }
type Draft = { id: string; from: string; to: string[]; subject: string; body: string }
type Turn = { text?: string; messages?: Mail[]; draft?: Draft }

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
    } catch (caught) {
      setError(caught)
    } finally {
      setBusy(false)
    }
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
        <p>{info.available ? 'Permite consultar mensagens e preparar respostas. Cada envio exige sua confirmação.' : 'A integração precisa ser configurada no servidor.'}</p>
        {info.available && <div className="inline-actions">
          <button type="button" className="button" disabled={busy} onClick={() => void change()}>
            {info.connected ? <Unlink size={16} /> : <Link2 size={16} />}
            {info.connected ? 'Desvincular Outlook' : 'Vincular Outlook'}
          </button>
          {info.connected && <a className="button primary" href="#/outlook">Abrir no assistente <ArrowRight size={16} /></a>}
        </div>}
      </>}
    </section>
  </>
}

export function OutlookAssistant() {
  const { api } = useWorkspace()
  const linked = useQuery(useCallback(() => api.json<OutlookStatus>('/outlook'), [api]), 15_000)
  const [text, setText] = useState('')
  const [selected, setSelected] = useState<Mail>()
  const [messages, setMessages] = useState<Mail[]>([])
  const [answer, setAnswer] = useState('')
  const [draft, setDraft] = useState<Draft>()
  const [composing, setComposing] = useState(false)
  const [recipient, setRecipient] = useState('')
  const [subject, setSubject] = useState('')
  const [accepted, setAccepted] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>()

  async function ask(prompt: string, messageId?: string, newMail = false) {
    if (!prompt.trim() || busy || draft) return
    setBusy(true)
    setError(undefined)
    setAccepted(false)
    try {
      const out = await api.json<Turn>('/outlook/assistant', 'POST', {
        text: prompt,
        ...(newMail ? { to: recipient, subject } : { message_id: messageId }),
      })
      if (out.messages && !messageId) setMessages(out.messages)
      setAnswer(out.text ?? '')
      setDraft(out.draft)
      if (out.messages?.length === 1 && messageId) setSelected(out.messages[0])
      if (out.messages && !messageId) setSelected(undefined)
      if (out.draft) setComposing(false)
      return true
    } catch (caught) {
      setError(caught)
      linked.reload()
    } finally {
      setBusy(false)
    }
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const submitted = text
    void ask(submitted, selected?.id, composing).then((success) => {
      if (success) setText((current) => current === submitted ? '' : current)
    })
  }

  async function complete(send: boolean) {
    if (!draft || busy) return
    setBusy(true)
    setError(undefined)
    const destination = '/outlook/drafts/' + draft.id
    try {
      if (send) await api.json(destination + '/send', 'POST', { body: draft.body })
      else await api.json(destination, 'DELETE')
      setAccepted(send)
    } catch (caught) {
      setError(caught)
      linked.reload()
    } finally {
      setDraft(undefined)
      setBusy(false)
    }
  }

  const info = linked.data
  return <>
    <PageHead title="Assistente de Outlook" description="Consulte sua caixa e revise respostas antes de enviá-las." actions={<a href="#/vinculos" className="button">Vínculos</a>} />
    {linked.pending && <Loading />}
    {linked.error !== undefined && <ErrorBox error={linked.error} retry={linked.reload} />}
    {info && !info.connected && <section className="panel content-panel">
      <SectionHead title="Conecte seu Outlook" />
      <a href="#/vinculos" className="button primary">Ir para Vínculos</a>
    </section>}
    {info?.connected && <div className="outlook-workspace">
      <section className="panel content-panel outlook-inbox">
        <SectionHead title="Mensagens" />
        <p className="muted">{info.mailbox}</p>
        <div className="inline-actions">
          <button className="button compact" type="button" disabled={busy || !!draft} onClick={() => void ask('Liste os e-mails recentes')}>Caixa de entrada</button>
          <button className="button compact" type="button" disabled={busy || !!draft} onClick={() => void ask('Liste os itens enviados')}>Itens enviados</button>
        </div>
        <div className="outlook-messages" aria-label="Mensagens do Outlook">
          {messages.map((mail) => <button key={mail.id} type="button" className="outlook-message"
            aria-pressed={selected?.id === mail.id} disabled={busy || !!draft}
            onClick={() => { setSelected(mail); setComposing(false); void ask('Leia este e-mail', mail.id) }}>
            <strong>{mail.subject || 'Sem assunto'}</strong>
            <small>{mail.from} · {mail.received_at ? dateTime(mail.received_at) : ''}</small>
            <span>{mail.body}</span>
          </button>)}
        </div>
      </section>
      <section className="panel content-panel outlook-chat">
        <SectionHead title={composing ? 'Novo e-mail' : 'Conversa com o assistente'} />
        <div role="log" aria-label="Resposta de Outlook">
          {selected && <div className="tool-card"><strong>{selected.subject}</strong><p>{selected.body}</p></div>}
          {answer && <p className="bubble">{answer}</p>}
          {accepted && <Success>{info.mode === 'mock' ? 'Envio simulado registrado em Itens enviados.' : 'A Microsoft aceitou a mensagem para envio.'}</Success>}
        </div>
        {error !== undefined && <ErrorBox error={error} />}
        {draft ? <form className="stacked-form confirm-form" onSubmit={(event) => { event.preventDefault(); void complete(true) }}>
          <SectionHead title="Prévia do e-mail" />
          <dl className="facts"><div><dt>De</dt><dd>{draft.from}</dd></div><div><dt>Para</dt><dd>{draft.to.join(', ')}</dd></div>
            <div><dt>Assunto</dt><dd>{draft.subject}</dd></div></dl>
          <label>Mensagem para revisar<textarea value={draft.body} maxLength={5000} rows={5} required
            onChange={(event) => setDraft({ ...draft, body: event.target.value })} /></label>
          <div className="inline-actions">
            <button type="submit" className="button primary" disabled={busy || !draft.body.trim()}><Send size={16} />Confirmar envio</button>
            <button type="button" className="button" disabled={busy} onClick={() => void complete(false)}>Descartar prévia</button>
          </div>
        </form> : <form className="stacked-form" onSubmit={submit}>
          {!composing && <div className="inline-actions">
            <button type="button" className="button compact" disabled={busy} onClick={() => { setComposing(true); setSelected(undefined) }}>Novo e-mail</button>
            <button type="button" className="button compact" disabled={busy} onClick={() => void ask('Resuma os e-mails não lidos')}>Resumir não lidos</button>
          </div>}
          {composing && <>
            <label>Destinatário<input type="email" value={recipient} onChange={(event) => setRecipient(event.target.value)} required /></label>
            <label>Assunto<input value={subject} maxLength={180} onChange={(event) => setSubject(event.target.value)} required /></label>
          </>}
          <label>{composing ? 'Mensagem' : 'Mensagem para o assistente de Outlook'}
            <textarea value={text} rows={3} maxLength={2500}
              placeholder={selected ? 'Ex.: responda que vou encaminhar amanhã' : 'Ex.: liste os e-mails recentes'}
              onChange={(event) => setText(event.target.value)} required />
          </label>
          <div className="inline-actions">
            <button className="button primary" type="submit" disabled={busy || !text.trim()}>{composing ? 'Revisar e-mail' : 'Enviar ao assistente'}</button>
            {composing && <button type="button" className="button" disabled={busy} onClick={() => setComposing(false)}>Voltar</button>}
          </div>
        </form>}
        {busy && <Loading label="Aguardando Outlook…" />}
      </section>
    </div>}
  </>
}
