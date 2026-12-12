import { useCallback, useState, type FormEvent } from 'react'
import { Boxes, Filter } from 'lucide-react'
import { number } from '../model'
import { DataTable, Empty, ErrorBox, Loading, SectionHead, useQuery } from '../shared'
import { useWorkspace } from '../workspace'
import { Freshness } from './DataControls'
import { type InventoryEntry, useBranches } from './erp'

export function Inventory() {
  const { api, area, session } = useWorkspace()
  const [{ branch_id, product }, setFilters] = useState({ branch_id: session.branches[0], product: '' })
  const branches = useBranches()
  const load = useCallback(() => api.json<{ items: InventoryEntry[]; as_of: string; source: string }>(
    '/erp/get_inventory_summary', 'POST', { area, branch_id, product: product || undefined },
  ), [api, area, branch_id, product])
  const result = useQuery(load)
  function filter(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const entries = new FormData(event.currentTarget)
    setFilters({ branch_id: String(entries.get('branch_id')), product: String(entries.get('product')).trim() })
  }
  return <>
    <form className="panel filterbar" onSubmit={filter}>
      <label>Filial<select name="branch_id" defaultValue={branch_id}>{branches.map((branch) => <option key={branch.id} value={branch.id}>{branch.name}</option>)}</select></label>
      <label>Código de produto<input name="product" placeholder="Todos" maxLength={40} /></label>
      <button type="submit" className="button"><Filter size={16} />Aplicar filtros</button>
    </form>
    {result.pending && <Loading />}
    {result.error !== undefined && <ErrorBox error={result.error} retry={result.reload} />}
    {result.data && <section className="panel content-panel">
      <SectionHead title="Estoque por produto" />
      {result.data.items.length === 0 ? <Empty title="Nenhum saldo para os filtros aplicados" icon={Boxes} /> :
        <DataTable columns={['Código', 'Produto', 'Filial', 'Saldo']} rows={result.data.items.map((item) => [item.product_code, item.product_name, item.branch_id, number(item.quantity)])} />}
      <Freshness source={result.data.source} asOf={result.data.as_of} />
    </section>}
  </>
}
