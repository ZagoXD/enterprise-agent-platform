import { ArrowLeft, ArrowRight, CalendarDays, Filter } from 'lucide-react'
import { type FormEvent } from 'react'
import { number } from '../model'
import type { Branch, Filters, Paging } from './erp'

export function FilterBar({ initial, branches, apply, actions, showDates = true, compareBranches = false }: {
  initial: Filters; branches: Branch[]; apply: (filters: Filters) => void; actions?: React.ReactNode; showDates?: boolean; compareBranches?: boolean
}) {
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = new FormData(event.currentTarget)
    apply({
      branch_id: String(form.get('branch_id') ?? ''),
      branch_ids: compareBranches ? form.getAll('branch_ids').map(String) : undefined,
      date_from: showDates ? String(form.get('date_from')) : initial.date_from,
      date_to: showDates ? String(form.get('date_to')) : initial.date_to,
    })
  }
  return <form className="panel filterbar" onSubmit={submit}>
    {compareBranches ? <details className="branch-filter">
      <summary>Filiais · {initial.branch_ids?.length || branches.length} selecionadas</summary>
      {branches.map((branch) => <label key={branch.id}>
        <input type="checkbox" name="branch_ids" value={branch.id}
          defaultChecked={initial.branch_ids?.includes(branch.id) ?? true} />{branch.name}
      </label>)}
      <small>Sem marcação, consulta todas as filiais.</small>
    </details> : <label>Filial<select name="branch_id" defaultValue={initial.branch_id} required>
      {branches.map((branch) => <option value={branch.id} key={branch.id}>{branch.name}</option>)}
    </select></label>}
    {showDates && <>
      <label>De<input name="date_from" type="date" defaultValue={initial.date_from} required /></label>
      <label>Até<input name="date_to" type="date" defaultValue={initial.date_to} required /></label>
    </>}
    <button className="button" type="submit"><Filter size={16} />Aplicar filtros</button>
    {actions && <div className="filter-actions">{actions}</div>}
  </form>
}

export function Pagination({ page, setPage, data }: { page: number; setPage: (page: number) => void; data: Paging }) {
  const pages = Math.max(1, Math.ceil(data.count / data.limit))
  return <div className="pagination"><span>{number(data.count)} registros · Página {page} de {pages}</span>
    <div><button className="icon-button" disabled={page <= 1} onClick={() => setPage(page - 1)} title="Página anterior"><ArrowLeft size={16} /></button>
      <button className="icon-button" disabled={page >= pages} onClick={() => setPage(page + 1)} title="Próxima página"><ArrowRight size={16} /></button></div>
  </div>
}

export function Freshness({ source, asOf }: { source: string; asOf: string }) {
  const stamp = new Date(asOf)
  return <p className="freshness"><CalendarDays size={15} /> Fonte {source} · {Number.isNaN(stamp.valueOf()) ? asOf : new Intl.DateTimeFormat('pt-BR', {
    timeZone: 'America/Sao_Paulo', dateStyle: 'short', timeStyle: 'short',
  }).format(stamp)} · horário de Brasília</p>
}
