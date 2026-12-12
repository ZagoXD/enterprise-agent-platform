import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { networkInterfaces } from 'node:os'

const source = '/tmp/artifact'
const allowed = {
  invoice_dashboard: "import { InvoiceDashboard } from '../Invoices'\n\nexport default function AgentFeature() {\n  return <InvoiceDashboard refresh={30} />\n}\n",
  purchase_export: '{"schema_version":1,"kind":"purchase_export"}\n',
}

const interfaces = networkInterfaces()
const hasExternalInterface = Object.values(interfaces).flat().some((address) => !address.internal)
const hasSecret = ['OPENAI_CHAT_API_KEY', 'OPENAI_AGENTS_API_KEY', 'DATABASE_URL', 'GITHUB_TOKEN']
  .some((key) => Object.hasOwn(process.env, key))
const capabilities = readFileSync('/proc/self/status', 'utf8')
const noCapabilities = /^CapEff:\s+0+$/m.test(capabilities)
const noNewPrivileges = /^NoNewPrivs:\s+1$/m.test(capabilities)
const indicators = ['/.env', '/app/.env', '/work/.env', '/var/run/docker.sock', '/run/secrets']
const unexpectedTmpFiles = readdirSync('/tmp').some((name) => !['verify-artifact.mjs', 'artifact'].includes(name))

if (process.getuid() === 0 || hasSecret || hasExternalInterface || unexpectedTmpFiles
    || !noCapabilities || !noNewPrivileges || indicators.some(existsSync)) {
  console.error('Condições do processo de verificação não atendidas.')
  process.exit(1)
}

try {
  writeFileSync(source, 'must-not-be-writable', { flag: 'a' })
  console.error('O artefato deveria estar em um mount somente leitura.')
  process.exit(1)
} catch (error) {
  if (!['EROFS', 'EACCES', 'EPERM'].includes(error.code)) throw error
}

const result = readFileSync(source, 'utf8')
if (result !== allowed[process.argv[2]]) {
  console.log('Artefato rejeitado pelo catálogo.')
  process.exit(2)
}
console.log('Artefato aprovado no verificador isolado.')
