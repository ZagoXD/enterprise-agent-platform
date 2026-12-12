import { useCallback } from 'react'
import {
  ArrowRight, ArrowUpRight, BookOpen, Command, GitPullRequest, Layers3, MessageSquareText, Network, Radio, Sparkles,
} from 'lucide-react'
import { areas, areaNames } from './areas'
import type { TaskList } from './hubModel'
import { dateTime, statusLabel, statusTone } from './model'
import { ArrowLink, Badge, Empty, ErrorBox, Loading, SectionHead, useQuery } from './shared'
import { canDevelop, isAdmin, useWorkspace } from './workspace'

export function Home() {
  const { session } = useWorkspace()
  const firstName = (session.name || session.username).split(/[ .]/)[0]
  const shortcuts = [
    { title: 'Assistente', summary: 'Consulte dados e refine uma ideia.', href: '#/chat', icon: Sparkles, tone: 'purple' },
    { title: 'Playbook', summary: 'Encontre uma orientação da área.', href: '#/playbook', icon: BookOpen, tone: 'blue' },
    { title: 'Development Hub', summary: 'Acompanhe o andamento das tarefas.', href: '#/hub', icon: GitPullRequest, tone: 'green' },
  ].filter((item) => item.href !== '#/hub' || canDevelop(session.role))
  const visible = areas.filter((area) => session.areas.includes(area.id))

  return <>
    <section className="home-hero">
      <div className="hero-decoration hero-orbit one" /><div className="hero-decoration hero-orbit two" /><div className="hero-decoration hero-orbit three" />
      <div className="hero-decoration hero-glyph"><Layers3 size={80} strokeWidth={1.1} /></div>
      <div className="hero-body">
        <span className="hero-icon"><Command size={16} /> Seu espaço de trabalho</span>
        <h1>Olá, {firstName || 'bem-vindo'}.</h1>
        <p>Acesse as áreas da empresa, consulte o ERP simulado e acompanhe suas solicitações em um só lugar.</p>
        <a className="button hero-button" href="#/chat"><Sparkles size={17} />Abrir assistente<ArrowRight size={16} /></a>
      </div>
    </section>
    <div className="shortcut-grid">{shortcuts.map(({ title, summary, href, icon: Icon, tone }) =>
      <a href={href} className="panel shortcut-card" key={href}><div className={'stat-icon tone-' + tone}><Icon size={20} /></div>
        <div><h2>{title}</h2><p>{summary}</p></div><ArrowUpRight size={16} />
      </a>,
    )}</div>
    <div className={'home-columns' + (canDevelop(session.role) ? '' : ' single')}>
      <section className="panel content-panel"><SectionHead title="Suas áreas" description="Acesso definido pelo seu perfil." />
        <div className="area-index">{visible.map(({ id, name, focus, icon: Icon }) => <a key={id} href={'#/area/' + id}>
          <span className="stat-icon tone-slate"><Icon size={18} /></span><span><strong>{name}</strong><small>{focus}</small></span><ArrowUpRight size={16} />
        </a>)}</div>
      </section>
      {canDevelop(session.role) && <Activity embedded />}
    </div>
  </>
}

export function Activity({ embedded = false }: { embedded?: boolean }) {
  const { api, session } = useWorkspace()
  const load = useCallback(() => api.json<TaskList>('/tasks'), [api])
  const activity = useQuery(load, 10000)
  const tasks = [...(activity.data?.tasks ?? [])].sort((a, b) => b.updated_at.localeCompare(a.updated_at)).slice(0, embedded ? 4 : 12)

  return <section className="panel content-panel">
    <SectionHead title="Atividade recente" description="Atualizações das tarefas visíveis para você." action={<ArrowLink href="#/hub">Abrir quadro</ArrowLink>} />
    {!canDevelop(session.role) ? <Empty title="Sem atividades disponíveis" icon={Radio} /> :
      <>
        {activity.pending && <Loading />}
        {activity.error !== undefined && <ErrorBox error={activity.error} retry={activity.reload} />}
        {activity.data && tasks.length === 0 && <Empty title="Nada novo por enquanto" description="As atualizações das suas tarefas aparecem aqui." icon={MessageSquareText} />}
        {tasks.length > 0 && <div className="activity-list">{tasks.map((task) => <a href={'#/hub/' + task.id} key={task.id}>
          <div className="stat-icon tone-purple"><GitPullRequest size={18} /></div><div><strong>{task.title}</strong><small>{areaNames[task.area] ?? task.area} · {dateTime(task.updated_at)}</small></div>
          <Badge tone={statusTone(task.status)}>{statusLabel[task.status] ?? task.status}</Badge>
        </a>)}</div>}
      </>}
  </section>
}

export function Technology({ embedded = false }: { embedded?: boolean }) {
  const { session } = useWorkspace()
  const load = useCallback(async () => {
    const response = await fetch('/ready', { headers: { Accept: 'application/json' } })
    if (!response.ok) throw new Error('Serviços indisponíveis')
    return response.json() as Promise<{ status: string; postgres: boolean; mcp: boolean; redis: boolean }>
  }, [])
  const result = useQuery(load, 15_000)
  if (!isAdmin(session.role)) return <p className="notice error" role="alert">403 · acesso restrito ao perfil de TI ou Direção.</p>
  return <section className="panel content-panel">
    <SectionHead title={embedded ? 'Operação' : 'Saúde dos serviços'} description="Acompanhe a conexão do portal e os modos ativos."
      action={<><ArrowLink href="#/assistant-admin">Assistente e memória</ArrowLink><ArrowLink href="#/agent-logs">Logs dos agentes</ArrowLink><ArrowLink href="#/audit">Auditoria</ArrowLink><ArrowLink href="#/workers">Administrar workers</ArrowLink></>} />
    <div className="entry"><div className="stat-icon tone-blue"><Network size={18} /></div><div><strong>API do portal</strong><span>Health endpoint</span></div>
      <Badge tone={result.pending ? 'slate' : result.data?.status !== 'ready' ? 'red' : 'green'}>{result.pending ? 'Consultando' : result.data?.status !== 'ready' ? 'Indisponível' : 'Online'}</Badge></div>
    {result.data && <div className="badges">
      <Badge tone={result.data.postgres ? 'green' : 'red'}>PostgreSQL</Badge>
      <Badge tone={result.data.mcp ? 'green' : 'red'}>MCP</Badge>
      <Badge tone={result.data.redis ? 'green' : 'red'}>Redis</Badge>
    </div>}
    <div className="entry"><div className="stat-icon tone-purple"><Sparkles size={18} /></div><div><strong>Processamento de linguagem</strong><span>Chat e worker de agentes</span></div><Badge tone="purple">{session.mode.llm}</Badge></div>
    <div className="entry"><div className="stat-icon tone-green"><GitPullRequest size={18} /></div><div><strong>Integração GitHub</strong><span>Gateway de publicação</span></div><Badge tone="green">{session.mode.github}</Badge></div>
  </section>
}
