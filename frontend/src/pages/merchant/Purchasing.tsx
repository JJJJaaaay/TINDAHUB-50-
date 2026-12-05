import * as React from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { get, post, patch } from "@/lib/api";
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, ConfirmButton, Dialog, DialogContent, ErrorBox, Field, Input, PageHeader, Select, Spinner } from "@/components/ui";
import { ListPage } from "@/components/ListPage";
import { RecordForm } from "@/components/ResourcePage";
import { toast } from "@/store/toast";
import { useAuth } from "@/store/auth";
import { dateTime, dateOnly, num, peso } from "@/lib/utils";

const PO_STATUS = ["draft", "sent", "accepted", "rejected", "shipped", "received", "closed", "cancelled"].map((s) => [s, s] as [string, string]);

export function PurchaseOrders() {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  const [open, setOpen] = React.useState(false);
  const sup = useQuery({ queryKey: ["lk-suppliers"], queryFn: () => get<any>("/m/suppliers"), enabled: open });
  const variants = useQuery({ queryKey: ["lk-variants"], queryFn: () => get<any>("/m/r/variants?per_page=200"), enabled: open });
  const [lines, setLines] = React.useState([{ variant_id: "", qty: "1", unit_cost: "" }]);
  const [supplier, setSupplier] = React.useState(""); const [send, setSend] = React.useState(false); const [err, setErr] = React.useState("");
  return (
    <>
      <ListPage title="Purchasing" description="Purchase orders to suppliers, for customer orders (dropship) or to restock your own inventory." endpoint="/m/purchase-orders" queryKey="/m/purchase-orders" search="PO number or supplier" onRowClick={(r) => navigate(`/app/purchasing/${r.id}`)}
        filters={[{ name: "status", label: "Status", type: "select", options: PO_STATUS }]}
        headerActions={can("purchasing.create") ? <Button onClick={() => setOpen(true)}>New stock order</Button> : null}
        columns={[
          { key: "po_no", label: "PO", render: (r) => <span className="font-medium">{r.po_no}</span> },
          { key: "supplier", label: "Supplier" }, { key: "order_no", label: "Customer order", render: (r) => r.order_no ?? <span className="text-muted-foreground">Restock</span> },
          { key: "fulfillment_type", label: "Type", render: (r) => <Badge tone="gray">{r.fulfillment_type}</Badge> },
          { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> },
          { key: "total_cost", label: "Total", align: "right", render: (r) => peso(r.total_cost) }, { key: "created_at", label: "Created", render: (r) => dateOnly(r.created_at) },
        ]} />
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent title="New stock purchase order" description="Order inventory from a supplier to keep in your own warehouse." wide>
          <div className="space-y-3">
            <Field label="Supplier" htmlFor="sp"><Select id="sp" value={supplier} onChange={(e) => setSupplier(e.target.value)}><option value="">Select…</option>{sup.data?.data.filter((s: any) => s.is_active).map((s: any) => <option key={s.supplier_id} value={s.supplier_id}>{s.name}</option>)}</Select></Field>
            {lines.map((l, i) => (
              <div key={i} className="grid grid-cols-[1fr_5rem_6rem] gap-2">
                <Select aria-label="Variant" value={l.variant_id} onChange={(e) => setLines(lines.map((x, j) => j === i ? { ...x, variant_id: e.target.value } : x))}><option value="">Item…</option>{variants.data?.data.map((v: any) => <option key={v.id} value={v.id}>{v.sku} — {v.name}</option>)}</Select>
                <Input aria-label="Quantity" type="number" min={1} value={l.qty} onChange={(e) => setLines(lines.map((x, j) => j === i ? { ...x, qty: e.target.value } : x))} />
                <Input aria-label="Unit cost" type="number" step="0.01" placeholder="Cost" value={l.unit_cost} onChange={(e) => setLines(lines.map((x, j) => j === i ? { ...x, unit_cost: e.target.value } : x))} />
              </div>
            ))}
            <Button variant="outline" size="sm" onClick={() => setLines([...lines, { variant_id: "", qty: "1", unit_cost: "" }])}>Add line</Button>
            <label className="flex items-center gap-2 text-sm"><input type="checkbox" checked={send} onChange={(e) => setSend(e.target.checked)} />Send to the supplier right away</label>
            {err && <p role="alert" className="text-sm text-destructive">{err}</p>}
            <div className="flex justify-end"><Button onClick={async () => {
              try { await post("/m/purchase-orders", { supplier_id: supplier, send, items: lines.filter((l) => l.variant_id).map((l) => ({ variant_id: l.variant_id, qty: num(l.qty), unit_cost: l.unit_cost || undefined })) }); toast.success("Purchase order created"); setOpen(false); void qc.invalidateQueries({ queryKey: ["/m/purchase-orders"] }); } catch (e) { setErr((e as Error).message); }
            }}>Create</Button></div>
          </div>
        </DialogContent>
      </Dialog>
    </>
  );
}

export function PurchaseOrderDetail() {
  const { id = "" } = useParams();
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  const q = useQuery({ queryKey: ["po", id], queryFn: () => get<any>(`/m/purchase-orders/${id}`) });
  const m = useMutation({ mutationFn: (b: object) => post(`/m/purchase-orders/${id}/transition`, b), onSuccess: () => { toast.success("Updated"); void qc.invalidateQueries({ queryKey: ["po", id] }); }, onError: (e: Error) => toast.error(e.message) });
  const [ship, setShip] = React.useState<{ carrier: string; tracking_no: string } | null>(null);
  if (q.isLoading) return <Spinner />;
  if (q.isError) return <ErrorBox error={q.error} />;
  const p = q.data;
  const manual = !p.supplier_registered;
  return (
    <>
      <PageHeader title={`Purchase order ${p.po_no}`} description={`${p.supplier} · ${p.fulfillment_type}${p.order_no ? ` for order ${p.order_no}` : ""}`} actions={<Button asChild variant="outline"><Link to="/app/purchasing">All purchase orders</Link></Button>} />
      <div className="mb-4 flex flex-wrap items-center gap-2"><Badge>{p.status}</Badge><Badge tone="gray">{p.submission_method === "manual" ? "manual coordination" : "sent through TindaHUB"}</Badge>
        <div className="ml-auto flex flex-wrap gap-2">
          {can("purchasing.process") && p.status === "draft" && <Button onClick={() => m.mutate({ to: "sent" })}>Send to supplier</Button>}
          {can("purchasing.process") && manual && p.status === "sent" && <><Button variant="secondary" onClick={() => m.mutate({ to: "accepted" })}>Supplier accepted</Button><ConfirmButton title="Mark as rejected?" description="Use this when the supplier declined the order. The quantities can then be re-assigned." onConfirm={() => m.mutate({ to: "rejected", reason: "Declined by supplier" })}>Rejected</ConfirmButton></>}
          {can("purchasing.process") && manual && p.status === "accepted" && <Button onClick={() => setShip({ carrier: "", tracking_no: "" })}>Mark shipped</Button>}
          {can("purchasing.process") && ["draft", "sent", "accepted"].includes(p.status) && <ConfirmButton title="Cancel this purchase order?" description="The supplier will no longer be expected to fulfil it." confirmLabel="Cancel PO" onConfirm={() => m.mutate({ to: "cancelled" })}>Cancel PO</ConfirmButton>}
          {can("purchasing.process") && p.status === "received" && <Button onClick={() => m.mutate({ to: "closed" })}>Close</Button>}
        </div>
      </div>
      <Card><CardHeader><CardTitle>Items</CardTitle></CardHeader><CardContent className="overflow-x-auto"><table className="w-full min-w-[480px] text-sm"><thead className="text-left text-xs uppercase text-muted-foreground"><tr><th className="py-2">Product</th><th>SKU</th><th>Qty</th><th>Received</th><th className="text-right">Unit cost</th><th className="text-right">Total</th></tr></thead>
        <tbody className="divide-y">{p.items.map((i: any) => <tr key={i.id}><td className="py-2">{i.product_name}</td><td>{i.sku}</td><td>{i.qty}</td><td>{i.received_qty}</td><td className="text-right">{peso(i.unit_cost)}</td><td className="text-right">{peso(i.line_total)}</td></tr>)}</tbody></table>
        <p className="mt-3 text-right text-base font-semibold">Total {peso(p.total_cost)}</p></CardContent></Card>
      <div className="mt-4 grid gap-4 lg:grid-cols-2">
        <Card><CardHeader><CardTitle>Shipments</CardTitle></CardHeader><CardContent className="space-y-2 text-sm">{p.shipments.length === 0 ? <p className="text-muted-foreground">None yet.</p> : p.shipments.map((s: any) => <div key={s.id} className="flex items-center justify-between"><span>{s.shipment_no} · {s.carrier ?? "—"} · {s.tracking_no ?? "no tracking"}</span><Badge>{s.status}</Badge></div>)}</CardContent></Card>
        <Card><CardHeader><CardTitle>Payable</CardTitle></CardHeader><CardContent className="text-sm">{p.payable ? <div className="space-y-1"><p>Amount {peso(p.payable.amount)} · paid {peso(p.payable.amount_paid)}</p><p className="text-muted-foreground">Due {dateOnly(p.payable.due_date)} <Badge>{p.payable.status}</Badge></p></div> : <p className="text-muted-foreground">A payable is created once the supplier ships (dropship) or you receive the goods (stock).</p>}</CardContent></Card>
      </div>
      <Dialog open={!!ship} onOpenChange={(o) => !o && setShip(null)}>
        <DialogContent title="Mark purchase order shipped">{ship && <div className="space-y-3"><Field label="Courier" htmlFor="c"><Input id="c" value={ship.carrier} onChange={(e) => setShip({ ...ship, carrier: e.target.value })} /></Field><Field label="Tracking number" htmlFor="t"><Input id="t" value={ship.tracking_no} onChange={(e) => setShip({ ...ship, tracking_no: e.target.value })} /></Field><div className="flex justify-end"><Button onClick={() => { m.mutate({ to: "shipped", ...ship }); setShip(null); }}>Save</Button></div></div>}</DialogContent>
      </Dialog>
    </>
  );
}

const SHIP_NEXT: Record<string, string[]> = { pending: ["packed", "shipped"], packed: ["shipped"], shipped: ["in_transit", "delivered", "failed"], in_transit: ["delivered", "failed"], failed: ["shipped"], delivered: [] };

export function Shipments() {
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  const [edit, setEdit] = React.useState<any | null>(null);
  return (
    <>
      <ListPage title="Shipments" description="Outgoing orders. Tracking numbers and statuses are entered manually; there is no live courier tracking." endpoint="/m/shipments" queryKey="/m/shipments" search="Shipment, order or tracking number"
        filters={[{ name: "status", label: "Status", type: "select", options: ["pending", "packed", "shipped", "in_transit", "delivered", "failed", "returned"].map((s) => [s, s] as [string, string]) }]}
        columns={[
          { key: "shipment_no", label: "Shipment", render: (r) => <span className="font-medium">{r.shipment_no}</span> },
          { key: "order_no", label: "Order", render: (r) => r.order_no ?? "—" }, { key: "supplier", label: "Fulfilled by", render: (r) => r.supplier ?? "You" },
          { key: "carrier", label: "Courier", render: (r) => `${r.carrier ?? "—"} ${r.tracking_no ?? ""}` }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> },
          { key: "updated_at", label: "Updated", render: (r) => dateTime(r.updated_at) },
        ]}
        rowActions={(r) => can("shipments.edit") && (SHIP_NEXT[r.status]?.length || !r.tracking_no) ? <Button size="sm" variant="outline" onClick={() => setEdit(r)}>Update</Button> : null} />
      <Dialog open={!!edit} onOpenChange={(o) => !o && setEdit(null)}>
        <DialogContent title={`Update ${edit?.shipment_no ?? ""}`}>
          {edit && <RecordForm submitLabel="Save update" row={{ status: "", carrier: edit.carrier, tracking_no: edit.tracking_no, note: "" }} fields={[
            { name: "status", label: "New status", type: "select", options: (SHIP_NEXT[edit.status] ?? []).map((s) => [s, s.replace("_", " ")] as [string, string]) },
            { name: "carrier", label: "Courier", type: "text" }, { name: "tracking_no", label: "Tracking number", type: "text" }, { name: "note", label: "Note", type: "text" },
          ]} onSubmit={async (p) => { await patch(`/m/shipments/${edit.id}`, p); toast.success("Shipment updated"); setEdit(null); void qc.invalidateQueries({ queryKey: ["/m/shipments"] }); }} />}
        </DialogContent>
      </Dialog>
    </>
  );
}

export function PaymentsPage() {
  return <ListPage title="Payments" description="Payments from online orders (test mode) and cash on delivery, bank transfer and POS." endpoint="/m/payments" search={false}
    filters={[{ name: "status", label: "Status", type: "select", options: ["pending", "paid", "failed", "cancelled", "partially_refunded", "refunded"].map((s) => [s, s] as [string, string]) }, { name: "method", label: "Method", type: "select", options: [["cod", "COD"], ["gcash", "GCash"], ["maya", "Maya"], ["card", "Card"], ["bank_transfer", "Bank transfer"], ["cash", "Cash"]] }, { name: "from", label: "From", type: "date" }, { name: "to", label: "To", type: "date" }]}
    columns={[
      { key: "created_at", label: "Date", render: (r) => dateTime(r.created_at) }, { key: "ref", label: "For", render: (r) => r.order_no ?? r.receipt_no }, { key: "customer", label: "Customer", render: (r) => r.customer ?? "Walk-in" },
      { key: "method", label: "Method", render: (r) => <span className="uppercase">{r.method}</span> }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> },
      { key: "mode", label: "Mode", render: (r) => r.provider === "sandbox" ? <Badge tone="amber">test mode</Badge> : <span className="text-xs text-muted-foreground">manual record</span> },
      { key: "amount", label: "Amount", align: "right", render: (r) => peso(r.amount) }, { key: "refunded_amount", label: "Refunded", align: "right", render: (r) => num(r.refunded_amount) ? peso(r.refunded_amount) : "—" },
    ]} />;
}

export function RefundsReturns() {
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  const act = async (url: string, body: object, msg: string) => { try { await post(url, body); toast.success(msg); void qc.invalidateQueries(); } catch (e) { toast.error((e as Error).message); } };
  return (
    <div className="space-y-8">
      <ListPage title="Refunds" description="Approve refunds to record them against the payment and income." endpoint="/m/refunds" search={false} queryKey="refunds"
        filters={[{ name: "status", label: "Status", type: "select", options: [["pending", "Pending"], ["processed", "Processed"], ["rejected", "Rejected"]] }]}
        columns={[{ key: "created_at", label: "Created", render: (r) => dateTime(r.created_at) }, { key: "order_no", label: "Order" }, { key: "method", label: "Method", render: (r) => <span className="uppercase">{r.method}{r.test_mode ? " (test)" : ""}</span> }, { key: "reason", label: "Reason" }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }, { key: "amount", label: "Amount", align: "right", render: (r) => peso(r.amount) }]}
        rowActions={(r) => r.status === "pending" && can("refunds.approve") ? <><ConfirmButton variant="default" title="Process this refund?" description={`${peso(r.amount)} will be recorded as refunded and deducted from income.`} confirmLabel="Process" onConfirm={() => act(`/m/refunds/${r.id}/process`, { action: "process" }, "Refund processed")}>Process</ConfirmButton><ConfirmButton title="Reject this refund?" description="The refund will not be recorded." confirmLabel="Reject" onConfirm={() => act(`/m/refunds/${r.id}/process`, { action: "reject" }, "Refund rejected")}>Reject</ConfirmButton></> : null} />
      <ListPage title="Returns" description="Customer return requests and returned items." endpoint="/m/returns" search={false} queryKey="returns"
        filters={[{ name: "status", label: "Status", type: "select", options: ["requested", "approved", "received", "rejected", "closed"].map((s) => [s, s] as [string, string]) }]}
        columns={[{ key: "return_no", label: "Return" }, { key: "order_no", label: "Order" }, { key: "customer", label: "Customer" }, { key: "items", label: "Items", render: (r) => r.items.map((i: any) => `${i.qty}× ${i.name}`).join(", ") }, { key: "reason", label: "Reason" }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }]}
        rowActions={(r) => {
          if (!can("refunds.process")) return null;
          const next: Record<string, [string, string][]> = { requested: [["approved", "Approve"], ["rejected", "Reject"]], approved: [["received", "Mark received"]], received: [["closed", "Close"]] };
          return <>{(next[r.status] ?? []).map(([to, label]) => <Button key={to} size="sm" variant="outline" onClick={() => act(`/m/returns/${r.id}/transition`, { to }, `Return ${to}`)}>{label}</Button>)}</>;
        }} />
    </div>
  );
}
