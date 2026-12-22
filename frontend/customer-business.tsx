import { useEffect, useState, type FormEvent } from "react"
import { Button, Empty, Field, Notice } from "./components"
import { call, dayLabel, decimalUnits, errorText, money, quantity, today, type Party, type Product } from "./data"
import { ReportExport, fixedReportValue, type ReportContext } from "./report-export"

export type BusinessLabel = { id: string; kind: "branch" | "employee" | "category"; name: string }
type Term = "manual" | "advance" | "immediate" | "net"
export type PriceRule = { productId: string | null; minimumMilli: number; unitPricePaise: number | null; discountBps: number | null }
export type Billing = {
  revision: number; creditLimitPaise: number | null; enforceLimit: boolean; paymentTerm: Term
  termDays: number | null; pricing: PriceRule[]; usedCreditPaise: number; advanceAvailablePaise: number
}
type FollowUpKind = "sales" | "quotation" | "payment"
type FollowUp = {
  id: string; customerId: string; customerName: string; kind: FollowUpKind; reference: string; dueOn: string
  employeeId: string | null; employeeName: string | null; completed: boolean; revision: number; remark: string
}
type History = {
  id: string; documentId: string; date: string; reference: string; productId: string; productName: string
  quantityMilli: number; unitPricePaise: number; discountPaise: number; netPaise: number; cancelled: boolean
}
type Due = { documentId: string; documentReference: string; documentDate: string; dueDate: string | null; outstandingPaise: number; openingBalance: boolean }
const termLabels: Record<Term, string> = { manual: "Set on invoice", advance: "Advance payment", immediate: "Immediate payment", net: "Payment days" }
const followLabels: Record<FollowUpKind, string> = { sales: "Sales", quotation: "Quotation", payment: "Payment" }

export function dueFromPolicy(date: string, billing?: Billing) {
  if (!billing || !date || billing.paymentTerm === "manual") return ""
  const parsed = Date.parse(date)
  if (!Number.isFinite(parsed)) return ""
  return new Date(parsed + (billing.termDays ?? 0) * 86400000).toISOString().slice(0, 10)
}

export function billingRule(rules: PriceRule[], product: string, quantityMilli: number) {
  return rules.filter(rule => (rule.productId === null || rule.productId === product) && rule.minimumMilli <= quantityMilli)
    .sort((a, b) => Number(!!b.productId) - Number(!!a.productId) || b.minimumMilli - a.minimumMilli)[0]
}

export function BusinessLabels({ products }: { products: Product[] }) {
  const [labels, setLabels] = useState<BusinessLabel[]>([])
  const [assignments, setAssignments] = useState<Record<string, string>>({})
  const [kind, setKind] = useState<BusinessLabel["kind"]>("branch")
  const [name, setName] = useState("")
  const [product, setProduct] = useState("")
  const [revision, setRevision] = useState(0)
  const [busy, setBusy] = useState(false)
  const [message, setMessage] = useState("")
  const [error, setError] = useState("")
  const names = { branch: "Branch", employee: "Employee / Salesperson", category: "Product category" }
  useEffect(() => {
    let active = true
    Promise.all([call<BusinessLabel[]>("list_business_labels"), call<{ productId: string; categoryId: string }[]>("list_product_categories")])
      .then(([items, categories]) => {
        if (active) { setLabels(items); setAssignments(Object.fromEntries(categories.map(row => [row.productId, row.categoryId]))) }
      }, reason => { if (active) setError(errorText(reason)) })
    return () => { active = false }
  }, [revision])
  async function save(command: string, args: Record<string, unknown>, done: string) {
    setBusy(true); setError(""); setMessage("")
    try { await call(command,args); setRevision(value => value + 1); setMessage(done); if (command === "add_business_label") setName("") }
    catch (reason) { setError(errorText(reason)) }
    finally { setBusy(false) }
  }
  return <section className="panel panel-body stack"><h3>Branches, staff and product categories</h3>
    <form className="inline-form" onSubmit={event => {
      event.preventDefault()
      if (name.trim()) void save("add_business_label",{ kind,name },"Saved.")
    }}>
      <Field label="Type"><select value={kind} onChange={event => setKind(event.target.value as BusinessLabel["kind"])}>
        {Object.entries(names).map(([id,label]) => <option key={id} value={id}>{label}</option>)}
      </select></Field>
      <Field label="Name"><input value={name} onChange={event => setName(event.target.value)} maxLength={100} required /></Field>
      <Button type="submit" disabled={busy || !name.trim()}>Add</Button>
    </form>
    {labels.length > 0 && <p className="subtle">{labels.filter(label => label.kind === kind).map(label => label.name).join(" · ")}</p>}
    <div className="fields-two">
      <Field label="Product"><select value={product} onChange={event => setProduct(event.target.value)}><option value="">Select a product</option>
        {products.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}
      </select></Field>
      <Field label="Assigned category"><select disabled={!product || busy} value={assignments[product] ?? ""} onChange={event =>
        void save("assign_product_category",{ product,categoryId:event.target.value || null },"Category saved.")}>
        <option value="">Unassigned</option>{labels.filter(label => label.kind === "category").map(label =>
          <option value={label.id} key={label.id}>{label.name}</option>)}
      </select></Field>
    </div>
    {message && <Notice>{message}</Notice>}{error && <Notice danger>{error}</Notice>}
  </section>
}

export function CustomerWorkspace({ party, products, parties, canWrite, day, context, onDocument, onStatement, onAdvances }: {
  party: Party; products: Product[]; parties: Party[]; canWrite: boolean; day: string; context: ReportContext
  onDocument: (id: string) => void; onStatement: () => void; onAdvances: () => void
}) {
  const [tab, setTab] = useState<"history" | "outstanding" | "billing" | "followups">("history")
  const tabs = { history:"Purchase history", outstanding:"Outstanding", billing:"Billing settings", followups:"Follow-ups" } as const
  return <div className="drawer-body stack">
    <div className="page-actions">
      {Object.entries(tabs).map(([key,title]) => <Button key={key} aria-pressed={tab === key} onClick={() => setTab(key as typeof tab)}>{title}</Button>)}
      <Button onClick={onStatement}>Account statement</Button>
      {canWrite && <Button onClick={onAdvances}>Advances</Button>}
    </div>
    {tab === "history" && <PurchaseHistory id={party.id} day={day} context={context} onDocument={onDocument} />}
    {tab === "outstanding" && <CustomerOutstanding id={party.id} day={day} onDocument={onDocument} />}
    {tab === "billing" && <BillingSettings id={party.id} products={products} canWrite={canWrite} />}
    {tab === "followups" && <CustomerFollowUps initialCustomer={party.id} parties={parties} canWrite={canWrite} day={day} />}
  </div>
}

function PurchaseHistory({ id, day, context, onDocument }: {
  id:string; day:string; context:ReportContext; onDocument:(id:string)=>void
}) {
  const [range, setRange] = useState({ from:"2017-07-01",through:day })
  const [dates, setDates] = useState(range)
  const [rows, setRows] = useState<History[]>()
  const [search, setSearch] = useState("")
  const [error, setError] = useState("")
  useEffect(() => {
    let active = true
    call<History[]>("get_customer_purchase_history", { id, ...range }).then(
      data => { if (active) { setRows(data); setError("") } },
      reason => { if (active) setError(errorText(reason)) },
    )
    return () => { active = false }
  },[id,range])
  const visible=(rows ?? []).filter(row => `${row.productName} ${row.reference}`.toLowerCase().includes(search.trim().toLowerCase()))
  return <div className="stack">
    <form className="inline-form" onSubmit={event => {event.preventDefault();setRows(undefined);setRange({...dates})}}>
      <Field label="From"><input type="date" required value={dates.from} max={dates.through} onChange={event => setDates({...dates,from:event.target.value})} /></Field>
      <Field label="Through"><input type="date" required value={dates.through} min={dates.from} max={day} onChange={event => setDates({...dates,through:event.target.value})} /></Field>
      <Button type="submit">Apply dates</Button>
    </form>
    <div className="page-actions"><Field label="Find item or invoice"><input value={search} onChange={event => setSearch(event.target.value)} /></Field>
      <ReportExport disabled={!rows} load={() => ({
        ...context,id:"customer-purchase-history",title:"Customer purchase history",filePeriod:range.through,
        details:{ Period:`${dayLabel(range.from)} – ${dayLabel(range.through)}` },
        columns:[["date","Date"],["invoice","Invoice"],["item","Product"],["quantity","Quantity","milli"],["price","Unit price","paise"],
          ["discount","Discount","paise"],["net","Net sales","paise"],["status","Status"]],
        rows:visible.map(row => [row.date,row.reference,row.productName,row.quantityMilli,row.unitPricePaise,row.discountPaise,row.netPaise,row.cancelled?"Cancelled":"Posted"]),
      })} />
    </div>
    {error && <Notice danger>{error}</Notice>}
    {!rows && !error && <p role="status">Loading purchase history…</p>}
    {rows && (visible.length ? <div className="table-scroll"><table className="ledger-table"><thead><tr>
      <th>Date / invoice</th><th>Product</th><th className="numeric">Quantity</th><th className="numeric">Unit price</th>
      <th className="numeric">Discount</th><th className="numeric">Net sales</th>
    </tr></thead><tbody>{visible.map(row => <tr key={row.id}>
      <td><button className="document-link" onClick={() => onDocument(row.documentId)}>{row.reference}</button>
        <div className="subtle">{dayLabel(row.date)}{row.cancelled ? " · Cancelled" : ""}</div></td><td>{row.productName}</td>
      <td className="numeric">{quantity(row.quantityMilli)}</td><td className="numeric">{money(row.unitPricePaise)}</td>
      <td className="numeric">{money(row.discountPaise)}</td><td className="numeric">{money(row.netPaise)}</td>
    </tr>)}</tbody></table></div> : <Empty title="No matching purchases" />)}
  </div>
}

function CustomerOutstanding({ id,day,onDocument }: {id:string;day:string;onDocument:(id:string)=>void}) {
  const [rows,setRows]=useState<Due[]>()
  const [error,setError]=useState("")
  useEffect(() => {
    let active=true
    call<Due[]>("list_outstanding_documents",{ direction:"customer_receipt",asOf:day,partyId:id,limit:100,offset:0,allRows:true }).then(
      data=>{if(active)setRows(data)},reason=>{if(active)setError(errorText(reason))},
    )
    return ()=>{active=false}
  },[id,day])
  const total=(rows??[]).reduce((sum,row)=>sum+row.outstandingPaise,0)
  const overdue=(rows??[]).filter(row=>row.dueDate && row.dueDate<day).reduce((sum,row)=>sum+row.outstandingPaise,0)
  const upcoming=(rows??[]).filter(row=>row.dueDate && row.dueDate>=day).reduce((sum,row)=>sum+row.outstandingPaise,0)
  return <div className="stack">
    {error && <Notice danger>{error}</Notice>}{!rows&&!error&&<p role="status">Loading outstanding balances…</p>}
    {rows&&<>
      <dl className="detail-grid"><div><dt>Total outstanding</dt><dd>{money(total)}</dd></div><div><dt>Overdue</dt><dd>{money(overdue)}</dd></div>
        <div><dt>Upcoming dues</dt><dd>{money(upcoming)}</dd></div></dl>
      {rows.length ? <div className="table-scroll"><table className="ledger-table"><thead><tr><th>Invoice</th><th>Due</th><th className="numeric">Pending</th></tr></thead>
        <tbody>{[...rows].sort((a,b)=>(a.dueDate??"9999").localeCompare(b.dueDate??"9999")).map(row=><tr key={row.documentId}>
          <td>{row.openingBalance ? row.documentReference : <button className="document-link" onClick={()=>onDocument(row.documentId)}>{row.documentReference}</button>}</td>
          <td>{row.dueDate?dayLabel(row.dueDate):"—"}</td><td className="numeric">{money(row.outstandingPaise)}</td></tr>)}</tbody>
      </table></div> : <Empty title="No outstanding invoices" />}
    </>}
  </div>
}

type RuleEdit = { productId: string; minimum: string; type: "discount" | "price"; value: string }
function BillingSettings({ id,products,canWrite }:{id:string;products:Product[];canWrite:boolean}) {
  const [policy,setPolicy]=useState<Billing>()
  const [limit,setLimit]=useState("")
  const [enforce,setEnforce]=useState(false)
  const [term,setTerm]=useState<Term>("manual")
  const [days,setDays]=useState("30")
  const [rules,setRules]=useState<RuleEdit[]>([])
  const [error,setError]=useState("")
  const [busy,setBusy]=useState(false)
  const [notice,setNotice]=useState("")
  function populate(data:Billing) {
    setPolicy(data)
    setLimit(data.creditLimitPaise==null?"":fixedReportValue(data.creditLimitPaise,"paise"))
    setEnforce(data.enforceLimit);setTerm(data.paymentTerm);setDays(String(data.termDays ?? 30))
    setRules(data.pricing.map(rule=>({
      productId:rule.productId??"",minimum:fixedReportValue(rule.minimumMilli,"milli"),
      type:rule.unitPricePaise==null?"discount":"price",
      value:fixedReportValue(rule.unitPricePaise??rule.discountBps??0,"paise"),
    })))
  }
  useEffect(()=>{
    let active=true
    call<Billing>("get_customer_billing",{id}).then(data=>{if(active)populate(data)},reason=>{if(active)setError(errorText(reason))})
    return()=>{active=false}
  },[id])
  function change(index:number,patch:Partial<RuleEdit>){setRules(current=>current.map((rule,i)=>i===index?{...rule,...patch}:rule))}
  async function save(event:FormEvent){
    event.preventDefault()
    if(!policy||busy||!canWrite)return
    setBusy(true);setError("");setNotice("")
    try{
      await call("save_customer_billing",{id,input:{
        revision:policy.revision,creditLimitPaise:limit.trim()?decimalUnits(limit,2,"credit limit"):null,enforceLimit:enforce,
        paymentTerm:term,termDays:term==="net"?decimalUnits(days,0,"payment days"):null,
        pricing:rules.map(rule=>({productId:rule.productId||null,minimumMilli:decimalUnits(rule.minimum||"0",3,"minimum quantity"),
          unitPricePaise:rule.type==="price"?decimalUnits(rule.value,2,"unit price"):null,
          discountBps:rule.type==="discount"?decimalUnits(rule.value,2,"discount percentage"):null})),
      }})
      populate(await call<Billing>("get_customer_billing",{id}));setNotice("Customer billing settings saved.")
    }catch(reason){setError(errorText(reason))}finally{setBusy(false)}
  }
  return <form className="stack" onSubmit={event=>void save(event)}>
    {error&&<Notice danger>{error}</Notice>}{notice&&<Notice>{notice}</Notice>}
    {!policy&&!error&&<p role="status">Loading billing settings…</p>}
    {policy&&<>
      <dl className="detail-grid"><div><dt>Credit used</dt><dd>{money(policy.usedCreditPaise)}</dd></div>
        <div><dt>Available credit</dt><dd>{policy.creditLimitPaise==null?"Unlimited":money(Math.max(0,policy.creditLimitPaise-policy.usedCreditPaise))}</dd></div>
        <div><dt>Available advances</dt><dd>{money(policy.advanceAvailablePaise)}</dd></div></dl>
      <fieldset disabled={busy||!canWrite} className="stack">
        <div className="fields-two">
          <Field label="Credit limit (₹)" hint="Leave blank for unlimited credit."><input inputMode="decimal" value={limit} onChange={event=>{setLimit(event.target.value);if(!event.target.value)setEnforce(false)}} /></Field>
          <Field label="Payment term"><select value={term} onChange={event=>setTerm(event.target.value as Term)}>
            {Object.entries(termLabels).map(([key,label])=><option value={key} key={key}>{label}</option>)}
          </select></Field>
          {term==="net"&&<><Field label="Set number of days"><input type="number" min="1" max="365" step="1" value={days} required onChange={event=>setDays(event.target.value)} /></Field>
            <div className="page-actions">{[15,30,45,60,90].map(value=><Button key={value} aria-pressed={days===String(value)} onClick={()=>setDays(String(value))}>{value} days</Button>)}</div></>}
        </div>
        <label className="check-field"><input type="checkbox" disabled={!limit.trim()} checked={enforce} onChange={event=>setEnforce(event.target.checked)} />Restrict credit billing above the limit</label>
        <h3>Customer pricing</h3>
        <p className="subtle">A product rule takes priority over an all-products discount. The largest qualifying quantity threshold applies.</p>
        {rules.map((rule,index)=><div className="entry-line stack" key={index}><div className="fields-two">
          <Field label={`Pricing item ${index+1}`}><select value={rule.productId} onChange={event=>change(index,{productId:event.target.value})}>
            <option value="">All products</option>{products.filter(item=>item.id===rule.productId||item.name).map(item=><option key={item.id} value={item.id}>{item.name}</option>)}
          </select></Field>
          <Field label="Minimum quantity"><input inputMode="decimal" value={rule.minimum} onChange={event=>change(index,{minimum:event.target.value})} /></Field>
          <Field label="Pricing type"><select value={rule.type} onChange={event=>change(index,{type:event.target.value as RuleEdit["type"]})}>
            <option value="discount">Discount %</option><option value="price">Special unit price</option></select></Field>
          <Field label={rule.type==="discount"?"Discount (%)":"Unit price (₹)"}><input inputMode="decimal" value={rule.value} required onChange={event=>change(index,{value:event.target.value})} /></Field>
        </div><div className="page-actions"><Button onClick={()=>setRules(current=>current.filter((_,i)=>i!==index))}>Remove rule</Button></div></div>)}
        <div className="page-actions">
          <Button onClick={()=>setRules(current=>[...current,{productId:"",minimum:"0",type:"discount",value:""}])}>Add pricing rule</Button>
          {canWrite&&<Button type="submit" variant="primary">Save billing settings</Button>}
        </div>
      </fieldset>
    </>}
  </form>
}

type FollowHistory={revision:number;date:string;author:string;remark:string;dueOn:string;employeeName:string|null;completed:boolean}
export function CustomerFollowUps({initialCustomer,parties,canWrite,day,dueInitially=false}:{initialCustomer?:string;parties:Party[];canWrite:boolean;day:string;dueInitially?:boolean}) {
  const [entries,setEntries]=useState<FollowUp[]>()
  const [staff,setStaff]=useState<BusinessLabel[]>([])
  const [customer,setCustomer]=useState(initialCustomer??"")
  const [dueOnly,setDueOnly]=useState(dueInitially)
  const [selected,setSelected]=useState<FollowUp>()
  const [editing,setEditing]=useState(false)
  const [form,setForm]=useState({customerId:initialCustomer??"",kind:"sales" as FollowUpKind,reference:"",dueOn:day,employeeId:"",completed:false,remark:""})
  const [history,setHistory]=useState<FollowHistory[]>()
  const [revision,setRevision]=useState(0)
  const [busy,setBusy]=useState(false)
  const [error,setError]=useState("")
  useEffect(()=>{
    let active=true
    Promise.all([call<FollowUp[]>("list_customer_follow_ups",{customer:customer||null,dueOnly}),call<BusinessLabel[]>("list_business_labels")]).then(
      ([data,labels])=>{if(active){setEntries(data);setStaff(labels.filter(label=>label.kind==="employee"))}},
      reason=>{if(active)setError(errorText(reason))},
    )
    return()=>{active=false}
  },[customer,dueOnly,revision])
  useEffect(()=>{
    if(!selected)return
    let active=true
    call<FollowHistory[]>("get_customer_follow_up_history",{id:selected.id}).then(
      data=>{if(active)setHistory(data)},reason=>{if(active)setError(errorText(reason))},
    )
    return()=>{active=false}
  },[selected])
  function open(entry?:FollowUp){
    setError("");setHistory(undefined);setSelected(entry);setEditing(true)
    setForm({customerId:entry?.customerId??(customer||initialCustomer||""),kind:entry?.kind??"sales",reference:entry?.reference??"",
      dueOn:entry?.dueOn??day,employeeId:entry?.employeeId??"",completed:entry?.completed??false,remark:""})
  }
  async function save(event:FormEvent) {
    event.preventDefault()
    if(!canWrite||busy)return
    setBusy(true);setError("")
    try {
      await call("save_customer_follow_up",{input:{...form,employeeId:form.employeeId||null,id:selected?.id??crypto.randomUUID(),revision:selected?.revision??null}})
      setSelected(undefined);setEditing(false);setRevision(value=>value+1)
    }catch(reason){setError(errorText(reason))}finally{setBusy(false)}
  }
  return <div className="stack">
    <div className="page-actions">
      {!initialCustomer&&<Field label="Customer filter"><select value={customer} onChange={event=>{setCustomer(event.target.value);setEditing(false);setSelected(undefined)}}>
        <option value="">All customers</option>{parties.filter(party=>party.kind==="customer").map(party=><option key={party.id} value={party.id}>{party.name}</option>)}
      </select></Field>}
      <Button aria-pressed={dueOnly} onClick={()=>setDueOnly(value=>!value)}>Due follow-ups</Button>
      {canWrite&&<Button variant="primary" onClick={()=>open()}>New follow-up</Button>}
    </div>
    {error&&<Notice danger>{error}</Notice>}
    {editing&&<section className="panel panel-body stack">
      <h3>{selected?"Follow-up details":"New follow-up"}</h3>
      {canWrite&&<form className="stack" onSubmit={event=>void save(event)}>
        <div className="fields-two">
          <Field label="Customer"><select required disabled={!!(selected||initialCustomer)} value={form.customerId} onChange={event=>setForm({...form,customerId:event.target.value})}>
            <option value="">Choose customer</option>{parties.filter(party=>party.kind==="customer").map(party=><option key={party.id} value={party.id}>{party.name}</option>)}
          </select></Field>
          <Field label="Type"><select value={form.kind} onChange={event=>setForm({...form,kind:event.target.value as FollowUpKind})}>
            {Object.entries(followLabels).map(([key,label])=><option key={key} value={key}>{label}</option>)}
          </select></Field>
          <Field label="Reference"><input maxLength={120} value={form.reference} onChange={event=>setForm({...form,reference:event.target.value})} /></Field>
          <Field label="Follow-up date"><input type="date" required value={form.dueOn} onChange={event=>setForm({...form,dueOn:event.target.value})} /></Field>
          <Field label="Assigned employee"><select value={form.employeeId} onChange={event=>setForm({...form,employeeId:event.target.value})}>
            <option value="">Unassigned</option>{staff.map(label=><option key={label.id} value={label.id}>{label.name}</option>)}
          </select></Field>
          <Field label="Status"><select value={form.completed?"completed":"open"} onChange={event=>setForm({...form,completed:event.target.value==="completed"})}>
            <option value="open">Open</option><option value="completed">Completed</option>
          </select></Field>
        </div>
        <Field label="Remark"><textarea value={form.remark} onChange={event=>setForm({...form,remark:event.target.value})} required maxLength={2000}/></Field>
        <div className="page-actions"><Button type="submit" variant="primary" disabled={busy}>Save follow-up</Button></div>
      </form>}
      {history?.map(row=><div key={row.revision}><strong>{row.author}</strong><div className="subtle">{dayLabel(row.date)} · {row.completed?"Completed":"Open"} · Due {dayLabel(row.dueOn)}{row.employeeName&&` · ${row.employeeName}`}</div><p>{row.remark}</p></div>)}
      <div className="page-actions"><Button onClick={()=>{setEditing(false);setSelected(undefined)}}>Close details</Button></div>
    </section>}
    {!entries&&!error&&<p role="status">Loading follow-ups…</p>}
    {entries&&(entries.length?<div className="table-scroll"><table className="ledger-table"><thead><tr><th>Customer / type</th><th>Reference</th><th>Due</th><th>Assigned</th><th>Latest remark</th></tr></thead>
      <tbody>{entries.map(row=><tr key={row.id}>
        <td><button className="document-link" onClick={()=>open(row)}>{row.customerName}</button><div className="subtle">{followLabels[row.kind]}</div></td>
        <td>{row.reference||"—"}</td><td>{dayLabel(row.dueOn)}<div className={!row.completed&&row.dueOn<=day?"low-stock-label":"subtle"}>{row.completed?"Completed":row.dueOn<=day?"Due":"Open"}</div></td>
        <td>{row.employeeName??"—"}</td><td>{row.remark}</td></tr>)}</tbody>
    </table></div>:<Empty title={dueOnly?"No follow-ups due":"No follow-ups found"}/>)}
  </div>
}
