import { useEffect, useMemo, useState, type FormEvent, type ReactNode } from 'react'
import {
  Bell, BookOpen, Brain, ChevronDown, ChevronLeft, ChevronRight, ChevronUp, Command,
  ClipboardList, FolderOpen, GitPullRequest, House, Link2, LogOut, Menu, Search, Shield, Sparkles, X,
} from 'lucide-react'
import { AgentLogs, AssistantAdmin } from './AgentOperations'
import { ApiError, client, type Session } from './api'
import { areas, areaNames, samples, type Area } from './areas'
import { Chat } from './Chat'
import { Activity, Home, Technology } from './Home'
import { Hub, TaskDetail, Workers } from './Hub'
import { Connections, OutlookAssistant } from './Outlook'
import { Audit, Files, Memory, Playbook } from './Resources'
import { ArrowLink, Badge, DataTable, Empty, ErrorBox, Loading, PageHead, SectionHead } from './shared'
import { GeneratedApp, usePublishedApps } from './modules/GeneratedApps'
import { Directory, Invoices } from './modules/Invoices'
import { Inventory } from './modules/Inventory'
import { Purchases } from './modules/Purchases'
import { AgentInvoiceDashboard, purchaseExportEnabled } from './modules/features'
import { WorkspaceContext, canDevelop, isAdmin } from './workspace'

const anonymous = client()
const navigation = [
  { id: 'home', href: '#/', label: 'Início', icon: House },
  { id: 'search', href: '#/playbook', label: 'Buscar', icon: Search },
  { id: 'activity', href: '#/activity', label: 'Atividade', icon: Bell },
  { id: 'playbook', href: '#/playbook', label: 'Playbook', icon: BookOpen },
  { id: 'chat', href: '#/chat', label: 'Assistente', icon: Sparkles },
  { id: 'hub', href: '#/hub', label: 'Development Hub', icon: GitPullRequest },
  { id: 'memory', href: '#/memory', label: 'Memória do assistente', icon: Brain },
]

function Logo({ compact = false }: { compact?: boolean }) {
  return <div className="brand">
    <img src="/favicon.svg" alt="" width={compact ? 36 : 44} height={compact ? 36 : 44} />
    {!compact && <div><strong>Enterprise Agent</strong><small>Platform</small></div>}
  </div>
}

function Login({ onLogin }: { onLogin: (session: Session) => void }) {
  const [username, setUsername] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>()
  async function signIn(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    setBusy(true)
    setError(undefined)
    try {
      const data = new FormData(event.currentTarget)
      const session = await anonymous.json<Session>('/login', 'POST', { username, password: data.get('password') })
      onLogin(session)
    } catch (caught) {
      setError(caught)
    } finally {
      setBusy(false)
    }
  }
  return <main className="login-page">
    <section className="login-aside">
      <Logo />
      <div className="login-copy"><span className="hero-icon"><Command size={16} /> Sandbox corporativo</span>
        <h1>Portal corporativo</h1>
        <p>O portal para consultar informações, transformar ideias em propostas e acompanhar a entrega dos agentes.</p>
      </div>
      <div className="hero-decoration hero-orbit one" /><div className="hero-decoration hero-orbit two" /><div className="hero-decoration hero-orbit three" />
      <footer><span className="stage-dot stage-green" /> Dados sintéticos · ambiente local</footer>
    </section>
    <section className="login-form">
      <Logo />
      <div><h2>Entre no portal</h2><p>Use a conta de demonstração de sua área.</p></div>
      <form className="stacked-form" onSubmit={(event) => void signIn(event)}>
        <label>Usuário<input autoComplete="username" name="username" required value={username} onChange={(event) => setUsername(event.target.value)} placeholder="comercial.keyuser" /></label>
        <label>Senha<input autoComplete="current-password" name="password" required type="password" placeholder="••••••••••••" /></label>
        {error !== undefined && <ErrorBox error={error} />}
        <button className="button primary login-submit" type="submit" disabled={busy}>{busy ? 'Entrando…' : 'Entrar no portal'}<ChevronRight size={18} /></button>
      </form>
      <details className="demo-help">
        <summary>Contas da demonstração local</summary>
        <p>Selecione uma conta para preencher o usuário.</p>
        <div className="badges">{[
          ['Comercial', 'comercial.keyuser'], ['Compras', 'compras.keyuser'], ['RH', 'rh.keyuser'], ['TI', 'ti.admin'], ['Direção', 'direcao.admin'],
        ].map(([label, user]) => <button key={user} className="button compact" type="button" onClick={() => setUsername(user!)}>{label}</button>)}</div>
        <p>Senha de demonstração <code>SandboxDemo!2026</code></p>
      </details>
    </section>
  </main>
}

function Denied() {
  return <section className="panel content-panel"><Empty title="Acesso restrito" description="403 · Seu perfil não está autorizado a abrir esta área." icon={Shield}
    action={<ArrowLink href="#/">Voltar ao início</ArrowLink>} /></section>
}

type Tab = { id: string; label: string; content: () => ReactNode }
const fileTab: Tab = { id: 'files', label: 'Arquivos', content: () => <Files /> }

function Module({ area, tabId }: { area: Area; tabId?: string }) {
  const Dashboard = AgentInvoiceDashboard
  const published = usePublishedApps(area.id)
  let tabs: Tab[]
  switch (area.id) {
    case 'comercial':
      tabs = [
        { id: 'invoices', label: 'Notas fiscais', content: () => <Invoices /> },
        { id: 'customers', label: 'Clientes', content: () => <Directory type="customers" /> },
      ]
      if (Dashboard) tabs.push({
        id: 'dashboard', label: 'Dashboard de notas', content: () => <Dashboard />,
      })
      break
    case 'faturamento':
    case 'fiscal':
      tabs = [{ id: 'invoices', label: 'Notas fiscais', content: () => <Invoices /> }]
      break
    case 'compras':
      tabs = [{ id: 'orders', label: 'Pedidos', content: () => <Purchases exportEnabled={purchaseExportEnabled} /> }]
      break
    case 'supply':
      tabs = [{ id: 'inventory', label: 'Estoque', content: () => <Inventory /> }, { id: 'products', label: 'Produtos', content: () => <Directory type="products" /> }]
      break
    case 'ti':
      tabs = [{ id: 'overview', label: 'Visão geral', content: () => <Technology embedded /> }]
      break
    default: {
      const sample = samples[area.id]
      tabs = [{ id: 'overview', label: 'Visão geral', content: () => <section className="panel content-panel">
        <SectionHead title={area.focus} action={<Badge>Dados sintéticos</Badge>} />
        {sample && <DataTable columns={sample.columns} rows={sample.rows} caption={area.focus} />}
      </section> }]
    }
  }
  tabs.push(fileTab)
  const replacements = new Map<string, Tab>()
  for (const app of published.data?.apps ?? []) {
    const tab = { id: 'app-' + app.id, label: app.title, content: () => <GeneratedApp id={app.id} key={app.id} withinArea /> }
    if (app.replaces_tab && !replacements.has(app.replaces_tab)) replacements.set(app.replaces_tab, tab)
    if (!app.replaces_tab || tabId === tab.id) tabs.push(tab)
  }
  tabs = tabs.map((tab) => replacements.has(tab.id) ? { ...replacements.get(tab.id)!, id: tab.id } : tab)
  const active = tabId ? tabs.find((tab) => tab.id === tabId) : tabs[0]
  const base = '#/area/' + area.id

  return <>
    <PageHead title={area.name} eyebrow={area.focus} description={area.summary}
      actions={<a className="button" href={'#/chat/' + area.id}><Sparkles size={16} />Consultar assistente</a>} />
    <nav className="tabs" aria-label={'Seções de ' + area.name}>{tabs.map((tab) => <a key={tab.id}
      href={base + '/' + tab.id} aria-current={tab.id === active?.id ? 'page' : undefined}>{tab.label}</a>)}</nav>
    {active ? <div className="module-content" key={active.id}>{active.content()}</div> :
      tabId?.startsWith('app-') && published.pending ? <Loading label="Buscando aplicações publicadas…" /> :
      tabId?.startsWith('app-') && published.error !== undefined ? <ErrorBox error={published.error} retry={published.reload} /> :
      <Empty title="Página indisponível" description="Selecione uma seção disponível para esta área." icon={FolderOpen} />}
  </>
}

function pathFromHash() {
  const bits = window.location.hash.replace(/^#\/?/, '').split('/').filter(Boolean)
  return bits.length ? bits : ['home']
}

function Workspace({ session, signedOut }: { session: Session; signedOut: () => void }) {
  const api = useMemo(() => client(session.csrf), [session.csrf])
  const [path, setPath] = useState(pathFromHash)
  const [collapse, setCollapse] = useState(false)
  const [mobileNav, setMobileNav] = useState(false)
  const [profileOpen, setProfileOpen] = useState(false)
  const [drawer, setDrawer] = useState(false)
  const [logoutError, setLogoutError] = useState<unknown>()
  const [currentArea, setCurrentArea] = useState(session.area)
  const [page = 'home', sub, tab] = path
  const known = areas.find((entry) => entry.id === sub)
  const visible = areas.filter((entry) => session.areas.includes(entry.id))
  const requestedArea = (page === 'area' || page === 'chat') && known ? known.id : currentArea
  const contextArea = session.areas.includes(requestedArea) ? requestedArea : session.area
  const inaccessible = (page === 'area' || page === 'chat') && sub && (!known || !session.areas.includes(known.id))
  const adminTitles: Record<string, string> = { workers: 'Workers', audit: 'Auditoria', 'assistant-admin': 'Assistente e memória', 'agent-logs': 'Logs dos agentes', vinculos: 'Vínculos', outlook: 'Assistente de Outlook' }
  const title = page === 'area' && known ? known.name : adminTitles[page] ?? navigation.find((entry) => entry.id === page)?.label
  const activePage = page === 'workers' || page === 'agent-logs' ? 'hub' : page === 'assistant-admin' ? 'memory' : page
  const initials = (session.name || session.username).split(/[.\s]+/).slice(0, 2).map((part) => part.charAt(0)).join('').toUpperCase()
  const roleLabel = isAdmin(session.role) ? 'Administração' : canDevelop(session.role) ? 'Keyuser' : 'Funcionário'

  useEffect(() => {
    function change() {
      const next = pathFromHash()
      if (next[0] === 'area' && next[1] && session.areas.includes(next[1])) setCurrentArea(next[1])
      setPath(next)
      setMobileNav(false)
      setProfileOpen(false)
      setDrawer(false)
    }
    window.addEventListener('hashchange', change)
    return () => window.removeEventListener('hashchange', change)
  }, [session.areas])

  useEffect(() => {
    const keyboard = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setDrawer(false)
        setProfileOpen(false)
        setMobileNav(false)
      }
    }
    window.addEventListener('keydown', keyboard)
    return () => window.removeEventListener('keydown', keyboard)
  }, [])

  async function logout() {
    setLogoutError(undefined)
    try {
      await api.json('/logout', 'POST')
      signedOut()
    } catch (caught) {
      if (caught instanceof ApiError && caught.status === 401) signedOut()
      else setLogoutError(caught)
    }
  }

  let content: ReactNode
  if (inaccessible) content = <Denied />
  else if (page === 'area' && known) content = <Module area={known} tabId={tab} />
  else if (page === 'app' && sub) content = <GeneratedApp id={sub} />
  else if (page === 'chat') content = <Chat key={contextArea + '/' + (tab ?? '')} initialConversation={tab} />
  else if (page === 'vinculos') content = <Connections result={sub} />
  else if (page === 'outlook') content = <OutlookAssistant />
  else if (page === 'playbook') content = <Playbook key={contextArea} />
  else if (page === 'memory') content = <Memory key={sub ?? 'all'} selectedId={sub} />
  else if (page === 'audit') content = isAdmin(session.role) ? <Audit /> : <Denied />
  else if (page === 'assistant-admin') content = isAdmin(session.role) ? <AssistantAdmin /> : <Denied />
  else if (page === 'agent-logs') content = isAdmin(session.role) ? <AgentLogs taskId={sub} /> : <Denied />
  else if (page === 'activity') content = <Activity />
  else if (page === 'hub') content = sub ? <TaskDetail id={sub} key={sub} /> : canDevelop(session.role) ? <Hub /> : <Denied />
  else if (page === 'workers') content = isAdmin(session.role) ? <Workers /> : <Denied />
  else content = <Home />

  return <WorkspaceContext.Provider value={{ api, session, area: contextArea }}>
    <a className="skip-link" href="#main-content" onClick={(event) => {
      event.preventDefault()
      document.getElementById('main-content')?.focus()
    }}>Ir para o conteúdo</a>
    <div className={'app-shell' + (collapse ? ' collapsed' : '')}>
      <nav className="rail" aria-label="Navegação principal">
        <a href="#/" aria-label="Enterprise Agent Platform"><Logo compact /></a>
        <div className="rail-nav">{navigation.map(({ id, label, href, icon: Icon }) =>
          (id !== 'hub' || canDevelop(session.role)) && <a href={href} key={id} title={label} aria-label={label}
            aria-current={activePage === id ? 'page' : undefined} className={activePage === id ? 'active' : ''}><Icon size={20} /></a>,
        )}</div>
        <button className="profile-avatar" title="Conta" aria-label="Abrir menu da conta" aria-expanded={profileOpen} onClick={() => setProfileOpen(!profileOpen)}>{initials || 'EA'}</button>
      </nav>
      <aside className={'sidebar' + (mobileNav ? ' open' : '')}>
        <div className="sidebar-head">
          <a href="#/" className="sidebar-brand"><strong>Enterprise Agent</strong><span>PLATFORM</span></a>
          <button type="button" className="icon-button collapse-button" title={collapse ? 'Expandir áreas' : 'Recolher áreas'} aria-label={collapse ? 'Expandir áreas' : 'Recolher áreas'}
            onClick={() => collapse ? setCollapse(false) : mobileNav ? setMobileNav(false) : setCollapse(true)}>{collapse ? <ChevronRight size={17} /> : <ChevronLeft size={17} />}</button>
        </div>
        <div className="workspace-caption"><span className="workspace-icon"><Command size={17} /></span><span><strong>Workspace</strong><small>Sandbox local</small></span><ChevronDown size={16} /></div>
        <nav className="area-nav" aria-label="Áreas autorizadas">
          <p>Áreas</p>
          {visible.map(({ id, name, icon: Icon }) => <a key={id} href={'#/area/' + id} aria-current={page === 'area' && sub === id ? 'page' : undefined} title={name}>
            <Icon size={17} /><span>{name}</span><ChevronRight size={14} className="area-arrow" /></a>)}
        </nav>
        {isAdmin(session.role) && <nav className="area-nav admin-nav" aria-label="Ferramentas de TI">
          <p>TI</p>
          <a href="#/assistant-admin" aria-current={page === 'assistant-admin' ? 'page' : undefined}><Brain size={17} /><span>Assistente e memória</span></a>
          <a href="#/agent-logs" aria-current={page === 'agent-logs' ? 'page' : undefined}><ClipboardList size={17} /><span>Logs dos agentes</span></a>
        </nav>}
        <div className="sidebar-status"><span className="stage-dot stage-green" /><span>Ambiente local</span></div>
      </aside>
      {mobileNav && <button type="button" className="nav-overlay" aria-label="Fechar navegação" onClick={() => setMobileNav(false)} />}
      <div className="main-frame">
        <header className="topbar">
          <button type="button" className="icon-button mobile-menu" aria-label="Abrir menu de áreas" aria-expanded={mobileNav} onClick={() => setMobileNav(!mobileNav)}><Menu size={20} /></button>
          <div className="crumb"><House size={16} /><a href="#/">Workspace</a>{page !== 'home' && <><ChevronRight size={15} /><span>{title ?? 'Página'}</span></>}</div>
          <div className="topbar-actions"><Badge tone="slate">Sandbox</Badge>
            <a href="#/playbook" className="icon-button" aria-label="Buscar no playbook" title="Buscar no playbook"><Search size={18} /></a>
            <button type="button" className="button helper-button" onClick={() => setDrawer(!drawer)} aria-expanded={drawer}><Sparkles size={17} />Assistente</button>
          </div>
        </header>
        <main className="main-content" id="main-content" tabIndex={-1} key={path.join('/')}>{content}</main>
        <footer className="workspace-footer"><span>Enterprise Agent Platform<span className="footer-mark" /></span><span>Ambiente de demonstração</span></footer>
      </div>
    </div>
    {profileOpen && <section className="profile-pop" aria-label="Conta">
      <div className="profile-info"><div className="profile-avatar">{initials || 'EA'}</div><div><strong>{session.name || session.username}</strong><p>{roleLabel} · {areaNames[session.area]}</p></div>
        <button className="icon-button" aria-label="Fechar menu da conta" onClick={() => setProfileOpen(false)}><ChevronUp size={17} /></button></div>
      <a href="#/memory"><Brain size={17} />Memória do assistente</a>
      <a href="#/vinculos"><Link2 size={17} />Vínculos</a>
      <button type="button" onClick={() => void logout()}><LogOut size={17} />Sair da conta</button>
      {logoutError !== undefined && <ErrorBox error={logoutError} />}
    </section>}
    {drawer && <div className="drawer-overlay">
      <button type="button" className="drawer-backdrop" aria-label="Fechar painel do assistente" onClick={() => setDrawer(false)}><X size={0} /></button>
      <section className="assistant-drawer" aria-label="Assistente contextual"><Chat embedded key={contextArea} onClose={() => setDrawer(false)} /></section>
    </div>}
  </WorkspaceContext.Provider>
}

export function App() {
  const [session, setSession] = useState<Session | null | undefined>()
  const [error, setError] = useState<unknown>()
  const [attempt, setAttempt] = useState(0)
  useEffect(() => {
    let active = true
    void anonymous.json<Session>('/me').then((user) => {
      if (active) setSession(user)
    }).catch((caught) => {
      if (!active) return
      if (caught instanceof ApiError && caught.status === 401) setSession(null)
      else setError(caught)
    })
    return () => { active = false }
  }, [attempt])
  if (error !== undefined && session === undefined) return <main className="session-loading">
    <Logo /><ErrorBox error={error} retry={() => { setError(undefined); setAttempt(attempt + 1) }} />
  </main>
  if (session === undefined) return <main className="session-loading"><Logo /><Loading label="Abrindo workspace…" /></main>
  if (session === null) return <Login onLogin={setSession} />
  return <Workspace session={session} key={session.id} signedOut={() => setSession(null)} />
}
