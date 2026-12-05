import * as React from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { get, post } from "@/lib/api";
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Dialog, DialogContent, Field, Input, PageHeader, Spinner, Stat, Tabs, TabsContent, TabsList, TabsTrigger, Textarea } from "@/components/ui";
import { ListPage } from "@/components/ListPage";
import { ResourcePage, RecordForm } from "@/components/ResourcePage";
import { toast } from "@/store/toast";
import { useAuth } from "@/store/auth";
import { dateOnly, num, peso } from "@/lib/utils";

function PayDialog({ row, url, onClose, title }: { row: any | null; url: string; onClose: () => void; title: string }) {
  const qc = useQueryClient();
  return <Dialog open={!!row} onOpenChange={(o) => !o && onClose()}><DialogContent title={title} description={row ? `Balance ${peso(num(row.amount) - num(row.amount_paid ?? row.paid))}` : undefined}>
    {row && <RecordForm submitLabel="Record payment" row={{ amount: num(row.amount) - num(row.amount_paid) }} fields={[{ name: "amount", label: "Amount", type: "number", required: true }, { name: "method", label: "Method", type: "text" }, { name: "reference", label: "Reference", type: "text" }, { name: "paid_at", label: "Date", type: "date" }]}
      onSubmit={async (p) => { await post(url.replace(":id", row.id), p); toast.success("Payment recorded"); onClose(); void qc.invalidateQueries(); }} />}
  </DialogContent></Dialog>;
}

function Income() {
  const q = useQuery({ queryKey: ["income-summary"], queryFn: () => get<any>("/m/accounting/income-summary") });
  return (
    <div className="space-y-4">
      {q.data && <div className="grid grid-cols-2 gap-3 lg:grid-cols-4"><Stat label="Net income (all time)" value={peso(num(q.data.total_gross) - num(q.data.total_tax))} /><Stat label="Gross receipts" value={peso(q.data.total_gross)} /><Stat label="Tax in receipts" value={peso(q.data.total_tax)} />{q.data.by_source.map((s: any) => <Stat key={s.source} label={`From ${s.source}`} value={peso(s.gross)} />)}</div>}
      <ResourcePage embedded title="Sales & income" description="Order and POS income is recorded automatically when payment is received. Add other income manually." scope="m" name="income" perm="accounting" singular="income entry" noDelete
        fields={[{ name: "description", label: "Description", type: "text", required: true }, { name: "amount", label: "Amount", type: "number", required: true }, { name: "tax_amount", label: "Tax portion", type: "number", defaultValue: 0 }, { name: "entry_date", label: "Date", type: "date" }]}
        filters={[{ name: "source", label: "Source", type: "select", options: [["order", "Online orders"], ["pos", "POS"], ["manual", "Manual"]] }]}
        columns={[{ key: "entry_date", label: "Date", render: (r) => dateOnly(r.entry_date) }, { key: "source", label: "Source", render: (r) => <Badge tone="gray">{r.source}</Badge> }, { key: "description", label: "Description" }, { key: "tax_amount", label: "Tax", align: "right", render: (r) => peso(r.tax_amount) }, { key: "amount", label: "Amount", align: "right", render: (r) => <span className={num(r.amount) < 0 ? "text-destructive" : ""}>{peso(r.amount)}</span> }]} />
    </div>
  );
}

function Payables() {
  const [row, setRow] = React.useState<any | null>(null);
  const can = useAuth((s) => s.can);
  const sum = useQuery({ queryKey: ["supplier-payables"], queryFn: () => get<any>("/m/accounting/supplier-payables") });
  return (
    <div className="space-y-4">
      <Card><CardHeader><CardTitle>Amounts owed per supplier</CardTitle></CardHeader><CardContent>{sum.isLoading ? <Spinner /> : <table className="w-full text-sm"><thead className="text-left text-xs uppercase text-muted-foreground"><tr><th>Supplier</th><th className="text-right">Billed</th><th className="text-right">Paid</th><th className="text-right">Owed</th><th className="text-right">Overdue</th></tr></thead><tbody className="divide-y">{sum.data.data.map((s: any) => <tr key={s.supplier_id}><td className="py-2">{s.supplier}</td><td className="text-right">{peso(s.billed)}</td><td className="text-right">{peso(s.paid)}</td><td className="text-right font-medium">{peso(s.owed)}</td><td className={`text-right ${num(s.overdue) ? "text-destructive" : ""}`}>{peso(s.overdue)}</td></tr>)}</tbody></table>}</CardContent></Card>
      <ListPage title="Payables" endpoint="/m/accounting/payables" queryKey="/m/accounting/payables" search={false} embedded filters={[{ name: "status", label: "Status", type: "select", options: ["open", "partial", "paid"].map((s) => [s, s] as [string, string]) }]}
        columns={[{ key: "supplier", label: "Supplier" }, { key: "po_no", label: "PO", render: (r) => r.po_no ?? "—" }, { key: "description", label: "Description" }, { key: "due_date", label: "Due", render: (r) => <span className={r.overdue ? "font-medium text-destructive" : ""}>{dateOnly(r.due_date)}</span> }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }, { key: "amount", label: "Amount", align: "right", render: (r) => peso(r.amount) }, { key: "balance", label: "Balance", align: "right", render: (r) => peso(r.balance) }]}
        rowActions={(r) => can("accounting.process") && !["paid", "void"].includes(r.status) ? <Button size="sm" variant="outline" onClick={() => setRow(r)}>Pay</Button> : null} />
      <PayDialog row={row} url="/m/accounting/payables/:id/pay" onClose={() => setRow(null)} title="Pay supplier" />
    </div>
  );
}

function Receivables() {
  const [row, setRow] = React.useState<any | null>(null);
  const can = useAuth((s) => s.can);
  return (
    <>
      <ResourcePage embedded title="Receivables" description="Amounts due from customers. Cash-on-delivery orders appear here once delivered." scope="m" name="receivables" perm="accounting" singular="receivable" noDelete
        fields={[{ name: "customer_id", label: "Customer", type: "lookup", required: true, lookup: { endpoint: "/m/r/customers", label: (r) => r.name } }, { name: "description", label: "Description", type: "text" }, { name: "amount", label: "Amount", type: "number", required: true }, { name: "due_date", label: "Due date", type: "date" }]}
        filters={[{ name: "status", label: "Status", type: "select", options: ["open", "partial", "paid"].map((s) => [s, s] as [string, string]) }]}
        columns={[{ key: "description", label: "Description", render: (r) => r.description ?? "—" }, { key: "due_date", label: "Due", render: (r) => dateOnly(r.due_date) }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }, { key: "amount", label: "Amount", align: "right", render: (r) => peso(r.amount) }, { key: "amount_paid", label: "Collected", align: "right", render: (r) => peso(r.amount_paid) }]}
        extraRowActions={(r) => can("accounting.process") && !["paid", "void"].includes(r.status) ? <Button size="sm" variant="outline" onClick={() => setRow(r)}>Collect</Button> : null} />
      <PayDialog row={row} url="/m/accounting/receivables/:id/pay" onClose={() => setRow(null)} title="Record collection" />
    </>
  );
}

function Bank() {
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  const [csv, setCsv] = React.useState(""); const [open, setOpen] = React.useState(false); const [match, setMatch] = React.useState<any | null>(null);
  const sum = useQuery({ queryKey: ["bank-summary"], queryFn: () => get<any>("/m/bank/summary") });
  const sugg = useQuery({ queryKey: ["bank-sugg", match?.id], queryFn: () => get<any>(`/m/bank/lines/${match.id}/suggestions`), enabled: !!match });
  const refresh = () => { void qc.invalidateQueries({ queryKey: ["bank-summary"] }); void qc.invalidateQueries({ queryKey: ["/m/r/bank-lines"] }); };
  const act = async (id: string, action: string) => { try { await post(`/m/bank/lines/${id}/${action}`, {}); refresh(); } catch (e) { toast.error((e as Error).message); } };
  const parse = () => csv.trim().split("\n").filter(Boolean).map((l) => { const [txn_date, description, amount, reference] = l.split(",").map((s) => s.trim()); return { txn_date, description, amount, reference: reference || undefined }; });
  return (
    <div className="space-y-4">
      {sum.data && <div className="grid grid-cols-2 gap-3 lg:grid-cols-4"><Stat label="Statement lines" value={sum.data.lines} /><Stat label="Matched" value={sum.data.matched} /><Stat label="Unmatched" value={sum.data.unmatched} hint={peso(sum.data.unmatched_total)} /><Stat label="Statement total" value={peso(sum.data.bank_total)} /></div>}
      <ResourcePage embedded title="Bank statement lines" description="Import lines from your bank statement, then match each to a recorded income, expense or supplier payment." scope="m" name="bank-lines" perm="accounting" singular="statement line"
        headerExtra={can("accounting.create") ? <Button variant="outline" onClick={() => setOpen(true)}>Import CSV lines</Button> : null}
        fields={[{ name: "bank_account", label: "Account", type: "text", defaultValue: "Main" }, { name: "txn_date", label: "Date", type: "date", required: true }, { name: "description", label: "Description", type: "text", required: true }, { name: "amount", label: "Amount (negative = money out)", type: "text", required: true }, { name: "reference", label: "Reference", type: "text" }]}
        filters={[{ name: "status", label: "Status", type: "select", options: ["unmatched", "matched", "ignored"].map((s) => [s, s] as [string, string]) }]}
        columns={[{ key: "txn_date", label: "Date", render: (r) => dateOnly(r.txn_date) }, { key: "description", label: "Description" }, { key: "reference", label: "Ref" }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }, { key: "amount", label: "Amount", align: "right", render: (r) => <span className={num(r.amount) < 0 ? "text-destructive" : ""}>{peso(r.amount)}</span> }]}
        extraRowActions={(r) => can("accounting.process") ? <>{r.status === "unmatched" && <><Button size="sm" variant="outline" onClick={() => setMatch(r)}>Match</Button><Button size="sm" variant="ghost" onClick={() => act(r.id, "ignore")}>Ignore</Button></>}{r.status === "matched" && <Button size="sm" variant="ghost" onClick={() => act(r.id, "unmatch")}>Unmatch</Button>}{r.status === "ignored" && <Button size="sm" variant="ghost" onClick={() => act(r.id, "restore")}>Restore</Button>}</> : null} />
      <Dialog open={open} onOpenChange={setOpen}><DialogContent title="Import statement lines" description="One line per transaction: date (YYYY-MM-DD), description, amount, reference (optional)." wide>
        <Textarea aria-label="CSV lines" className="font-mono text-xs" rows={8} placeholder={"2026-12-01,GCash payout,1500.00,REF1\n2026-12-02,Facebook ads,-1120.00"} value={csv} onChange={(e) => setCsv(e.target.value)} />
        <div className="mt-3 flex justify-end"><Button onClick={async () => { try { const r = await post<any>("/m/bank/import", { lines: parse() }); toast.success(`${r.imported} lines imported`); setOpen(false); setCsv(""); refresh(); } catch (e) { toast.error((e as Error).message); } }}>Import</Button></div>
      </DialogContent></Dialog>
      <Dialog open={!!match} onOpenChange={(o) => !o && setMatch(null)}><DialogContent title="Match to a recorded transaction" description={match ? `${match.description} · ${peso(match.amount)}` : undefined}>
        {sugg.isLoading ? <Spinner /> : (sugg.data?.data ?? []).length === 0 ? <p className="text-sm text-muted-foreground">No recorded transaction with the same amount within 10 days.</p> : <ul className="divide-y rounded-md border text-sm">{sugg.data.data.map((s: any) => <li key={s.type + s.id} className="flex items-center justify-between gap-2 p-3"><span>{s.description}<span className="block text-xs text-muted-foreground">{s.type.replace("_", " ")} · {dateOnly(s.date)}</span></span><Button size="sm" onClick={async () => { try { await post(`/m/bank/lines/${match.id}/match`, { type: s.type, id: s.id }); toast.success("Matched"); setMatch(null); refresh(); } catch (e) { toast.error((e as Error).message); } }}>{peso(s.amount)} · Match</Button></li>)}</ul>}
      </DialogContent></Dialog>
    </div>
  );
}

export default function Accounting() {
  return (
    <>
      <PageHeader title="Accounting" description="Income, expenses, payables, receivables, and bank reconciliation." />
      <Tabs defaultValue="income"><TabsList>{[["income", "Sales & income"], ["expenses", "Expenses"], ["payables", "Payables"], ["receivables", "Receivables"], ["bank", "Bank reconciliation"]].map(([v, l]) => <TabsTrigger key={v} value={v}>{l}</TabsTrigger>)}</TabsList>
        <TabsContent value="income"><Income /></TabsContent>
        <TabsContent value="expenses"><ResourcePage embedded title="Expenses" scope="m" name="expenses" perm="accounting" singular="expense" noDelete
          fields={[{ name: "category", label: "Category", type: "text", required: true }, { name: "description", label: "Description", type: "text", required: true }, { name: "payee", label: "Paid to", type: "text" }, { name: "amount", label: "Amount (incl. tax)", type: "number", required: true }, { name: "tax_amount", label: "Tax portion", type: "number", defaultValue: 0 }, { name: "expense_date", label: "Date", type: "date" }]}
          columns={[{ key: "expense_date", label: "Date", render: (r) => dateOnly(r.expense_date) }, { key: "category", label: "Category" }, { key: "description", label: "Description" }, { key: "payee", label: "Paid to" }, { key: "tax_amount", label: "Tax", align: "right", render: (r) => peso(r.tax_amount) }, { key: "amount", label: "Amount", align: "right", render: (r) => peso(r.amount) }]} /></TabsContent>
        <TabsContent value="payables"><Payables /></TabsContent><TabsContent value="receivables"><Receivables /></TabsContent><TabsContent value="bank"><Bank /></TabsContent>
      </Tabs>
    </>
  );
}
void Field; void Input; void Card;
