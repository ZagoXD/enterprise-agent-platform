export type Session = {
  id: string
  name: string
  username: string
  role: string
  area: string
  areas: string[]
  branches: string[]
  csrf: string
  mode: { llm: string; github: string }
}

export class ApiError extends Error {
  readonly status: number

  constructor(status: number, message: string) {
    super(message)
    this.status = status
  }
}

export function query(values: Record<string, string | number | undefined>): string {
  const params = new URLSearchParams()
  for (const [key, value] of Object.entries(values)) {
    if (value !== undefined && value !== '') params.set(key, String(value))
  }
  return params.size ? '?' + params : ''
}

async function errorFrom(response: Response) {
  const data = await response.json().catch(() => ({}))
  const detail = typeof data.error === 'string' ? data.error : data.error?.message
  const messages: Record<number, string> = {
    401: 'A sessão expirou. Entre novamente.',
    403: 'Seu perfil não tem acesso a este recurso.',
    404: 'Recurso não encontrado.',
    409: 'Este registro mudou. Atualize a página e tente novamente.',
    429: 'Limite atingido. Aguarde um momento e tente novamente.',
  }
  return new ApiError(response.status, detail || data.message || messages[response.status] || 'Não foi possível concluir a solicitação.')
}

export function client(csrf = '') {
  async function request(path: string, init: RequestInit = {}) {
    const headers = new Headers(init.headers)
    if (!headers.has('Accept')) headers.set('Accept', 'application/json')
    if (init.method && !['GET', 'HEAD'].includes(init.method) && csrf) headers.set('X-CSRF-Token', csrf)
    const response = await fetch('/api' + path, { ...init, headers, credentials: 'same-origin' })
    if (!response.ok) throw await errorFrom(response)
    return response
  }
  async function json<T>(path: string, method = 'GET', payload?: unknown): Promise<T> {
    const response = await request(path, {
      method,
      body: payload === undefined ? undefined : JSON.stringify(payload),
      headers: payload === undefined ? undefined : { 'Content-Type': 'application/json' },
    })
    return response.status === 204 ? undefined as T : response.json()
  }
  return { json, request }
}
export type Client = ReturnType<typeof client>

export function errorMessage(error: unknown) {
  if (error instanceof ApiError) return error.message
  return 'Verifique a conexão e tente novamente.'
}

export async function download(api: Client, path: string, suggestedName: string, payload?: unknown) {
  const headers = new Headers({ Accept: 'application/octet-stream' })
  if (payload !== undefined) headers.set('Content-Type', 'application/json')
  const result = await api.request(path, payload === undefined ? { headers } : {
    headers, method: 'POST', body: JSON.stringify(payload),
  })
  const url = URL.createObjectURL(await result.blob())
  const link = document.createElement('a')
  link.href = url
  link.download = suggestedName
  document.body.append(link)
  link.click()
  link.remove()
  setTimeout(() => URL.revokeObjectURL(url), 2_000)
}
