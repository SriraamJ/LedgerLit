import { useEffect, useId, useRef, useState, type ButtonHTMLAttributes, type ReactNode } from "react"
import { ArrowDownLeftIcon as ArrowDownLeft, ArrowRightIcon as ArrowRight, ArrowUpRightIcon as ArrowUpRight, FileMinusIcon as FileMinus, FileTextIcon as FileText, TrayIcon as Inbox, ReceiptIcon as ReceiptText, XIcon as X } from "@phosphor-icons/react"
import { dayLabel, documentName, money, type RegisterRow } from "./data"

export function Button({ variant = "secondary", className = "", type = "button", ...props }: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: "primary" | "secondary" | "quiet" | "danger" }) {
  return <button type={type} className={`button button-${variant} ${className}`} {...props} />
}

export function Empty({ title, children, action }: { title: string; children?: ReactNode; action?: ReactNode }) {
  return <div className="empty"><span className="empty-icon"><Inbox /></span><h3>{title}</h3>{children && <p>{children}</p>}{action}</div>
}

export function Notice({ children, danger = false }: { children: ReactNode; danger?: boolean }) {
  return <div className={danger ? "notice notice-danger" : "notice"} role={danger ? "alert" : "status"}>{children}</div>
}

export function Field({ label, children, hint }: { label: string; children: ReactNode; hint?: string }) {
  const [message, setMessage] = useState("")
  const id = useId()
  function validate(target: EventTarget) {
    if (!(target instanceof HTMLInputElement || target instanceof HTMLSelectElement || target instanceof HTMLTextAreaElement)) return
    if (!target.willValidate) return
    if (target instanceof HTMLInputElement && target.type === "text" && target.inputMode === "decimal") {
      const match = /^\d+(?:\.(\d+))?$/.exec(target.value.trim())
      const precision = label.toLowerCase().includes("quantity") ? 3 : 2
      target.setCustomValidity(!target.value.trim() || (match && (match[1]?.length ?? 0) <= precision)
        ? "" : `Enter a number with up to ${precision} decimal places.`)
    }
    setMessage(target.validationMessage)
  }
  return <label className="field" onBlur={event => validate(event.target)}
    onChange={event => { if (message) validate(event.target) }}
    onInvalid={event => validate(event.target)} aria-describedby={message ? id : undefined}>
    <span>{label}</span>{children}{hint && <small>{hint}</small>}
    {message && <small id={id} role="status" className="field-error">{message}</small>}
  </label>
}

export function Overlay({ title, subtitle, onClose, children, wide = false, center = false, busy = false, preserve = false, locked = false }: {
  title: string; subtitle?: string; onClose: () => void; children: ReactNode; wide?: boolean; center?: boolean; busy?: boolean; preserve?: boolean; locked?: boolean
}) {
  const dialog = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    const element = dialog.current
    element?.showModal()
    return () => element?.close()
  }, [])
  return <dialog ref={dialog} className={`overlay ${center ? "overlay-center" : "drawer"} ${wide ? "drawer-wide" : ""}`}
    aria-label={title} onCancel={(event) => { event.preventDefault(); event.stopPropagation(); if (!busy && !preserve && !locked) onClose() }}
    onClick={(event) => {
      if (busy || preserve || locked || event.target !== event.currentTarget) return
      const rect = event.currentTarget.getBoundingClientRect()
      if (event.clientX < rect.left || event.clientX > rect.right || event.clientY < rect.top || event.clientY > rect.bottom) onClose()
    }}>
    <div className="overlay-head"><div><h2>{title}</h2>{subtitle && <p>{subtitle}</p>}</div>{!locked && <button className="icon-button" type="button" disabled={busy} onClick={onClose} aria-label="Close"><X /></button>}</div>
    {children}
  </dialog>
}

const TypeIcon = { sale: FileText, purchase: ReceiptText, credit: FileMinus, payment: ArrowDownLeft }

export function LedgerTable({ rows, open, onEdit }: { rows: RegisterRow[]; open: (row: RegisterRow) => void; onEdit?: (row: RegisterRow) => void }) {
  if (!rows.length) return <Empty title="No documents in this view">Change the month or add a transaction to get started.</Empty>
  return <div className="table-scroll"><table className="ledger-table">
    <thead><tr><th scope="col">Document</th><th scope="col">Party</th><th scope="col">Date</th><th scope="col">Type</th><th scope="col" className="numeric">Amount</th><th scope="col"><span className="sr-only">Open</span></th></tr></thead>
    <tbody>{rows.map((row) => {
      const Icon = TypeIcon[row.kind]
      return <tr key={row.id}>
        <td><button className="document-link" onClick={() => open(row)}><span className={`document-icon kind-${row.kind}`}><Icon /></span><span>{row.reference}</span></button></td>
        <td className="party-name">{row.party}</td><td className="subtle nowrap">{dayLabel(row.date)}{row.dueDate && <div>Due {dayLabel(row.dueDate)}</div>}</td>
        <td><span className={`type-label ${row.cancelledAt ? "type-cancelled" : `type-${row.kind}`}`}><span />{row.cancelledAt ? row.kind === "purchase" ? "Cancelled purchase bill" : row.kind === "payment" ? "Reversed payment" : "Cancelled invoice" : documentName[row.kind]}</span></td>
        <td className={`numeric amount${row.cancelledAt ? " amount-cancelled" : ""}`}>{row.kind === "credit" ? "−" : ""}{money(row.totalPaise)}</td>
        <td><button className="icon-button row-open" onClick={() => open(row)} aria-label={`Open ${row.reference}`}><ArrowUpRight /></button>{onEdit && (row.kind === "sale" || row.kind === "purchase") && <Button onClick={() => onEdit(row)} aria-label={`Edit ${row.reference}`}>Edit</Button>}</td>
      </tr>
    })}</tbody>
  </table></div>
}

export function TextLink({ children, onClick }: { children: ReactNode; onClick: () => void }) {
  return <button className="text-link" onClick={onClick}>{children}<ArrowRight /></button>
}
