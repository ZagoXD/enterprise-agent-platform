import type { ComponentType } from 'react'

const extensions = import.meta.glob<ComponentType>('./comercial/agent-feature.tsx', { eager: true, import: 'default' })
const manifests = import.meta.glob('./compras/agent-feature.json', { eager: true, import: 'default' })

export const AgentInvoiceDashboard = extensions['./comercial/agent-feature.tsx']
const purchaseManifest = manifests['./compras/agent-feature.json'] as { schema_version?: number; kind?: string } | undefined
export const purchaseExportEnabled = purchaseManifest?.schema_version === 1 && purchaseManifest.kind === 'purchase_export'
