import { useCallback, useEffect, useState, type ReactNode } from 'react'
import { AlertCircle, ArrowRight, Check, Inbox, LoaderCircle, type LucideIcon } from 'lucide-react'
import { errorMessage } from './api'

export function useQuery<T>(load: () => Promise<T>, interval = 0) {
  const [revision, setRevision] = useState(0)
  const [result, setResult] = useState<{ load: typeof load; revision: number; data?: T; error?: unknown }>()
  const reload = useCallback(() => setRevision((current) => current + 1), [])

  useEffect(() => {
    let active = true
    let pending = false
    const refresh = async () => {
      if (pending) return
      pending = true
      try {
        const data = await load()
        if (active) setResult({ load, revision, data })
      } catch (error) {
        if (active) setResult({ load, revision, error })
      } finally {
        pending = false
      }
    }
    void refresh()
    const timer = interval ? window.setInterval(refresh, interval) : undefined
    return () => {
      active = false
      if (timer !== undefined) window.clearInterval(timer)
    }
  }, [interval, load, revision])

  const current = result?.load === load && result.revision === revision ? result : undefined
  return { data: current?.data, error: current?.error, pending: !current, reload }
}

export function Loading({ label = 'Carregando…' }: { label?: string }) {
  return <div className="state-box" role="status"><LoaderCircle className="spin" size={18} />{label}</div>
}

export function Empty({ title, description, icon: Icon = Inbox, action }: {
  title: string; description?: string; icon?: LucideIcon; action?: ReactNode
}) {
  return <div className="state-box empty"><div className="state-icon"><Icon size={22} /></div>
    <strong>{title}</strong>{description && <p>{description}</p>}{action}
  </div>
}

export function ErrorBox({ error, retry }: { error: unknown; retry?: () => void }) {
  return <div className="notice error" role="alert">
    <AlertCircle size={18} /><span>{errorMessage(error)}</span>
    {retry && <button className="link-button" onClick={retry}>Tentar novamente</button>}
  </div>
}

export function Success({ children }: { children: ReactNode }) {
  return <div className="notice success" role="status"><Check size={17} /><span>{children}</span></div>
}

export function PageHead({ title, description, eyebrow, actions }: {
  title: string; description?: string; eyebrow?: string; actions?: ReactNode
}) {
  return <header className="page-head"><div>
    {eyebrow && <p className="eyebrow">{eyebrow}</p>}
    <h1>{title}</h1>{description && <p className="lead">{description}</p>}
  </div>{actions && <div className="head-actions">{actions}</div>}</header>
}

export function SectionHead({ title, description, action }: { title: string; description?: string; action?: ReactNode }) {
  return <header className="section-head"><div><h2>{title}</h2>{description && <p>{description}</p>}</div>{action}</header>
}

export function Badge({ children, tone = 'slate' }: { children: ReactNode; tone?: string }) {
  return <span className={'badge tone-' + tone}>{children}</span>
}

export function Stat({ label, value, caption, icon: Icon, tone = 'purple' }: {
  label: string; value: ReactNode; caption?: string; icon: LucideIcon; tone?: string
}) {
  return <article className="panel stat"><div className={'stat-icon tone-' + tone}><Icon size={19} /></div>
    <div className="stat-label">{label}</div><strong>{value}</strong>{caption && <p>{caption}</p>}
  </article>
}

export function DataTable({ columns, rows, caption }: { columns: string[]; rows: ReactNode[][]; caption?: string }) {
  return <div className="table-wrap"><table>
    {caption && <caption className="visually-hidden">{caption}</caption>}
    <thead><tr>{columns.map((column) => <th key={column} scope="col">{column}</th>)}</tr></thead>
    <tbody>{rows.map((row, rowIndex) => <tr key={rowIndex}>{row.map((cell, colIndex) => <td key={colIndex}>{cell}</td>)}</tr>)}</tbody>
  </table></div>
}

export function ArrowLink({ href, children }: { href: string; children: ReactNode }) {
  return <a className="link-button" href={href}>{children}<ArrowRight size={15} /></a>
}
