import { createContext, useContext } from 'react'
import type { Client, Session } from './api'

export const WorkspaceContext = createContext<{ api: Client; session: Session; area: string } | null>(null)

export function useWorkspace() {
  const value = useContext(WorkspaceContext)
  if (!value) throw new Error('Workspace missing')
  return value
}

export function isAdmin(role: string) {
  return ['admin', 'ti', 'direcao'].includes(role.toLowerCase())
}

export function canDevelop(role: string) {
  return isAdmin(role) || role.toLowerCase() === 'keyuser'
}
