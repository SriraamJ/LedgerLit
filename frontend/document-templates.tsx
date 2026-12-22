import { Field } from "./components"

export const documentTemplates = {
  classic: { label: "Classic", accent: "#252c39", heading: "#ffffff", ink: "#20242c", muted: "#596476", paper: "#f0f3f6", rule: "#cfd6dd", headerInk: "#252c39" },
  signature: { label: "Signature", accent: "#6451a4", heading: "#231b39", ink: "#231b39", muted: "#514764", paper: "#f2eef9", rule: "#d8cee8", headerInk: "#ffffff" },
  minimal: { label: "Minimal", accent: "#245e89", heading: "#eaf3f9", ink: "#1d3144", muted: "#456078", paper: "#f1f7fa", rule: "#cddce8", headerInk: "#18334c" },
} as const

export type DocumentTemplate = keyof typeof documentTemplates

export function TemplateSelect({ label = "Template", value, onChange, name, disabled, preview }: {
  label?: string; value: DocumentTemplate; onChange: (value: DocumentTemplate) => void; name?: string; disabled?: boolean; preview?: boolean
}) {
  const palette = documentTemplates[value]
  return <div className="document-template-picker">
    <Field label={label}><select name={name} value={value} onChange={event => onChange(event.target.value as DocumentTemplate)} disabled={disabled}>
      {Object.entries(documentTemplates).map(([key, { label }]) => <option key={key} value={key}>{label}</option>)}
    </select></Field>
    {preview && <div className="document-template-preview" aria-hidden="true" style={{ borderColor: palette.rule, backgroundColor: palette.paper }}>
      <div style={{ backgroundColor: palette.heading, color: palette.headerInk, borderBottomColor: palette.accent }} />
      <i style={{ backgroundColor: palette.accent }} /><i /><i /><i />
    </div>}
  </div>
}
