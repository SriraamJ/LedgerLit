import { useEffect, useState, type FormEvent } from "react"
import { Button, Field, Notice } from "./components"
import { call, errorText } from "./data"

export function RecoveryCodeView({ code, onDone }: { code: string; onDone: () => void }) {
  const [saved, setSaved] = useState(false)
  return <>
    <div className="drawer-body">
      <p>Save this one-time code in a password manager or another private place. LedgerLit shows it only now.</p>
      <code className="recovery-code">{code}</code>
      <label className="check-field"><input type="checkbox" checked={saved} onChange={event => setSaved(event.target.checked)} />I saved my recovery code</label>
    </div>
    <div className="drawer-actions"><Button variant="primary" disabled={!saved} onClick={onDone}>Continue</Button></div>
  </>
}

export function ResetOwnerPassword({ companyId, companyName, onBack }: {
  companyId: string; companyName: string; onBack: (changed?: boolean) => void
}) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [replacement, setReplacement] = useState("")

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const data = new FormData(event.currentTarget)
    const password = String(data.get("password") ?? "")
    if (password !== data.get("confirmation")) {
      setError("Enter the same new password twice.")
      return
    }
    setBusy(true)
    setError("")
    try {
      setReplacement(await call<string>("reset_owner_password", {
        companyId, password, recoveryCode: String(data.get("recoveryCode") ?? ""),
      }))
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  if (replacement) return <>
    <div className="drawer-body"><Notice>Password reset. Save your replacement recovery code before signing in.</Notice></div>
    <RecoveryCodeView code={replacement} onDone={() => onBack(true)} />
  </>
  return <form className="drawer-form" onSubmit={event => void submit(event)}>
    <div className="drawer-body">
      <h3>Recover the owner account</h3>
      <p className="subtle">{companyName}</p>
      {error && <Notice danger>{error}</Notice>}
      <Field label="Recovery code"><input type="password" autoComplete="off" name="recoveryCode" maxLength={96} required autoFocus disabled={busy} /></Field>
      <Field label="New password" hint="At least 8 characters"><input type="password" autoComplete="new-password" name="password" minLength={8} required disabled={busy} /></Field>
      <Field label="Confirm new password"><input type="password" autoComplete="new-password" name="confirmation" minLength={8} required disabled={busy} /></Field>
    </div>
    <div className="drawer-actions">
      <Button disabled={busy} onClick={() => onBack()}>Back to sign in</Button>
      <Button variant="primary" type="submit" disabled={busy}>{busy ? "Resetting…" : "Reset password"}</Button>
    </div>
  </form>
}

export function OwnerRecoverySettings() {
  const [configured, setConfigured] = useState<boolean | null>(null)
  const [busy, setBusy] = useState(false)
  const [code, setCode] = useState("")
  const [error, setError] = useState("")

  useEffect(() => {
    let active = true
    call<boolean>("owner_recovery_configured").then(value => {
      if (active) setConfigured(value)
    }, reason => {
      if (active) setError(errorText(reason))
    })
    return () => { active = false }
  }, [])

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const form = event.currentTarget
    const password = String(new FormData(form).get("password") ?? "")
    setBusy(true)
    setError("")
    try {
      setCode(await call<string>("replace_owner_recovery_code", { password }))
      setConfigured(true)
      form.reset()
    } catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }

  return <section className="panel" aria-label="Owner account recovery">
    <div className="panel-head"><div><h2>Owner account recovery</h2>
      <p>{configured === null ? "Recovery code settings" : configured ? "Recovery code is set up" : "Set up a code to recover your owner password"}</p>
    </div></div>
    {code ? <RecoveryCodeView code={code} onDone={() => setCode("")} /> :
      <form className="panel-body stack" onSubmit={event => void submit(event)}>
        {error && <Notice danger>{error}</Notice>}
        {configured !== null && <>
          {configured && <p className="subtle">Generating a new code replaces your previous code.</p>}
          <Field label="Current owner password"><input name="password" autoComplete="current-password" type="password" required disabled={busy} /></Field>
          <div className="page-actions"><Button type="submit" disabled={busy}>{busy ? "Generating…" : configured ? "Replace recovery code" : "Generate recovery code"}</Button></div>
        </>}
      </form>}
  </section>
}
