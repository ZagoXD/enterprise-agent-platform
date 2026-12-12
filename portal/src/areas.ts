import {
  BadgeCheck, Boxes, BriefcaseBusiness, Building2, ChartNoAxesCombined, ClipboardList,
  CodeXml, FileText, HandCoins, Megaphone, Plane, Receipt, ShoppingCart, Truck, Users,
} from 'lucide-react'

export const areas = [
  { id: 'direcao', name: 'Direção', icon: Building2, focus: 'Indicadores', summary: 'Acompanhe os indicadores consolidados das áreas.' },
  { id: 'rh', name: 'RH', icon: Users, focus: 'Colaboradores e férias', summary: 'Consulte o quadro demonstrativo e o calendário de férias.' },
  { id: 'ti', name: 'TI', icon: CodeXml, focus: 'Serviços e workers', summary: 'Monitore a operação dos serviços e da fila de desenvolvimento.' },
  { id: 'comercial', name: 'Comercial', icon: BriefcaseBusiness, focus: 'Vendas', summary: 'Acompanhe notas, clientes e o desempenho das filiais.' },
  { id: 'marketing', name: 'Marketing', icon: Megaphone, focus: 'Campanhas', summary: 'Acompanhe campanhas, canais e resultados simulados.' },
  { id: 'pricing', name: 'Pricing', icon: ChartNoAxesCombined, focus: 'Preços e margens', summary: 'Consulte preços e margens de produtos de demonstração.' },
  { id: 'faturamento', name: 'Faturamento', icon: Receipt, focus: 'Notas fiscais', summary: 'Consulte os documentos de saída e seus totais por filial.' },
  { id: 'financeiro', name: 'Financeiro', icon: HandCoins, focus: 'Contas a pagar e receber', summary: 'Consulte vencimentos e saldos da carteira de demonstração.' },
  { id: 'fiscal', name: 'Fiscal', icon: FileText, focus: 'Documentos fiscais', summary: 'Acompanhe documentos de saída e os critérios de consulta.' },
  { id: 'contabilidade', name: 'Contabilidade', icon: ClipboardList, focus: 'Lançamentos', summary: 'Consulte lançamentos sintéticos por centro de custo.' },
  { id: 'compras', name: 'Compras', icon: ShoppingCart, focus: 'Pedidos de compra', summary: 'Consulte fornecedores e pedidos emitidos pelas suas filiais.' },
  { id: 'supply', name: 'Supply', icon: Boxes, focus: 'Estoque', summary: 'Consulte saldos de estoque e abastecimento por filial.' },
  { id: 'comex', name: 'Comex', icon: Plane, focus: 'Processos aduaneiros', summary: 'Acompanhe processos fictícios de importação e exportação.' },
  { id: 'logistica', name: 'Logística', icon: Truck, focus: 'Entregas', summary: 'Consulte o andamento das entregas de demonstração.' },
  { id: 'qualidade', name: 'Qualidade', icon: BadgeCheck, focus: 'Inspeções', summary: 'Acompanhe inspeções e ocorrências simuladas.' },
]

export const areaNames = Object.fromEntries(areas.map((area) => [area.id, area.name])) as Record<string, string>
export type Area = (typeof areas)[number]

export const samples: Record<string, { columns: string[]; rows: string[][] }> = {
  direcao: { columns: ['Indicador', 'Período', 'Resultado'], rows: [['Pedidos processados', 'Mês atual', '389'], ['Áreas cadastradas', 'Mês atual', '15'], ['Filiais ativas', 'Mês atual', '3']] },
  rh: { columns: ['Colaborador fictício', 'Equipe', 'Situação'], rows: [['Pessoa Demo 01', 'Operações', 'Ativo'], ['Pessoa Demo 02', 'Comercial', 'Férias agendadas'], ['Pessoa Demo 03', 'Suporte', 'Ativo']] },
  marketing: { columns: ['Campanha', 'Canal', 'Situação'], rows: [['Catálogo de verão', 'E-mail', 'Em andamento'], ['Novos clientes', 'Busca', 'Encerrada'], ['Demonstração de produto', 'Orgânico', 'Planejada']] },
  pricing: { columns: ['Produto', 'Preço de referência', 'Margem'], rows: [['Produto Demo 014', 'R$ 149,00', '28%'], ['Produto Demo 039', 'R$ 89,90', '34%'], ['Produto Demo 106', 'R$ 59,70', '31%']] },
  financeiro: { columns: ['Título', 'Tipo', 'Saldo simulado'], rows: [['REC-0018', 'Receber', 'R$ 2.984,15'], ['PAG-0034', 'Pagar', 'R$ 1.472,90'], ['REC-0052', 'Receber', 'R$ 3.055,00']] },
  contabilidade: { columns: ['Lançamento', 'Centro de custo', 'Valor'], rows: [['LAN-0421', 'Operações', 'R$ 250,00'], ['LAN-0422', 'Logística', 'R$ 1.600,50'], ['LAN-0423', 'Comercial', 'R$ 980,00']] },
  comex: { columns: ['Processo', 'Modalidade', 'Situação'], rows: [['IMP-007', 'Importação', 'Em trânsito'], ['EXP-031', 'Exportação', 'Documentação'], ['IMP-009', 'Importação', 'Concluído']] },
  logistica: { columns: ['Entrega', 'Destino fictício', 'Situação'], rows: [['ENT-1117', 'Região 01', 'Em rota'], ['ENT-1118', 'Região 02', 'Entregue'], ['ENT-1119', 'Região 03', 'Separação']] },
  qualidade: { columns: ['Registro', 'Tipo', 'Resultado'], rows: [['INS-0091', 'Conferência de lote', 'Aprovado'], ['INS-0092', 'Inspeção de embalagem', 'Em revisão'], ['OCO-0210', 'Ocorrência interna', 'Concluída']] },
}
