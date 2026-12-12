import { useCallback, useState } from 'react'
import { query } from '../api'
import { dateKey } from '../model'
import { useQuery } from '../shared'
import { useWorkspace } from '../workspace'

export type Filters = { branch_id: string; branch_ids?: string[]; date_from: string; date_to: string }
export type Branch = { id: string; name: string }
export type Paging = { count: number; page: number; limit: number; source: string; as_of: string }
export type Invoice = { branch_id: string; document: string; series: string; issued_on: string; customer_code: string; customer_name: string; total_cents: number }
export type Order = { branch_id: string; order_number: string; ordered_on: string; supplier_code: string; supplier_name: string; product_code: string; quantity: number; total_cents: number }
export type SeriesRow = { key: string; count: number; total_cents: number }
export type InvoiceSummary = { count: number; cancelled_count: number; total_cents: number; series: SeriesRow[]; filters: Filters; as_of: string; source: string }
export type DirectoryEntry = { branch_id: string; code: string; name: string }
export type InventoryEntry = { branch_id: string; product_code: string; product_name: string; quantity: number }

export function useFilters(days = 6, completeDays = false, allBranches = false) {
  const { session } = useWorkspace()
  const [filters, setFilters] = useState<Filters>({
    branch_id: allBranches ? '' : session.branches[0] ?? '',
    date_from: dateKey(days + Number(completeDays)),
    date_to: dateKey(Number(completeDays)),
  })
  const [page, setPage] = useState(1)
  function apply(next: Filters) {
    setFilters(next)
    setPage(1)
  }
  return { filters, apply, page, setPage }
}

export function useBranches() {
  const { api, area, session } = useWorkspace()
  const load = useCallback(() => api.json<{ items: Branch[] }>('/erp/list_branches', 'POST', { area }), [api, area])
  const result = useQuery(load)
  return result.data?.items ?? session.branches.map((id) => ({ id, name: 'Filial ' + id }))
}

export const purchaseExport = ({ branch_id, date_from, date_to }: Filters) =>
  '/exports/purchases' + query({ branch_id, date_from, date_to })
