import * as React from "react";
import { Link, NavLink, Outlet, useNavigate, useParams, useSearchParams } from "react-router-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LogOut, Store } from "lucide-react";
import { get, post, put as _put } from "@/lib/api";
import { useAuth } from "@/store/auth";
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, ConfirmButton, Dialog, DialogContent, EmptyState, ErrorBox, Field, Input, PageHeader, Spinner, Textarea } from "@/components/ui";
import { ListPage } from "@/components/ListPage";
import { RecordForm, ResourcePage } from "@/components/ResourcePage";
import { toast } from "@/store/toast";
import { dateTime, num, peso, titleCase } from "@/lib/utils";
void _put;

export function AccountLayout() {
  const me = useAuth((s) => s.me); const setMe = useAuth((s) => s.setMe); const navigate = useNavigate(); const qc = useQueryClient();
  const links = [["orders", "My orders"], ["addresses", "Addresses"], ["support", "Messages"], ["profile", "Profile"], ["notifications", "Notifications"]];
  return (
    <div className="min-h-screen">
      <header className="border-b bg-card"><div className="container flex h-14 items-center justify-between"><Link to="/" className="flex items-center gap-2 font-semibold"><Store className="h-5 w-5 text-primary" />TindaHUB</Link><div className="flex items-center gap-3 text-sm"><span className="hidden sm:inline">{me?.user.full_name}</span><Button variant="outline" size="sm" onClick={async () => { await post("/auth/logout").catch(() => null); setMe(null); qc.clear(); navigate("/login"); }}><LogOut className="h-4 w-4" />Log out</Button></div></div>
        <nav aria-label="Account" className="container flex gap-1 overflow-x-auto pb-2">{links.map(([to, l]) => <NavLink key={to} to={`/account/${to}`} className={({ isActive }) => `whitespace-nowrap rounded-md px-3 py-1.5 text-sm font-medium ${isActive ? "bg-accent text-accent-foreground" : "text-muted-foreground hover:bg-muted"}`}>{l}</NavLink>)}</nav></header>
      <main className="container py-6"><Outlet /></main>
    </div>
  );
}

export function MyOrders() {
  const navigate = useNavigate();
  return <ListPage title="My orders" description="Orders from every store you have shopped at." endpoint="/me/orders" search={false} onRowClick={(r) => navigate(`/account/orders/${r.id}`)} emptyHint="When you place an order it will show up here."
    columns={[{ key: "order_no", label: "Order", render: (r) => <span className="font-medium">{r.order_no}</span> }, { key: "store", label: "Store", render: (r) => <Link className="text-primary underline" to={`/s/${r.store_slug}`} onClick={(e) => e.stopPropagation()}>{r.store}</Link> }, { key: "placed_at", label: "Placed", render: (r) => dateTime(r.placed_at) }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }, { key: "payment_status", label: "Payment", render: (r) => <Badge>{r.payment_status}</Badge> }, { key: "grand_total", label: "Total", align: "right", render: (r) => peso(r.grand_total) }]} />;
}

const STEPS = ["pending", "confirmed", "processing", "shipped", "delivered", "completed"];

export function MyOrder() {
  const { id = "" } = useParams(); const [params] = useSearchParams(); const navigate = useNavigate(); const qc = useQueryClient();
  const q = useQuery({ queryKey: ["my-order", id], queryFn: () => get<any>(`/me/orders/${id}`) });
  const [ret, setRet] = React.useState(false); const [reason, setReason] = React.useState(""); const [qty, setQty] = React.useState<Record<string, string>>({}); const [ref, setRef] = React.useState("");
  if (q.isLoading) return <Spinner />;
  if (q.isError) return <ErrorBox error={q.error} />;
  const o = q.data; const idx = STEPS.indexOf(o.status === "partially_shipped" ? "processing" : o.status);
  const refresh = () => void qc.invalidateQueries({ queryKey: ["my-order", id] });
  const pay = o.payments.find((p: any) => ["pending", "failed"].includes(p.status));
  return (
    <>
      <PageHeader title={`Order ${o.order_no}`} description={`${o.store} · placed ${dateTime(o.placed_at)}`} actions={<Button variant="outline" onClick={() => navigate("/account/orders")}>All orders</Button>} />
      {params.get("placed") && <p role="status" className="mb-4 rounded-md bg-emerald-50 p-3 text-sm text-emerald-900 dark:bg-emerald-900/30 dark:text-emerald-100">Thank you! Your order was placed.</p>}
      {params.get("paid") && <p role="status" className="mb-4 rounded-md bg-emerald-50 p-3 text-sm text-emerald-900 dark:bg-emerald-900/30 dark:text-emerald-100">Test payment successful.</p>}
      {params.get("failed") && <p role="alert" className="mb-4 rounded-md bg-red-50 p-3 text-sm text-red-900 dark:bg-red-900/30 dark:text-red-100">The test payment failed. You can try again below.</p>}
      <Card className="mb-4"><CardContent className="p-5">
        {["cancelled", "returned"].includes(o.status) ? <p><Badge>{o.status}</Badge></p> : <ol className="flex items-center justify-between gap-1 text-xs sm:text-sm" aria-label="Order progress">{STEPS.map((s, i) => <li key={s} className="flex flex-1 flex-col items-center gap-1 text-center"><span className={`flex h-7 w-7 items-center justify-center rounded-full text-xs font-semibold ${i <= idx ? "bg-primary text-primary-foreground" : "bg-muted text-muted-foreground"}`} aria-current={i === idx ? "step" : undefined}>{i + 1}</span><span className={i <= idx ? "font-medium" : "text-muted-foreground"}>{titleCase(s)}</span></li>)}</ol>}
        {o.status === "partially_shipped" && <p className="mt-3 text-sm text-muted-foreground">Part of your order has shipped. The rest is being prepared.</p>}
      </CardContent></Card>
      <div className="grid gap-4 lg:grid-cols-3">
        <Card className="lg:col-span-2"><CardHeader><CardTitle>Items</CardTitle></CardHeader><CardContent><ul className="divide-y text-sm">{o.items.map((i: any) => <li key={i.id} className="flex justify-between gap-2 py-2"><span>{i.name}<span className="block text-xs text-muted-foreground">{i.variant} · qty {i.qty}</span></span><span>{peso(i.line_total)}</span></li>)}</ul>
          <dl className="ml-auto mt-3 max-w-xs space-y-1 text-sm"><div className="flex justify-between"><dt>Subtotal</dt><dd>{peso(o.subtotal)}</dd></div>{num(o.discount_total) > 0 && <div className="flex justify-between"><dt>Discount</dt><dd>-{peso(o.discount_total)}</dd></div>}<div className="flex justify-between"><dt>Shipping</dt><dd>{peso(o.shipping_fee)}</dd></div><div className="flex justify-between border-t pt-1 font-semibold"><dt>Total</dt><dd>{peso(o.grand_total)}</dd></div></dl></CardContent></Card>
        <div className="min-w-0 space-y-4">
          <Card><CardHeader><CardTitle>Delivery</CardTitle></CardHeader><CardContent className="text-sm"><p className="font-medium">{o.ship_name} · {o.ship_phone}</p><p className="text-muted-foreground">{[o.ship_address?.line1, o.ship_address?.city, o.ship_address?.province].filter(Boolean).join(", ")}</p><p className="mt-1 text-muted-foreground">{o.shipping_option}</p></CardContent></Card>
          <Card><CardHeader><CardTitle>Payment</CardTitle></CardHeader><CardContent className="space-y-2 text-sm"><div className="flex items-center justify-between"><span className="uppercase">{o.payment_method}</span><Badge>{o.payment_status}</Badge></div>
            {o.status === "pending" && pay && ["gcash", "maya", "card"].includes(o.payment_method) && <Button asChild className="w-full"><Link to={`/s/${o.store_slug}/pay/${o.id}`}>{o.payment_status === "failed" ? "Try payment again" : "Pay now (test mode)"}</Link></Button>}
            {o.status === "pending" && o.payment_method === "bank_transfer" && <div className="space-y-2"><Field label="Transfer reference" htmlFor="tr"><Input id="tr" value={ref} onChange={(e) => setRef(e.target.value)} /></Field><Button variant="outline" size="sm" onClick={async () => { try { await post(`/me/orders/${id}/transfer-reference`, { reference: ref }); toast.success("Reference sent to the store"); } catch (e) { toast.error((e as Error).message); } }}>Send reference</Button></div>}
            {o.status === "pending" && <ConfirmButton title="Cancel this order?" description="You can only cancel before the store confirms your order." confirmLabel="Cancel order" onConfirm={async () => { try { await post(`/me/orders/${id}/cancel`, {}); toast.success("Order cancelled"); refresh(); } catch (e) { toast.error((e as Error).message); } }}>Cancel order</ConfirmButton>}
            {["delivered", "completed"].includes(o.status) && <Button variant="outline" size="sm" onClick={() => setRet(true)}>Request a return</Button>}</CardContent></Card>
        </div>
      </div>
      <Card className="mt-4"><CardHeader><CardTitle>Tracking</CardTitle></CardHeader><CardContent className="space-y-3 text-sm">
        {o.shipments.length === 0 ? <p className="text-muted-foreground">Not shipped yet. Tracking details appear here when the seller ships your order. Updates are entered by the seller or supplier, not pulled live from the courier.</p> : o.shipments.map((s: any) => <div key={s.shipment_no} className="rounded-md border p-3"><div className="flex items-center justify-between"><span className="font-medium">{s.carrier ?? "Courier"} · {s.tracking_no ?? "tracking number pending"}</span><Badge>{s.status}</Badge></div><ol className="mt-2 space-y-1 border-l pl-3 text-xs text-muted-foreground">{s.events.map((e: any, i: number) => <li key={i}>{dateTime(e.at)} — {titleCase(e.status)}{e.note ? `: ${e.note}` : ""}</li>)}</ol></div>)}</CardContent></Card>
      <Dialog open={ret} onOpenChange={setRet}><DialogContent title="Request a return" description="The store will review your request.">
        <div className="space-y-3">{o.items.filter((i: any) => num(i.shipped_qty) > 0).map((i: any) => <div key={i.id} className="flex items-center justify-between gap-2 text-sm"><span>{i.name} <span className="text-muted-foreground">({i.shipped_qty} delivered)</span></span><Input aria-label={`Quantity to return for ${i.name}`} className="w-20" type="number" min={0} max={i.shipped_qty} value={qty[i.id] ?? ""} onChange={(e) => setQty({ ...qty, [i.id]: e.target.value })} /></div>)}
          <Field label="Reason" htmlFor="rr"><Textarea id="rr" value={reason} onChange={(e) => setReason(e.target.value)} /></Field>
          <div className="flex justify-end"><Button onClick={async () => { try { await post(`/me/orders/${id}/return-request`, { reason, items: Object.entries(qty).filter(([, v]) => num(v) > 0).map(([order_item_id, v]) => ({ order_item_id, qty: num(v) })) }); toast.success("Return requested"); setRet(false); refresh(); } catch (e) { toast.error((e as Error).message); } }}>Submit request</Button></div></div></DialogContent></Dialog>
    </>
  );
}

export function Addresses() {
  return <ResourcePage title="Delivery addresses" description="Saved addresses make checkout faster." scope="c" name="addresses" singular="address"
    fields={[{ name: "label", label: "Label", type: "text", defaultValue: "Home" }, { name: "recipient", label: "Recipient", type: "text", required: true }, { name: "phone", label: "Phone", type: "text", required: true }, { name: "line1", label: "Street address", type: "text", required: true }, { name: "line2", label: "Barangay / unit (optional)", type: "text" }, { name: "city", label: "City", type: "text", required: true }, { name: "province", label: "Province", type: "text", required: true }, { name: "postal_code", label: "Postal code", type: "text" }]}
    columns={[{ key: "label", label: "Label" }, { key: "recipient", label: "Recipient", render: (r) => `${r.recipient} · ${r.phone}` }, { key: "line1", label: "Address", render: (r) => [r.line1, r.line2, r.city, r.province].filter(Boolean).join(", ") }]} />;
}

export function Support() {
  const qc = useQueryClient(); const [open, setOpen] = React.useState<string | null>(null); const [reply, setReply] = React.useState(""); const [newMsg, setNewMsg] = React.useState(false);
  const list = useQuery({ queryKey: ["my-threads"], queryFn: () => get<any>("/me/support") });
  const t = useQuery({ queryKey: ["my-thread", open], queryFn: () => get<any>(`/me/support/${open}`), enabled: !!open });
  const orders = useQuery({ queryKey: ["my-orders-lk"], queryFn: () => get<any>("/me/orders?per_page=50"), enabled: newMsg });
  return (<>
    <PageHeader title="Messages" description="Questions you sent to stores." actions={<Button onClick={() => setNewMsg(true)}>New message</Button>} />
    <Card>{list.isLoading ? <Spinner /> : list.data.data.length === 0 ? <EmptyState title="No messages yet" hint="Message a store from one of your orders." /> : <ul className="divide-y text-sm">{list.data.data.map((m: any) => <li key={m.id}><button className="flex w-full items-center justify-between gap-2 p-4 text-left hover:bg-muted/40" onClick={() => setOpen(m.id)}><span><span className="font-medium">{m.subject}</span><span className="block text-xs text-muted-foreground">{m.store} · {dateTime(m.updated_at)}</span></span><Badge>{m.status}</Badge></button></li>)}</ul>}</Card>
    <Dialog open={!!open} onOpenChange={(o) => !o && setOpen(null)}><DialogContent title={t.data?.subject ?? "Conversation"} wide>{t.isLoading ? <Spinner /> : t.data && <div className="space-y-3"><ul className="max-h-72 space-y-2 overflow-y-auto">{t.data.messages.map((m: any, i: number) => <li key={i} className={`max-w-[85%] rounded-lg p-3 text-sm ${m.from === "customer" ? "ml-auto bg-accent" : "bg-muted"}`}>{m.body}<span className="mt-1 block text-xs text-muted-foreground">{m.from === "customer" ? "You" : "Store"} · {dateTime(m.at)}</span></li>)}</ul><Textarea aria-label="Reply" value={reply} onChange={(e) => setReply(e.target.value)} /><div className="flex justify-end"><Button disabled={!reply.trim()} onClick={async () => { try { await post(`/me/support/${open}/messages`, { body: reply }); setReply(""); void qc.invalidateQueries({ queryKey: ["my-thread", open] }); } catch (e) { toast.error((e as Error).message); } }}>Send</Button></div></div>}</DialogContent></Dialog>
    <Dialog open={newMsg} onOpenChange={setNewMsg}><DialogContent title="Message a store" description="Pick one of your orders so we know which store to send this to.">
      <RecordForm submitLabel="Send message" fields={[{ name: "order_id", label: "Order", type: "select", required: true, options: (orders.data?.data ?? []).map((o: any) => [o.id, `${o.order_no} — ${o.store}`] as [string, string]) }, { name: "subject", label: "Subject", type: "text", required: true }, { name: "body", label: "Message", type: "textarea", required: true }]}
        onSubmit={async (p) => { const o = orders.data.data.find((x: any) => x.id === p.order_id); await post(`/store/${o.store_slug}/support`, p); toast.success("Message sent"); setNewMsg(false); void qc.invalidateQueries({ queryKey: ["my-threads"] }); }} /></DialogContent></Dialog></>);
}

export function Profile() {
  const q = useQuery({ queryKey: ["profile"], queryFn: () => get<any>("/me/profile") });
  const qc = useQueryClient();
  const setMe = useAuth((s) => s.setMe); const me = useAuth((s) => s.me);
  if (q.isLoading) return <Spinner />;
  return (<><PageHeader title="Profile" /><Card><CardContent className="p-5"><RecordForm row={q.data} fields={[{ name: "full_name", label: "Full name", type: "text", required: true }, { name: "phone", label: "Phone", type: "text" }]} onSubmit={async (p) => { await _put("/me/profile", p); toast.success("Profile saved"); if (me) setMe({ ...me, user: { ...me.user, full_name: String(p.full_name ?? me.user.full_name) } }); void qc.invalidateQueries({ queryKey: ["profile"] }); }} /><p className="mt-4 text-sm text-muted-foreground">Email: {q.data.email}. <Link className="underline" to="/security">Password, sessions and two-factor authentication</Link></p></CardContent></Card></>);
}
