import * as React from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { get, post, put, download, qs } from "@/lib/api";
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Dialog, DialogContent, ErrorBox, Field, Input, PageHeader, Select, Spinner, Stat, Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui";
import { ListPage } from "@/components/ListPage";
import { RecordForm, ResourcePage } from "@/components/ResourcePage";
import { Chart } from "@/components/Chart";
import { toast } from "@/store/toast";
import { dateOnly, dateTime, num, peso, titleCase } from "@/lib/utils";

export function AdminDashboard() {
  const q = useQuery({ queryKey: ["a-dash"], queryFn: () => get<any>("/admin/dashboard") });
  if (q.isLoading) return <Spinner />;
  if (q.isError) return <ErrorBox error={q.error} />;
  const d = q.data;
  return (<><PageHeader title="Platform overview" description="Merchants, suppliers, transactions and subscriptions across TindaHUB." />
    <div className="grid grid-cols-2 gap-3 lg:grid-cols-4"><Stat label="Merchants" value={d.merchants} hint={`${d.merchants_by_status.pending ?? 0} awaiting approval`} /><Stat label="Registered suppliers" value={d.suppliers} hint={`${d.suppliers_pending} pending`} /><Stat label="Orders" value={d.orders} hint={`${peso(d.gmv)} order value`} /><Stat label="POS sales" value={peso(d.pos_sales)} /><Stat label="Active subscriptions" value={d.active_subscriptions} /><Stat label="Subscription revenue" value={peso(d.subscription_revenue)} /></div>
    <div className="mt-4 grid gap-4 lg:grid-cols-2"><Card><CardHeader><CardTitle>Merchants by status</CardTitle></CardHeader><CardContent><Chart label="Merchants by status" option={{ tooltip: {}, series: [{ type: "pie", radius: ["40%", "70%"], data: Object.entries(d.merchants_by_status).map(([k, v]) => ({ name: titleCase(k), value: v })) }] }} /></CardContent></Card>
      <Card><CardHeader><CardTitle>Recent activity</CardTitle></CardHeader><CardContent><ul className="divide-y text-sm">{d.recent_audit.map((a: any, i: number) => <li key={i} className="flex justify-between gap-2 py-2"><span>{a.action}<span className="block text-xs text-muted-foreground">{a.actor_role}</span></span><span className="text-xs text-muted-foreground">{dateTime(a.at)}</span></li>)}</ul></CardContent></Card></div></>);
}

export function Merchants() {
  const qc = useQueryClient();
  const [pw, setPw] = React.useState<{ url: string; name: string } | null>(null); const [act, setAct] = React.useState<{ id: string; action: string; name: string } | null>(null); const [reason, setReason] = React.useState("");
  const m = useMutation({ mutationFn: ({ id, action, reason }: any) => post(`/admin/tenants/${id}/${action}`, { reason }), onSuccess: () => { toast.success("Updated"); setAct(null); setReason(""); void qc.invalidateQueries(); }, onError: (e: Error) => toast.error(e.message) });
  const next: Record<string, string[]> = { pending: ["approve", "reject"], active: ["suspend", "deactivate"], suspended: ["reactivate", "deactivate"], deactivated: ["reactivate"], rejected: [] };
  return (<>
    <ListPage title="Merchants" description="Approve registrations and manage participating businesses." endpoint="/admin/tenants" queryKey="/admin/tenants" search="Name or store link" filters={[{ name: "status", label: "Status", type: "select", options: ["pending", "active", "suspended", "deactivated", "rejected"].map((s) => [s, s] as [string, string]) }]}
      columns={[{ key: "name", label: "Business", render: (r) => <div><span className="font-medium">{r.name}</span><div className="text-xs text-muted-foreground">/s/{r.slug}</div></div> }, { key: "owner", label: "Owner", render: (r) => <div>{r.owner_name}<div className="text-xs text-muted-foreground">{r.owner_email}</div></div> }, { key: "plan", label: "Plan", render: (r) => r.plan ?? "—" }, { key: "status", label: "Status", render: (r) => <div><Badge>{r.status}</Badge>{r.status_reason && <div className="text-xs text-muted-foreground">{r.status_reason}</div>}</div> }, { key: "created_at", label: "Registered", render: (r) => dateOnly(r.created_at) }]}
      rowActions={(r) => <><Button size="sm" variant="ghost" onClick={() => setPw({ url: `/admin/tenants/${r.id}/reset-owner-password`, name: r.owner_name })}>Reset owner password</Button>{(next[r.status] ?? []).map((a) => <Button key={a} size="sm" variant={["reject", "suspend", "deactivate"].includes(a) ? "outline" : "default"} onClick={() => ["approve", "reactivate"].includes(a) ? m.mutate({ id: r.id, action: a }) : setAct({ id: r.id, action: a, name: r.name })}>{titleCase(a)}</Button>)}</>} />
    <Dialog open={!!pw} onOpenChange={(o) => !o && setPw(null)}><DialogContent title={`Reset password for ${pw?.name ?? ""}`} description="There is no email service, so set a temporary password and give it to the owner securely. Their sessions are logged out and the action is audited.">{pw && <RecordForm submitLabel="Reset password" fields={[{ name: "password", label: "Temporary password", type: "text", required: true }]} onSubmit={async (p) => { await post(pw.url, p); toast.success("Password reset"); setPw(null); }} />}</DialogContent></Dialog>
    <Dialog open={!!act} onOpenChange={(o) => !o && setAct(null)}><DialogContent title={`${titleCase(act?.action ?? "")} ${act?.name ?? ""}`} description="A reason is required and is shown to the business owner and recorded in the audit trail."><div className="space-y-3"><Field label="Reason" htmlFor="rs"><Input id="rs" value={reason} onChange={(e) => setReason(e.target.value)} /></Field><div className="flex justify-end"><Button variant="destructive" disabled={!reason.trim()} onClick={() => act && m.mutate({ ...act, reason })}>{titleCase(act?.action ?? "")}</Button></div></div></DialogContent></Dialog>
  </>);
}

function ResetSupplier({ id, name }: { id: string; name: string }) {
  const [open, setOpen] = React.useState(false);
  return <><Button size="sm" variant="ghost" onClick={() => setOpen(true)}>Reset password</Button><Dialog open={open} onOpenChange={setOpen}><DialogContent title={`Reset password for ${name}`} description="Set a temporary password and share it securely. Their sessions are logged out."><RecordForm submitLabel="Reset password" fields={[{ name: "password", label: "Temporary password", type: "text", required: true }]} onSubmit={async (p) => { await post(`/admin/suppliers/${id}/reset-password`, p); toast.success("Password reset"); setOpen(false); }} /></DialogContent></Dialog></>;
}

export function AdminSuppliers() {
  const qc = useQueryClient();
  const run = async (id: string, action: string) => { try { await post(`/admin/suppliers/${id}/${action}`, {}); toast.success("Updated"); void qc.invalidateQueries(); } catch (e) { toast.error((e as Error).message); } };
  return <ListPage title="Suppliers" description="Registered supplier accounts and the merchants using them." endpoint="/admin/suppliers" queryKey="/admin/suppliers" search="Name or email" filters={[{ name: "status", label: "Status", type: "select", options: ["pending", "active", "suspended"].map((s) => [s, s] as [string, string]) }]}
    columns={[{ key: "name", label: "Supplier", render: (r) => <div><span className="font-medium">{r.name}</span><div className="text-xs text-muted-foreground">{r.supplier_type} · {r.kind}</div></div> }, { key: "email", label: "Contact", render: (r) => `${r.email ?? ""} ${r.phone ?? ""}` }, { key: "registered", label: "Account", render: (r) => <Badge tone={r.registered ? "blue" : "gray"}>{r.registered ? "registered" : "merchant-managed"}</Badge> }, { key: "products", label: "Products", align: "right" }, { key: "merchants", label: "Merchants", align: "right" }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }]}
    rowActions={(r) => r.registered ? <><ResetSupplier id={r.id} name={r.name} />{r.status === "pending" && <Button size="sm" onClick={() => run(r.id, "approve")}>Approve</Button>}{r.status === "active" && <Button size="sm" variant="outline" onClick={() => run(r.id, "suspend")}>Suspend</Button>}{r.status === "suspended" && <Button size="sm" onClick={() => run(r.id, "reactivate")}>Reactivate</Button>}</> : null} />;
}

export function Subscriptions() {
  const qc = useQueryClient();
  const [open, setOpen] = React.useState(false);
  const tenants = useQuery({ queryKey: ["a-tenants-lk"], queryFn: () => get<any>("/admin/tenants?per_page=200&status=active"), enabled: open });
  const plans = useQuery({ queryKey: ["a-plans-lk"], queryFn: () => get<any>("/a/r/plans?per_page=100&active=true"), enabled: open });
  return (<div className="space-y-8">
    <ListPage title="Subscriptions" description="Subscription payments recorded for merchants (test mode)." endpoint="/admin/subscriptions" queryKey="/admin/subscriptions" search={false} headerActions={<Button onClick={() => setOpen(true)}>Record subscription</Button>}
      columns={[{ key: "tenant", label: "Merchant" }, { key: "plan", label: "Plan" }, { key: "period", label: "Period", render: (r) => `${dateOnly(r.period_start)} – ${dateOnly(r.period_end)}` }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }, { key: "payment_method", label: "Method", render: (r) => r.payment_method ?? "—" }, { key: "amount", label: "Amount", align: "right", render: (r) => peso(r.amount) }]}
      rowActions={(r) => r.status === "active" ? <Button size="sm" variant="outline" onClick={async () => { if (!window.confirm("Cancel this subscription?")) return; try { await post(`/admin/subscriptions/${r.id}/cancel`, {}); void qc.invalidateQueries(); } catch (e) { toast.error((e as Error).message); } }}>Cancel</Button> : null} />
    <ResourcePage title="Subscription plans" description="Plans merchants can subscribe to." scope="a" name="plans" singular="plan" noDelete
      fields={[{ name: "name", label: "Plan name", type: "text", required: true }, { name: "price", label: "Price", type: "number", required: true }, { name: "billing_interval", label: "Billing", type: "select", required: true, defaultValue: "monthly", options: [["monthly", "Monthly"], ["yearly", "Yearly"]] }, { name: "max_products", label: "Max products", type: "number" }, { name: "max_staff", label: "Max staff", type: "number" }, { name: "description", label: "Description", type: "text" }, { name: "active", label: "Active", type: "checkbox", defaultValue: true }]}
      columns={[{ key: "name", label: "Plan" }, { key: "price", label: "Price", align: "right", render: (r) => `${peso(r.price)} / ${r.billing_interval}` }, { key: "max_products", label: "Products", render: (r) => r.max_products ?? "∞" }, { key: "active", label: "Status", render: (r) => <Badge>{r.active ? "active" : "retired"}</Badge> }]} />
    <Dialog open={open} onOpenChange={setOpen}><DialogContent title="Record subscription" description="Records a payment in test mode and sets the merchant's plan.">{open && <RecordForm submitLabel="Record" fields={[{ name: "tenant_id", label: "Merchant", type: "select", required: true, options: (tenants.data?.data ?? []).map((t: any) => [t.id, t.name] as [string, string]) }, { name: "plan_id", label: "Plan", type: "select", required: true, options: (plans.data?.data ?? []).map((p: any) => [p.id, `${p.name} (${peso(p.price)})`] as [string, string]) }, { name: "periods", label: "Billing periods", type: "number", defaultValue: 1 }, { name: "payment_method", label: "Payment method", type: "text" }, { name: "reference", label: "Reference", type: "text" }]} onSubmit={async (p) => { await post("/admin/subscriptions", { ...p, periods: num(p.periods) || 1 }); toast.success("Subscription recorded"); setOpen(false); void qc.invalidateQueries(); }} />}</DialogContent></Dialog>
  </div>);
}

export function Transactions() {
  const [type, setType] = React.useState("orders");
  return (<><PageHeader title="Transactions" description="Orders, payments and POS sales across all businesses (read-only; every view is audited)." actions={<Select aria-label="Transaction type" className="w-40" value={type} onChange={(e) => setType(e.target.value)}><option value="orders">Orders</option><option value="payments">Payments</option><option value="pos">POS sales</option></Select>} />
    <ListPage embedded title="Transactions" endpoint="/admin/transactions" queryKey="/admin/transactions" search={false} fixed={{ type }} filters={[{ name: "from", label: "From", type: "date" }, { name: "to", label: "To", type: "date" }]}
      columns={[{ key: "at", label: "When", render: (r) => dateTime(r.at) }, { key: "merchant", label: "Merchant" }, { key: "reference", label: "Reference" }, { key: "method", label: "Method", render: (r) => <span className="uppercase">{r.method}{r.test_mode ? " (test)" : ""}</span> }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }, { key: "amount", label: "Amount", align: "right", render: (r) => peso(r.amount) }]} /></>);
}

export function Marketplace() {
  return <ListPage title="Marketplace" description="Active product listings across merchant stores (read-only)." endpoint="/admin/marketplace" queryKey="/admin/marketplace" search="Product or merchant"
    columns={[{ key: "image", label: "", render: (r) => r.image ? <img src={r.image} alt="" className="h-10 w-10 rounded object-cover" /> : null }, { key: "name", label: "Product", render: (r) => <span className="font-medium">{r.name}</span> }, { key: "merchant", label: "Merchant", render: (r) => <span>{r.merchant} <Badge>{r.merchant_status}</Badge></span> }, { key: "variants", label: "Variants", align: "right" }, { key: "price", label: "Price", align: "right", render: (r) => r.min_price === r.max_price ? peso(r.min_price) : `${peso(r.min_price)} – ${peso(r.max_price)}` }]} />;
}

export function AdminSettings() {
  const qc = useQueryClient();
  const q = useQuery({ queryKey: ["a-settings"], queryFn: () => get<any>("/admin/settings") });
  const [backup, setBackup] = React.useState(false);
  const bk = useQuery({ queryKey: ["a-backups"], queryFn: () => get<any>("/admin/backups") });
  if (q.isLoading) return <Spinner />;
  const s = q.data;
  const save = async (key: string, value: unknown) => { try { await put("/admin/settings", { key, value }); toast.success("Setting saved"); void qc.invalidateQueries({ queryKey: ["a-settings"] }); } catch (e) { toast.error((e as Error).message); } };
  const toggle = (key: string, list: string[], v: string) => save(key, list.includes(v) ? list.filter((x) => x !== v) : [...list, v]);
  return (<><PageHeader title="Platform settings" />
    <div className="grid gap-4 lg:grid-cols-2">
      <Card><CardHeader><CardTitle>Supported payment methods</CardTitle></CardHeader><CardContent className="space-y-2 text-sm"><p className="text-muted-foreground">Merchants can only offer methods enabled here.</p>{["cod", "gcash", "maya", "card", "bank_transfer"].map((m) => <label key={m} className="flex items-center gap-2"><input type="checkbox" checked={s.payment_methods.includes(m)} onChange={() => toggle("payment_methods", s.payment_methods, m)} />{titleCase(m)}</label>)}</CardContent></Card>
      <Card><CardHeader><CardTitle>Supported shipping options</CardTitle></CardHeader><CardContent className="space-y-2 text-sm">{["standard", "express", "same_day", "local", "pickup", "custom"].map((m) => <label key={m} className="flex items-center gap-2"><input type="checkbox" checked={s.shipping_kinds.includes(m)} onChange={() => toggle("shipping_kinds", s.shipping_kinds, m)} />{titleCase(m)}</label>)}</CardContent></Card>
      <Card><CardHeader><CardTitle>Supplier registration</CardTitle></CardHeader><CardContent className="text-sm"><label className="flex items-center gap-2"><input type="checkbox" checked={!!s.require_supplier_approval} onChange={(e) => save("require_supplier_approval", e.target.checked)} />Require administrator approval for new suppliers</label></CardContent></Card>
      <Card><CardHeader><CardTitle>Platform notice</CardTitle></CardHeader><CardContent><RecordForm row={{ maintenance_notice: s.maintenance_notice }} fields={[{ name: "maintenance_notice", label: "Notice shown to users", type: "text" }]} onSubmit={async (p) => save("maintenance_notice", String(p.maintenance_notice ?? ""))} /></CardContent></Card>
    </div>
    <Card className="mt-4"><CardHeader><CardTitle>Database backups</CardTitle></CardHeader><CardContent className="space-y-3 text-sm"><p className="text-muted-foreground">{bk.data?.restore_note}</p><Button loading={backup} onClick={async () => { setBackup(true); try { await post("/admin/backups", {}); toast.success("Backup created"); void qc.invalidateQueries({ queryKey: ["a-backups"] }); } catch (e) { toast.error((e as Error).message); } finally { setBackup(false); } }}>Create backup now</Button>
      <ul className="divide-y">{(bk.data?.data ?? []).map((b: any) => <li key={b.id} className="flex justify-between py-2"><span>{b.filename}</span><span className="text-muted-foreground">{(num(b.size_bytes) / 1024).toFixed(0)} KB · {dateTime(b.created_at)}</span></li>)}</ul></CardContent></Card></>);
}

export function PlatformReport() {
  const [from, setFrom] = React.useState(""); const [to, setTo] = React.useState("");
  const q = useQuery({ queryKey: ["a-report", from, to], queryFn: () => get<any>("/admin/reports/platform" + qs({ from, to })) });
  return (<><PageHeader title="Platform reports" description="Activity and performance by merchant." actions={<Button variant="outline" onClick={() => download("/admin/reports/platform" + qs({ from, to, format: "csv" }), "platform-report.csv").catch((e) => toast.error(e.message))}>Export CSV</Button>} />
    <Card className="mb-4"><CardContent className="flex flex-wrap gap-3 p-4"><div><label className="mb-1 block text-xs font-medium" htmlFor="pf">From</label><Input id="pf" type="date" value={from} onChange={(e) => setFrom(e.target.value)} /></div><div><label className="mb-1 block text-xs font-medium" htmlFor="pt">To</label><Input id="pt" type="date" value={to} onChange={(e) => setTo(e.target.value)} /></div></CardContent></Card>
    {q.isLoading ? <Spinner /> : <><div className="mb-4 grid grid-cols-2 gap-3"><Stat label="Merchants" value={q.data.summary.merchants} /><Stat label="Total sales" value={peso(q.data.summary.total_sales)} /></div>
      <Card><CardContent className="overflow-x-auto p-0"><table className="w-full min-w-[640px] text-sm"><thead className="border-b bg-muted/50 text-left text-xs uppercase text-muted-foreground"><tr><th className="p-3">Merchant</th><th>Status</th><th>Plan</th><th className="text-right">Orders</th><th className="text-right">Online sales</th><th className="text-right">POS</th><th className="p-3 text-right">Subscription</th></tr></thead><tbody className="divide-y">{q.data.rows.map((r: any) => <tr key={r.merchant}><td className="p-3">{r.merchant}</td><td><Badge>{r.status}</Badge></td><td>{r.plan ?? "—"}</td><td className="text-right">{r.orders}</td><td className="text-right">{peso(r.order_sales)}</td><td className="text-right">{peso(r.pos_sales)}</td><td className="p-3 text-right">{peso(r.subscription_paid)}</td></tr>)}</tbody></table></CardContent></Card></>}</>);
}
