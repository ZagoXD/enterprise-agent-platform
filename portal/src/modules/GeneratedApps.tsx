import { useCallback, useState } from 'react'
import { BarChart3, Clock, FolderOpen, Hash } from 'lucide-react'
import { areaNames } from '../areas'
import { download, query } from '../api'
import { brl, number, shortDate } from '../model'
import { ArrowLink, Badge, DataTable, Empty, ErrorBox, Loading, PageHead, SectionHead, Stat, useQuery } from '../shared'
import { useWorkspace } from '../workspace'
import { FilterBar, Freshness } from './DataControls'
import { useFilters } from './erp'
import { ExtensionView, type ExtensionSection } from './ExtensionView'

type Cell = string | number | null
type Row = Record<string, Cell>
type Widget = {
  kind: 'metric' | 'bar' | 'pie' | 'table'
  title: string
  dataset: string
  category: string
  value: string
  format: 'number' | 'brl'
  branch_comparison?: boolean
  invoice_pdf?: boolean
}

type GeneratedAppDefinition = {
  title: string
  area: string
  default_days: number | null
  refresh_seconds: number
  widgets: Widget[]
  features: Array<'print_pdf' | 'invoice_pdf' | 'xlsx' | 'theme'>
  upload_label?: string | null
}

type Snapshot = { datasets: Record<string, Row[]>; as_of: string; sections?: ExtensionSection[] }
type PublishedApp = { id: string; title: string; replaces_tab?: string | null }

const colors = ['#2f61b8', '#e8a04e', '#1f8b74', '#7454bc', '#d06280', '#61728a', '#9b5d43', '#668d35']
const statusLabels: Record<string, string> = { issued: 'Válidas', valid: 'Válidas', cancelled: 'Canceladas', canceled: 'Canceladas' }
const noData = 'Nenhum registro para os filtros selecionados'

export function usePublishedApps(area: string) {
  const { api } = useWorkspace()
  const load = useCallback(() => api.json<{ apps: PublishedApp[] }>('/generated-apps' + query({ area })), [api, area])
  return useQuery(load, 15_000)
}

function metricValue(value: Cell | undefined): number | undefined {
  if (value == null || (typeof value === 'string' && !value.trim())) return undefined
  const result = Number(value)
  return Number.isFinite(result) ? result : undefined
}

function formatValue(value: number, format: Widget['format']) {
  return format === 'brl' ? brl(value) : number(value)
}

function formatCategory(value: Cell | undefined) {
  if (typeof value === 'number') return number(value)
  if (!value) return '—'
  return Object.hasOwn(statusLabels, value) ? statusLabels[value] ?? value : shortDate(value)
}

function formatCell(value: Cell | undefined, widget: Widget, key: string) {
  if (key === widget.value) {
    const numeric = metricValue(value)
    if (numeric !== undefined) return formatValue(numeric, widget.format)
  }
  return formatCategory(value)
}

const invoiceLabels: Record<string, string> = {
  branch_id: 'Filial', document: 'Nota', series: 'Série', issued_on: 'Emissão',
  customer_name: 'Cliente', customer_code: 'Código do cliente', total_cents: 'Valor bruto', status: 'Situação',
}

function WidgetView({ widget, rows, invoiceAction }: {
  widget: Widget; rows: Row[]; invoiceAction: (row: Row) => React.ReactNode
}) {
  if (widget.kind === 'metric') {
    const value = metricValue(rows[0]?.[widget.value])
    return <Stat label={widget.title} value={value === undefined ? '—' : formatValue(value, widget.format)} icon={Hash} />
  }

  const points = rows.flatMap((row) => {
    const value = metricValue(row[widget.value])
    return value === undefined ? [] : [{ label: formatCategory(row[widget.category]), value }]
  })
  const peak = Math.max(1, ...points.map(({ value }) => Math.abs(value)))
  const piePoints = points.filter(({ value }) => value > 0)
  const pieTotal = piePoints.reduce((total, { value }) => total + value, 0)
  let share = 0
  const segments = piePoints.map(({ value }, index) => {
    const start = share
    share += value / pieTotal * 100
    return colors[index % colors.length] + ` ${start}% ${share}%`
  }).join(', ')

  const keys = widget.kind === 'table' ? [...new Set(rows.flatMap(Object.keys))] : []
  const columns = widget.invoice_pdf
    ? [...Object.keys(invoiceLabels).filter((key) => keys.includes(key)), ...keys.filter((key) => !Object.hasOwn(invoiceLabels, key))]
    : keys
  return <section className="panel content-panel generated-widget">
    <SectionHead title={widget.title} />
    {widget.kind === 'table' && (columns.length > 0
      ? <DataTable columns={widget.invoice_pdf ? [...columns.map((key) => invoiceLabels[key] ?? key), 'PDF individual'] : columns}
        rows={rows.map((row) => {
          const cells: React.ReactNode[] = columns.map((key) => {
            if (widget.invoice_pdf && key === 'status') return row.status === 'issued' ? 'Emitida' : 'Cancelada'
            return formatCell(row[key], widget, key)
          })
          return widget.invoice_pdf ? [...cells, invoiceAction(row)] : cells
        })} caption={widget.title} />
      : <Empty title={noData} icon={FolderOpen} />)}
    {widget.kind === 'bar' && (points.length > 0
      ? <ul className="chart generated-bars" aria-label={widget.title}>{points.map(({ label, value }, index) =>
        <li className="chart-row" key={index}>
          <span>{label}</span><meter min={0} max={peak} value={Math.abs(value)} aria-hidden="true" />
          <strong>{formatValue(value, widget.format)}</strong>
        </li>)}</ul>
      : <Empty title={noData} icon={BarChart3} />)}
    {widget.kind === 'pie' && (points.length > 0
      ? <div className="invoice-status-chart">
        {pieTotal > 0 && <div className="invoice-pie" aria-hidden="true" style={{ background: `conic-gradient(${segments})` }} />}
        <dl>{points.map((point, index) => {
          const segmentIndex = piePoints.indexOf(point)
          return <div key={index}><dt><span className="invoice-status-dot" aria-hidden="true"
            style={{ backgroundColor: segmentIndex < 0 ? '#cbd5e1' : colors[segmentIndex % colors.length] }} />{point.label}</dt>
          <dd>{formatValue(point.value, widget.format)}</dd></div>
        })}</dl>
      </div>
      : <Empty title={noData} icon={BarChart3} />)}
  </section>
}

function AppData({ path, definition }: { path: string; definition: GeneratedAppDefinition }) {
  const { api, session } = useWorkspace()
  const allBranches = session.branches.length > 1
  const { filters, apply } = useFilters((definition.default_days ?? 30) - 1, true, allBranches)
  const [upload, setUpload] = useState<{ name: string; csv: string }>()
  const [uploadError, setUploadError] = useState('')
  const [action, setAction] = useState<string>()
  const branches = session.branches.map((id) => ({ id, name: 'Filial ' + id }))
  const payload = { ...filters, branch_id: filters.branch_id || null, branch_ids: filters.branch_ids?.length ? filters.branch_ids : undefined }
  const load = useCallback(() => api.json<Snapshot>(path, 'POST', {
    ...filters, branch_id: filters.branch_id || null, branch_ids: filters.branch_ids?.length ? filters.branch_ids : undefined,
    upload_csv: upload?.csv, action,
  }), [api, path, filters, upload, action])
  const result = useQuery(load, definition.refresh_seconds * 1_000)
  const snapshot = result.data
  const [dark, setDark] = useState(false)
  const [exportError, setExportError] = useState<unknown>()
  const [exporting, setExporting] = useState(false)
  const [downloadingInvoice, setDownloadingInvoice] = useState(false)
  const features = definition.features ?? []
  const selectedCount = payload.branch_ids?.length ?? (payload.branch_id ? 1 : branches.length)

  async function exportExcel() {
    setExporting(true)
    setExportError(undefined)
    try {
      await download(api, path + '/xlsx', 'dados.xlsx', payload)
    } catch (error) {
      setExportError(error)
    } finally {
      setExporting(false)
    }
  }

  function invoiceAction({ branch_id, document, series, issued_on, status }: Row) {
    if (status !== 'issued' || typeof branch_id !== 'string' || typeof document !== 'string' ||
        typeof series !== 'string' || typeof issued_on !== 'string') return '—'
    async function exportInvoice() {
      setDownloadingInvoice(true)
      setExportError(undefined)
      try {
        await download(api, path + '/invoice-pdf', `nota-simulada-${branch_id}-${series}-${document}.pdf`,
          { branch_id, document, series, issued_on })
      } catch (error) {
        setExportError(error)
      } finally {
        setDownloadingInvoice(false)
      }
    }
    return <button type="button" className="button compact" aria-label={'Baixar PDF da nota ' + document}
      disabled={downloadingInvoice} onClick={() => void exportInvoice()}>Baixar PDF</button>
  }

  function printPdf() {
    document.body.classList.add('printing-generated')
    try { window.print() } finally { document.body.classList.remove('printing-generated') }
  }

  async function selectUpload(file: File | undefined) {
    if (!file) return
    setUploadError('')
    if (!file.name.toLowerCase().endsWith('.csv') || !file.size || file.size > 128 * 1024) {
      setUploadError('Selecione um CSV de até 128 KiB.')
      return
    }
    try {
      setUpload({ name: file.name, csv: await file.text() })
      setAction(undefined)
    } catch {
      setUploadError('O arquivo não pôde ser lido.')
    }
  }

  return <div className={'generated-area' + (dark ? ' generated-dark' : '')}>
    <FilterBar initial={filters} branches={branches} apply={(next) => { setAction(undefined); apply(next) }} compareBranches={allBranches} showDates={definition.default_days !== null}
      actions={<>
        {definition.refresh_seconds > 0
          ? <Badge tone="green"><Clock size={14} /> Atualiza a cada {definition.refresh_seconds}s</Badge>
          : <button type="button" className="button" disabled={result.pending} onClick={result.reload}>Atualizar dados</button>}
        {features.includes('theme') && <button type="button" className="button" aria-pressed={dark} onClick={() => setDark(!dark)}>Tema escuro</button>}
        {features.includes('xlsx') && <button type="button" className="button" disabled={exporting || !snapshot} onClick={() => void exportExcel()}>Baixar Excel</button>}
        {features.includes('print_pdf') && <button type="button" className="button" disabled={!snapshot} onClick={printPdf}>Imprimir / salvar PDF</button>}
      </>} />
    {exportError !== undefined && <ErrorBox error={exportError} />}
    {definition.upload_label && <section className="panel content-panel">
      <div className="inline-actions">
        <label>{definition.upload_label}<input type="file" accept=".csv,text/csv" onChange={(event) => {
          const file = event.currentTarget.files?.[0]
          event.currentTarget.value = ''
          void selectUpload(file)
        }} /></label>
        {upload && <><span>{upload.name}</span><button type="button" className="button" onClick={() => {
          setUpload(undefined)
          setAction(undefined)
          setUploadError('')
        }}>Remover arquivo</button></>}
      </div>
      {uploadError && <p className="notice error" role="alert">{uploadError}</p>}
    </section>}
    {result.pending && <Loading label="Consultando o espelho de dados…" />}
    {result.error !== undefined && <ErrorBox error={result.error} retry={result.reload} />}
    {snapshot && <>
      {definition.widgets.some((widget) => widget.invoice_pdf) &&
        <p className="muted">Os PDFs individuais usam dados de demonstração. Para encaminhar uma nota fiscal ao cliente, use o DANFE oficial.</p>}
      <div className="generated-report">
        <h2 className="generated-print-heading">{definition.title} · {filters.date_from} a {filters.date_to}</h2>
        <div className="generated-widgets">{definition.widgets.map((widget, index) =>
          (!widget.branch_comparison || selectedCount > 1) && <WidgetView key={index} widget={widget} rows={snapshot.datasets[widget.dataset] ?? []} invoiceAction={invoiceAction} />)}</div>
        {snapshot.sections && <ExtensionView sections={snapshot.sections} onAction={setAction} />}
      </div>
      <Freshness source="Espelho Protheus · PostgreSQL" asOf={snapshot.as_of} />
    </>}
  </div>
}

export function GeneratedApp({ id, withinArea = false }: { id: string; withinArea?: boolean }) {
  const { api } = useWorkspace()
  const path = '/generated-apps/' + encodeURIComponent(id)
  const load = useCallback(() => api.json<GeneratedAppDefinition>(path), [api, path])
  const { data, pending, error, reload } = useQuery(load)

  if (pending) return <Loading label="Abrindo aplicação publicada…" />
  if (error !== undefined) return <ErrorBox error={error} retry={reload} />
  if (!data) return null
  return <>
    {withinArea ? <SectionHead title={data.title} /> : <PageHead title={data.title} eyebrow={areaNames[data.area] ?? data.area}
      actions={<ArrowLink href={'#/area/' + data.area + '/app-' + id}>Abrir na área</ArrowLink>} />}
    <AppData key={id} path={path} definition={data} />
  </>
}
