import { useCallback, useState, type FormEvent } from 'react'
import { Banknote, ClipboardList, Clock, FileText, Search, Users } from 'lucide-react'
import { brl, number, shortDate } from '../model'
import { Badge, DataTable, Empty, ErrorBox, Loading, SectionHead, Stat, useQuery } from '../shared'
import { useWorkspace } from '../workspace'
import { FilterBar, Freshness, Pagination } from './DataControls'
import { type Invoice, type InvoiceSummary, type Paging, type DirectoryEntry, useBranches, useFilters } from './erp'

export function Invoices() {
  const { api, area } = useWorkspace()
  const { filters, apply, page, setPage } = useFilters()
  const branches = useBranches()
  const load = useCallback(() => api.json<Paging & { items: Invoice[]; total_cents: number }>(
    '/erp/list_invoices', 'POST', { area, ...filters, page, limit: 15 },
  ), [api, area, filters, page])
  const records = useQuery(load)
  return <>
    <FilterBar initial={filters} branches={branches} apply={apply} />
    {records.pending && <Loading label="Consultando notas fiscais…" />}
    {records.error !== undefined && <ErrorBox error={records.error} retry={records.reload} />}
    {records.data && <>
      <div className="stat-grid two"><Stat label="Notas emitidas" value={number(records.data.count)} caption="Cabeçalhos válidos no período" icon={FileText} />
        <Stat label="Valor bruto" value={brl(records.data.total_cents)} caption="Total da filial selecionada" icon={Banknote} tone="green" /></div>
      <section className="panel content-panel">
        <SectionHead title="Documentos de saída" action={<Badge tone="slate">ERP simulado</Badge>} />
        {records.data.items.length === 0 ? <Empty title="Nenhuma nota no período" description="Selecione outras datas e aplique os filtros." icon={FileText} /> :
          <DataTable columns={['Documento', 'Série', 'Emissão', 'Cliente', 'Filial', 'Valor bruto']} rows={records.data.items.map((invoice) => [
            <strong>{invoice.document}</strong>, invoice.series, shortDate(invoice.issued_on), invoice.customer_name, invoice.branch_id, brl(invoice.total_cents),
          ])} />}
        <Pagination page={page} setPage={setPage} data={records.data} />
        <Freshness source={records.data.source} asOf={records.data.as_of} />
      </section>
    </>}
  </>
}

export function InvoiceDashboard({ refresh = 30 }: { refresh?: number }) {
  const { api, area } = useWorkspace()
  const { filters, apply } = useFilters(29)
  const branches = useBranches()
  const load = useCallback(() => api.json<InvoiceSummary>('/erp/invoice_summary', 'POST', {
    area, ...filters, group_by: 'day',
  }), [api, area, filters])
  const result = useQuery(load, refresh * 1_000)
  const peak = Math.max(1, ...(result.data?.series.map((row) => row.count) ?? []))
  const totalByStatus = result.data ? result.data.count + result.data.cancelled_count : 0

  return <>
    <FilterBar initial={filters} branches={branches} apply={apply} actions={<Badge tone="green"><Clock size={14} /> Atualiza a cada {refresh}s</Badge>} />
    {result.pending && <Loading label="Calculando indicadores…" />}
    {result.error !== undefined && <ErrorBox error={result.error} retry={result.reload} />}
    {result.data && <>
      <div className="stat-grid two"><Stat label="Notas emitidas" value={number(result.data.count)} caption="Notas válidas no período selecionado" icon={ClipboardList} />
        <Stat label="Valor bruto" value={brl(result.data.total_cents)} caption="Total da filial selecionada" icon={Banknote} tone="green" /></div>
      <section className="panel content-panel">
        <SectionHead title="Emissões por dia" description="Quantidade de notas fiscais válidas por data de emissão." />
        {result.data.series.length === 0 ? <Empty title="Nenhuma emissão no período" icon={FileText} /> : <>
          <div className="chart" aria-hidden="true">{result.data.series.map((row) => <div className="chart-row" key={row.key}>
            <span>{shortDate(row.key).slice(0, 5)}</span>
            <meter min={0} max={peak} value={row.count} />
            <strong>{number(row.count)}</strong>
          </div>)}</div>
          <details className="detail-block"><summary>Ver dados do gráfico</summary>
            <DataTable columns={['Emissão', 'Quantidade', 'Valor bruto']} rows={result.data.series.map((row) => [shortDate(row.key), number(row.count), brl(row.total_cents)])} />
          </details>
        </>}
        <Freshness source={result.data.source} asOf={result.data.as_of} />
      </section>
      <section className="panel content-panel">
        <SectionHead title="Notas por status" description="Quantidade de notas válidas e canceladas pela data de emissão, de acordo com os filtros selecionados." />
        {totalByStatus === 0 ? <Empty title="Nenhuma nota para comparar no período" icon={FileText} /> :
          <div className="invoice-status-chart">
            <div className="invoice-pie" aria-hidden="true" style={{
              background: `conic-gradient(#2f61b8 0 ${result.data.count / totalByStatus * 100}%, #e8a04e 0 100%)`,
            }} />
            <dl>
              <div><dt><span className="invoice-status-dot issued" />Válidas</dt><dd>{number(result.data.count)}</dd></div>
              <div><dt><span className="invoice-status-dot cancelled" />Canceladas</dt><dd>{number(result.data.cancelled_count)}</dd></div>
            </dl>
          </div>}
      </section>
    </>}
  </>
}

export function Directory({ type }: { type: 'customers' | 'products' }) {
  const { api, area } = useWorkspace()
  const [search, setSearch] = useState('')
  const [page, setPage] = useState(1)
  const load = useCallback(() => api.json<Paging & { items: DirectoryEntry[] }>(
    '/erp/search_' + type, 'POST', { area, query: search, page, limit: 15 },
  ), [api, area, page, search, type])
  const result = useQuery(load)
  const label = type === 'customers' ? 'Clientes' : 'Produtos'
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    setSearch(String(new FormData(event.currentTarget).get('q')).trim())
    setPage(1)
  }
  return <section className="panel content-panel">
    <SectionHead title={label} />
    <form onSubmit={submit} className="inline-form">
      <label className="search-entry"><Search size={16} /><input name="q" type="search" maxLength={80} placeholder="Nome ou código" aria-label={'Buscar ' + label.toLowerCase()} /></label>
      <button className="button" type="submit">Buscar</button>
    </form>
    {result.pending && <Loading />}
    {result.error !== undefined && <ErrorBox error={result.error} retry={result.reload} />}
    {result.data && <>
      {result.data.items.length === 0 ? <Empty title="Nenhum resultado" icon={Users} /> :
        <DataTable columns={['Código', 'Nome', 'Filial']} rows={result.data.items.map((record) => [record.code, record.name, record.branch_id])} />}
      <Pagination page={page} setPage={setPage} data={result.data} />
    </>}
  </section>
}
