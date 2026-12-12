import { DataTable, SectionHead } from '../shared'

export type ExtensionSection = {
  title: string
  text?: string | null
  columns: string[]
  rows: string[][]
  buttons?: Array<{ id: string; label: string }>
}

export function ExtensionView({ sections, onAction }: { sections: ExtensionSection[]; onAction: (id: string) => void }) {
  return <div className="generated-widgets">{sections.map((section, index) =>
    <section className="panel content-panel generated-widget" key={index}>
      <SectionHead title={section.title} />
      {section.text && <p className="preline">{section.text}</p>}
      {section.buttons && <div className="inline-actions">{section.buttons.map((button) =>
        <button key={button.id} type="button" className="button compact" onClick={() => onAction(button.id)}>{button.label}</button>)}</div>}
      {section.columns.length > 0 && <DataTable columns={section.columns} rows={section.rows} caption={section.title} />}
    </section>)}</div>
}
