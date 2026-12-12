import { useCallback, useState } from 'react'
import { Download, ShoppingCart } from 'lucide-react'
import { download } from '../api'
import { brl, number, shortDate } from '../model'
import { Badge, DataTable, Empty, ErrorBox, Loading, SectionHead, Success, useQuery } from '../shared'
import { useWorkspace } from '../workspace'
import { FilterBar, Freshness, Pagination } from './DataControls'
import { type Order, type Paging, purchaseExport, useBranches, useFilters } from './erp'

export function Purchases({ exportEnabled }: { exportEnabled: boolean }) {
  const { api, area } = useWorkspace()
  const { filters, apply, page, setPage } = useFilters(13)
  const branches = useBranches()
  const load = useCallback(() => api.json<Paging & { items: Order[] }>(
    '/erp/list_purchase_orders', 'POST', { area, ...filters, page, limit: 15 },
  ), [api, area, filters, page])
  const records = useQuery(load)
  const [downloading, setDownloading] = useState(false)
  const [downloaded, setDownloaded] = useState(false)
  const [exportError, setExportError] = useState<unknown>()

  async function exportOrders() {
    setDownloading(true)
    setDownloaded(false)
    setExportError(undefined)
    try {
      await download(api, purchaseExport(filters), 'pedidos-' + filters.branch_id + '.xlsx')
      setDownloaded(true)
    } catch (error) {
      setExportError(error)
    } finally {
      setDownloading(false)
    }
  }

  return <>
    <FilterBar initial={filters} branches={branches} apply={apply} actions={exportEnabled &&
      <button className="button" type="button" onClick={exportOrders} disabled={downloading}><Download size={16} />{downloading ? 'Gerando…' : 'Exportar Excel'}</button>} />
    {exportError !== undefined && <ErrorBox error={exportError} />}
    {downloaded && <Success>Planilha gerada para os filtros atuais.</Success>}
    {records.pending && <Loading label="Consultando pedidos…" />}
    {records.error !== undefined && <ErrorBox error={records.error} retry={records.reload} />}
    {records.data && <section className="panel content-panel">
      <SectionHead title="Pedidos emitidos" description={number(records.data.count) + ' registros nos filtros aplicados'} action={<Badge>ERP simulado</Badge>} />
      {records.data.items.length === 0 ? <Empty title="Nenhum pedido no período" icon={ShoppingCart} /> :
        <DataTable columns={['Pedido', 'Emissão', 'Fornecedor', 'Produto', 'Qtd.', 'Valor']} rows={records.data.items.map((order) => [
          <strong>{order.order_number}</strong>, shortDate(order.ordered_on), order.supplier_name, order.product_code, number(order.quantity), brl(order.total_cents),
        ])} />}
      <Pagination page={page} setPage={setPage} data={records.data} />
      <Freshness source={records.data.source} asOf={records.data.as_of} />
    </section>}
  </>
}
