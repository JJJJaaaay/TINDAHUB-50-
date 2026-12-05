import * as React from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { get, post, ApiError } from "@/lib/api";
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, ConfirmButton, Dialog, DialogContent, ErrorBox, Field, Input, PageHeader, Select, Spinner, Textarea } from "@/components/ui";
import { ListPage } from "@/components/ListPage";
import { toast } from "@/store/toast";
import { useAuth } from "@/store/auth";
import { dateTime, num, peso, titleCase } from "@/lib/utils";

const STATUSES = ["pending", "confirmed", "processing", "partially_shipped", "shipped", "delivered", "completed", "cancelled", "returned"];
const PAY = ["unpaid", "cod_pending", "pending", "paid", "failed", "partially_refunded", "refunded"];

export function OrdersList() {
  const navigate = useNavigate();
  return (
    <ListPage title="Orders" description="Search and filter customer orders by status, date, customer, and payment." endpoint="/m/orders" search="Order no., customer name or email" onRowClick={(r) => navigate(`/app/orders/${r.id}`)}
      filters={[
        { name: "status", label: "Status", type: "select", options: STATUSES.map((s) => [s, titleCase(s)]) },
        { name: "payment_status", label: "Payment", type: "select", options: PAY.map((s) => [s, titleCase(s)]) },
        { name: "payment_method", label: "Method", type: "select", options: [["cod", "COD"], ["gcash", "GCash"], ["maya", "Maya"], ["card", "Card"], ["bank_transfer", "Bank transfer"]] },
        { name: "from", label: "From", type: "date" }, { name: "to", label: "To", type: "date" },
      ]}
      headerActions={<Button asChild variant="outline"><Link to="/app/orders/new">New manual order</Link></Button>}
      columns={[
        { key: "order_no", label: "Order", render: (r) => <span className="font-medium">{r.order_no}</span> },
        { key: "customer_name", label: "Customer", render: (r) => <div><div>{r.customer_name}</div><div className="text-xs text-muted-foreground">{r.customer_email}</div></div> },
        { key: "placed_at", label: "Placed", render: (r) => dateTime(r.placed_at) },
        { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> },
        { key: "payment_status", label: "Payment", render: (r) => <div className="flex flex-col gap-1"><Badge>{r.payment_status}</Badge><span className="text-xs uppercase text-muted-foreground">{r.payment_method}</span></div> },
        { key: "grand_total", label: "Total", align: "right", render: (r) => peso(r.grand_total) },
      ]} />
  );
}

function useAct(id: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (fn: () => Promise<unknown>) => fn(),
    onSuccess: () => { void qc.invalidateQueries({ queryKey: ["order", id] }); },
    onError: (e: ApiError) => toast.error(e.message),
  });
}

function ShipDialog({ onSubmit }: { onSubmit: (carrier: string, tracking: string) => Promise<void> }) {
  const [open, setOpen] = React.useState(false);
  const [carrier, setCarrier] = React.useState(""); const [tracking, setTracking] = React.useState("");
  return (
    <>
      <Button onClick={() => setOpen(true)}>Mark shipped</Button>
      <Dialog open={open} onOpenChange={setOpen}><DialogContent title="Mark as shipped" description="Add the courier and tracking number so the customer can follow the delivery. Tracking is entered manually.">
        <div className="space-y-3">
          <Field label="Courier" htmlFor="carrier"><Input id="carrier" value={carrier} onChange={(e) => setCarrier(e.target.value)} /></Field>
          <Field label="Tracking number" htmlFor="tn"><Input id="tn" value={tracking} onChange={(e) => setTracking(e.target.value)} /></Field>
          <div className="flex justify-end"><Button onClick={async () => { await onSubmit(carrier, tracking); setOpen(false); }}>Ship</Button></div>
        </div>
      </DialogContent></Dialog>
    </>
  );
}

function RefundDialog({ order, onDone }: { order: any; onDone: () => void }) {
  const [open, setOpen] = React.useState(false);
  const [amount, setAmount] = React.useState(""); const [reason, setReason] = React.useState(""); const [err, setErr] = React.useState("");
  return (
    <>
      <Button variant="outline" size="sm" onClick={() => setOpen(true)}>Create refund</Button>
      <Dialog open={open} onOpenChange={setOpen}><DialogContent title="Create refund" description={`Order total ${peso(order.grand_total)}. A refund must be approved before it is recorded.`}>
        <div className="space-y-3">
          <Field label="Amount" htmlFor="ra"><Input id="ra" type="number" step="0.01" value={amount} onChange={(e) => setAmount(e.target.value)} /></Field>
          <Field label="Reason" htmlFor="rr"><Textarea id="rr" value={reason} onChange={(e) => setReason(e.target.value)} /></Field>
          {err && <p role="alert" className="text-sm text-destructive">{err}</p>}
          <div className="flex justify-end"><Button onClick={async () => { try { await post(`/m/orders/${order.id}/refunds`, { amount, reason }); toast.success("Refund created. Process it under Refunds & Returns."); setOpen(false); onDone(); } catch (e) { setErr((e as Error).message); } }}>Create</Button></div>
        </div>
      </DialogContent></Dialog>
    </>
  );
}

function ReturnDialog({ order, onDone }: { order: any; onDone: () => void }) {
  const [open, setOpen] = React.useState(false);
  const [qty, setQty] = React.useState<Record<string, string>>({}); const [reason, setReason] = React.useState(""); const [restock, setRestock] = React.useState(false); const [err, setErr] = React.useState("");
  return (
    <>
      <Button variant="outline" size="sm" onClick={() => setOpen(true)}>Record return</Button>
      <Dialog open={open} onOpenChange={setOpen}><DialogContent title="Record returned items">
        <div className="space-y-3">
          {order.items.map((i: any) => (
            <div key={i.id} className="flex items-center justify-between gap-3 text-sm"><span>{i.product_name} / {i.variant_name} <span className="text-muted-foreground">(shipped {i.shipped_qty})</span></span>
              <Input aria-label={`Return quantity for ${i.product_name}`} className="w-20" type="number" min={0} max={i.shipped_qty} value={qty[i.id] ?? ""} onChange={(e) => setQty({ ...qty, [i.id]: e.target.value })} /></div>
          ))}
          <Field label="Reason" htmlFor="rt"><Textarea id="rt" value={reason} onChange={(e) => setReason(e.target.value)} /></Field>
          <label className="flex items-center gap-2 text-sm"><input type="checkbox" checked={restock} onChange={(e) => setRestock(e.target.checked)} />Put items back in stock when received (warehouse-managed items only)</label>
          {err && <p role="alert" className="text-sm text-destructive">{err}</p>}
          <div className="flex justify-end"><Button onClick={async () => {
            const items = Object.entries(qty).filter(([, v]) => num(v) > 0).map(([order_item_id, v]) => ({ order_item_id, qty: num(v) }));
            try { await post(`/m/orders/${order.id}/returns`, { reason, items, restock }); toast.success("Return recorded"); setOpen(false); onDone(); } catch (e) { setErr((e as Error).message); }
          }}>Save return</Button></div>
        </div>
      </DialogContent></Dialog>
    </>
  );
}

export function OrderDetail() {
  const { id = "" } = useParams();
  const navigate = useNavigate();
  const can = useAuth((s) => s.can);
  const qc = useQueryClient();
  const q = useQuery({ queryKey: ["order", id], queryFn: () => get<any>(`/m/orders/${id}`) });
  const act = useAct(id);
  if (q.isLoading) return <Spinner />;
  if (q.isError) return <ErrorBox error={q.error} retry={() => void q.refetch()} />;
  const o = q.data;
  const run = (fn: () => Promise<unknown>, msg: string) => act.mutate(async () => { await fn(); toast.success(msg); });
  const transition = (to: string, extra: object = {}) => post(`/m/orders/${id}/transition`, { to, ...extra });
  const refresh = () => void qc.invalidateQueries({ queryKey: ["order", id] });
  const remaining = o.items.some((i: any) => num(i.linked_qty) < num(i.qty) && num(i.shipped_qty) < num(i.qty));
  const s = o.status;
  return (
    <>
      <PageHeader title={`Order ${o.order_no}`} description={`Placed ${dateTime(o.placed_at)} · ${o.source}`} actions={<Button variant="outline" onClick={() => navigate("/app/orders")}>Back to orders</Button>} />
      <div className="mb-4 flex flex-wrap items-center gap-2">
        <Badge>{o.status}</Badge><Badge>{o.payment_status}</Badge><Badge tone="gray">{o.payment_method}</Badge>
        <div className="ml-auto flex flex-wrap gap-2">
          {s === "pending" && can("orders.edit") && <Button loading={act.isPending} onClick={() => run(() => transition("confirmed"), "Order confirmed")}>Confirm order</Button>}
          {(s === "confirmed" || s === "processing" || s === "partially_shipped") && can("purchasing.create") && remaining && <Button variant="secondary" onClick={() => run(() => post(`/m/orders/${id}/purchase-orders`, {}), "Sent to suppliers")}>Send to suppliers</Button>}
          {(s === "confirmed" || s === "processing" || s === "partially_shipped") && can("warehouse.create") && <Button variant="secondary" onClick={() => run(() => post("/m/wms/pick-lists", { order_id: id }), "Pick list created")}>Create pick list</Button>}
          {(s === "processing" || s === "partially_shipped") && can("orders.process") && <ShipDialog onSubmit={async (carrier, tracking_no) => { await act.mutateAsync(async () => { await transition("shipped", { carrier, tracking_no }); toast.success("Marked as shipped"); }); }} />}
          {s === "shipped" && can("orders.process") && <Button onClick={() => run(() => transition("delivered"), "Marked as delivered")}>Mark delivered</Button>}
          {s === "delivered" && can("orders.process") && <Button onClick={() => run(() => transition("completed"), "Order completed")}>Complete order</Button>}
          {["pending", "confirmed", "processing"].includes(s) && can("orders.edit") && <ConfirmButton title="Cancel this order?" description="Reserved stock is released. A paid order gets a pending refund." confirmLabel="Cancel order" onConfirm={() => run(() => transition("cancelled"), "Order cancelled")}>Cancel order</ConfirmButton>}
        </div>
      </div>
      <div className="grid gap-4 lg:grid-cols-3">
        <Card className="lg:col-span-2">
          <CardHeader><CardTitle>Items</CardTitle></CardHeader>
          <CardContent className="overflow-x-auto">
            <table className="w-full min-w-[520px] text-sm"><thead className="text-left text-xs uppercase text-muted-foreground"><tr><th className="py-2">Product</th><th>Qty</th><th>Shipped</th><th className="text-right">Price</th><th className="text-right">Cost</th><th className="text-right">Total</th></tr></thead>
              <tbody className="divide-y">{o.items.map((i: any) => <tr key={i.id}><td className="py-2">{i.product_name}<div className="text-xs text-muted-foreground">{i.variant_name} · {i.sku}</div></td><td>{i.qty}</td><td>{i.shipped_qty}</td><td className="text-right">{peso(i.unit_price)}</td><td className="text-right text-muted-foreground">{peso(i.unit_cost)}</td><td className="text-right">{peso(i.line_total)}</td></tr>)}</tbody>
            </table>
            <dl className="ml-auto mt-4 max-w-xs space-y-1 text-sm">
              <div className="flex justify-between"><dt>Subtotal</dt><dd>{peso(o.subtotal)}</dd></div>
              {num(o.discount_total) > 0 && <div className="flex justify-between"><dt>Discount {o.discount_code && `(${o.discount_code})`}</dt><dd>-{peso(o.discount_total)}</dd></div>}
              <div className="flex justify-between"><dt>Shipping ({o.shipping_option_name})</dt><dd>{peso(o.shipping_fee)}</dd></div>
              <div className="flex justify-between text-muted-foreground"><dt>Tax included/added</dt><dd>{peso(o.tax_total)}</dd></div>
              <div className="flex justify-between border-t pt-1 text-base font-semibold"><dt>Total</dt><dd>{peso(o.grand_total)}</dd></div>
            </dl>
          </CardContent>
        </Card>
        <div className="min-w-0 space-y-4">
          <Card><CardHeader><CardTitle>Customer & delivery</CardTitle></CardHeader><CardContent className="space-y-1 text-sm">
            <p className="font-medium">{o.customer?.name}</p><p className="text-muted-foreground">{o.customer?.email}</p>
            <p className="pt-2 font-medium">{o.ship_name} · {o.ship_phone}</p>
            <p className="text-muted-foreground">{[o.ship_address?.line1, o.ship_address?.line2, o.ship_address?.city, o.ship_address?.province, o.ship_address?.postal_code].filter(Boolean).join(", ")}</p>
            {o.notes && <p className="pt-2 italic">“{o.notes}”</p>}
          </CardContent></Card>
          <Card><CardHeader><CardTitle>Payments</CardTitle></CardHeader><CardContent className="space-y-2 text-sm">
            {o.payments.map((p: any) => (
              <div key={p.id} className="flex items-center justify-between gap-2"><div><div className="flex gap-2"><Badge>{p.status}</Badge><span className="uppercase text-muted-foreground">{p.method}</span></div><div className="text-xs text-muted-foreground">{peso(p.amount)}{p.provider_ref ? ` · ref ${p.provider_ref}` : ""}{p.provider === "sandbox" ? " · test mode" : ""}</div></div>
                {p.status === "pending" && p.provider === "manual" && can("payments.process") && <ConfirmButton variant="default" size="sm" title="Record payment received?" description={`${peso(p.amount)} via ${p.method}. This also records income.`} confirmLabel="Mark paid" onConfirm={() => run(() => post(`/m/payments/${p.id}/mark-paid`, {}), "Payment recorded")}>Mark paid</ConfirmButton>}
              </div>
            ))}
            <div className="flex flex-wrap gap-2 pt-2">
              {["paid", "partially_refunded"].includes(o.payment_status) && can("refunds.create") && <RefundDialog order={o} onDone={refresh} />}
              {["delivered", "completed"].includes(s) && can("refunds.create") && <ReturnDialog order={o} onDone={refresh} />}
            </div>
          </CardContent></Card>
        </div>
      </div>
      <div className="mt-4 grid gap-4 lg:grid-cols-2">
        <Card><CardHeader><CardTitle>Supplier purchase orders</CardTitle></CardHeader><CardContent>
          {o.purchase_orders.length === 0 ? <p className="text-sm text-muted-foreground">None yet. A customer order and a supplier purchase order are separate records.</p> : <ul className="divide-y text-sm">{o.purchase_orders.map((p: any) => <li key={p.id} className="flex items-center justify-between py-2"><Link className="text-primary underline" to={`/app/purchasing/${p.id}`}>{p.po_no}</Link><span>{p.supplier}</span><Badge>{p.status}</Badge></li>)}</ul>}
        </CardContent></Card>
        <Card><CardHeader><CardTitle>Shipments & tracking</CardTitle></CardHeader><CardContent className="space-y-3 text-sm">
          {o.shipments.length === 0 ? <p className="text-muted-foreground">No shipments yet.</p> : o.shipments.map((sh: any) => (
            <div key={sh.id} className="rounded-md border p-3"><div className="flex items-center justify-between"><span className="font-medium">{sh.shipment_no}</span><Badge>{sh.status}</Badge></div>
              <p className="text-muted-foreground">{sh.carrier ?? "No courier"} · {sh.tracking_no ?? "no tracking number"}</p>
              <ul className="mt-2 space-y-1 text-xs text-muted-foreground">{sh.events.map((e: any, i: number) => <li key={i}>{dateTime(e.at)} — {titleCase(e.status)}{e.note ? `: ${e.note}` : ""}</li>)}</ul>
            </div>
          ))}
        </CardContent></Card>
      </div>
      {(o.refunds.length > 0 || o.returns.length > 0) && (
        <Card className="mt-4"><CardHeader><CardTitle>Refunds & returns</CardTitle></CardHeader><CardContent className="space-y-1 text-sm">
          {o.refunds.map((r: any) => <p key={r.id}>Refund {peso(r.amount)} <Badge>{r.status}</Badge> {r.reason}</p>)}
          {o.returns.map((r: any) => <p key={r.id}>Return {r.return_no} <Badge>{r.status}</Badge> {r.reason}</p>)}
        </CardContent></Card>
      )}
    </>
  );
}

export function NewOrder() {
  const navigate = useNavigate();
  const customers = useQuery({ queryKey: ["lk-customers"], queryFn: () => get<any>("/m/r/customers?per_page=200") });
  const variants = useQuery({ queryKey: ["lk-variants"], queryFn: () => get<any>("/m/r/variants?per_page=200") });
  const ship = useQuery({ queryKey: ["lk-ship"], queryFn: () => get<any>("/m/r/shipping-options?per_page=100&active=true") });
  const [customer, setCustomer] = React.useState(""); const [lines, setLines] = React.useState<{ variant_id: string; qty: string }[]>([{ variant_id: "", qty: "1" }]);
  const [shipping, setShipping] = React.useState(""); const [method, setMethod] = React.useState("cod"); const [name, setName] = React.useState(""); const [phone, setPhone] = React.useState(""); const [address, setAddress] = React.useState({ line1: "", city: "", province: "" }); const [err, setErr] = React.useState(""); const [coupon, setCoupon] = React.useState("");
  return (
    <>
      <PageHeader title="New manual order" description="For orders that come in through chat or social media. Stock is checked before the order is accepted." />
      <Card><CardContent className="space-y-4 p-5">
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label="Customer" htmlFor="c"><Select id="c" value={customer} onChange={(e) => { setCustomer(e.target.value); const c = customers.data?.data.find((x: any) => x.id === e.target.value); if (c) { setName(c.name); setPhone(c.phone ?? ""); } }}><option value="">Select…</option>{customers.data?.data.map((c: any) => <option key={c.id} value={c.id}>{c.name}</option>)}</Select></Field>
          <Field label="Shipping option" htmlFor="s"><Select id="s" value={shipping} onChange={(e) => setShipping(e.target.value)}><option value="">Select…</option>{ship.data?.data.map((c: any) => <option key={c.id} value={c.id}>{c.name} ({peso(c.fee)})</option>)}</Select></Field>
          <Field label="Recipient name" htmlFor="n"><Input id="n" value={name} onChange={(e) => setName(e.target.value)} /></Field>
          <Field label="Recipient phone" htmlFor="p"><Input id="p" value={phone} onChange={(e) => setPhone(e.target.value)} /></Field>
          <Field label="Address" htmlFor="a"><Input id="a" value={address.line1} onChange={(e) => setAddress({ ...address, line1: e.target.value })} /></Field>
          <div className="grid grid-cols-2 gap-2"><Field label="City" htmlFor="ci"><Input id="ci" value={address.city} onChange={(e) => setAddress({ ...address, city: e.target.value })} /></Field><Field label="Province" htmlFor="pr"><Input id="pr" value={address.province} onChange={(e) => setAddress({ ...address, province: e.target.value })} /></Field></div>
          <Field label="Payment method" htmlFor="m"><Select id="m" value={method} onChange={(e) => setMethod(e.target.value)}>{["cod", "gcash", "maya", "card", "bank_transfer", "cash"].map((m) => <option key={m} value={m}>{titleCase(m)}</option>)}</Select></Field>
          <Field label="Coupon code (optional)" htmlFor="cp"><Input id="cp" value={coupon} onChange={(e) => setCoupon(e.target.value)} /></Field>
        </div>
        <div className="space-y-2"><Label2>Items</Label2>
          {lines.map((l, i) => (
            <div key={i} className="flex gap-2"><Select aria-label="Variant" value={l.variant_id} onChange={(e) => setLines(lines.map((x, j) => j === i ? { ...x, variant_id: e.target.value } : x))}><option value="">Select item…</option>{variants.data?.data.map((v: any) => <option key={v.id} value={v.id}>{v.sku} — {v.name} ({peso(v.selling_price)})</option>)}</Select>
              <Input aria-label="Quantity" className="w-24" type="number" min={1} value={l.qty} onChange={(e) => setLines(lines.map((x, j) => j === i ? { ...x, qty: e.target.value } : x))} />
              {lines.length > 1 && <Button variant="outline" onClick={() => setLines(lines.filter((_, j) => j !== i))}>Remove</Button>}</div>
          ))}
          <Button variant="outline" size="sm" onClick={() => setLines([...lines, { variant_id: "", qty: "1" }])}>Add item</Button>
        </div>
        {err && <p role="alert" className="text-sm text-destructive">{err}</p>}
        <div className="flex justify-end"><Button onClick={async () => {
          try {
            const o = await post<any>("/m/orders", { customer_id: customer, shipping_option_id: shipping, payment_method: method, discount_code: coupon || undefined, ship_name: name, ship_phone: phone, ship_address: address, items: lines.filter((l) => l.variant_id).map((l) => ({ variant_id: l.variant_id, qty: num(l.qty) })) });
            toast.success("Order created"); navigate(`/app/orders/${o.id}`);
          } catch (e) { setErr((e as Error).message); }
        }}>Create order</Button></div>
      </CardContent></Card>
    </>
  );
}
const Label2 = ({ children }: { children: React.ReactNode }) => <p className="text-sm font-medium">{children}</p>;
