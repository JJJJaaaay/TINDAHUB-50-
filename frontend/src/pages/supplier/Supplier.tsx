import * as React from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { get, patch, post } from "@/lib/api";
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, ConfirmButton, Dialog, DialogContent, ErrorBox, Field, Input, PageHeader, Spinner, Stat } from "@/components/ui";
import { ListPage } from "@/components/ListPage";
import { RecordForm, ResourcePage } from "@/components/ResourcePage";
import { useAuth } from "@/store/auth";
import { toast } from "@/store/toast";
import { dateOnly, dateTime, num, peso, titleCase } from "@/lib/utils";

function useGate() {
  const me = useAuth((s) => s.me);
  return me?.supplier && me.supplier.status !== "active" ? <Card><CardContent className="p-6 text-sm">Your supplier account is <strong>{me.supplier.status}</strong>. {me.supplier.status === "pending" ? "A platform administrator must approve it before you can receive orders." : "Please contact the platform administrator."}</CardContent></Card> : null;
}

export function SupplierDashboard() {
  const gate = useGate();
  const q = useQuery({ queryKey: ["s-dash"], queryFn: () => get<any>("/s/dashboard"), enabled: !gate });
  if (gate) return <><PageHeader title="Dashboard" />{gate}</>;
  if (q.isLoading) return <Spinner />;
  if (q.isError) return <ErrorBox error={q.error} />;
  const d = q.data;
  return (<><PageHeader title="Dashboard" description="Purchase orders, stock, shipments, and payouts." />
    <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
      <Stat label="Awaiting your response" value={d.purchase_orders.sent ?? 0} hint="New purchase orders" /><Stat label="To ship" value={d.purchase_orders.accepted ?? 0} /><Stat label="Open shipments" value={d.open_shipments} /><Stat label="Low stock items" value={d.low_stock} />
      <Stat label="Catalogue items" value={d.products} /><Stat label="Owed to you" value={peso(d.amount_owed)} /><Stat label="Paid out" value={peso(d.paid_out)} />
    </div></>);
}

export function SupplierCatalogue() {
  const gate = useGate();
  if (gate) return <><PageHeader title="Product catalogue" />{gate}</>;
  return <ResourcePage title="Product catalogue" description="Products you offer to merchants, with your prices and available stock." scope="s" name="products" singular="product"
    fields={[{ name: "sku", label: "SKU", type: "text", required: true }, { name: "name", label: "Name", type: "text", required: true }, { name: "unit_cost", label: "Price to merchants", type: "number", required: true }, { name: "stock_qty", label: "Stock available", type: "number", defaultValue: 0 }, { name: "min_order_qty", label: "Minimum order quantity", type: "number", defaultValue: 1 }, { name: "description", label: "Description", type: "textarea" }, { name: "image_url", label: "Image", type: "image" }, { name: "active", label: "Active", type: "checkbox", defaultValue: true }]}
    columns={[{ key: "sku", label: "SKU" }, { key: "name", label: "Product" }, { key: "unit_cost", label: "Price", align: "right", render: (r) => peso(r.unit_cost) }, { key: "stock_qty", label: "Stock", align: "right" }, { key: "active", label: "Status", render: (r) => <Badge>{r.active ? "active" : "hidden"}</Badge> }]} />;
}

export function SupplierInventory() {
  const q = useQuery({ queryKey: ["s-inv"], queryFn: () => get<any>("/s/inventory") });
  return <><PageHeader title="Inventory" description="Available stock, and stock already committed to open purchase orders." />
    <Card>{q.isLoading ? <Spinner /> : <table className="w-full text-sm"><thead className="border-b bg-muted/50 text-left text-xs uppercase text-muted-foreground"><tr><th className="p-3">Product</th><th className="text-right">In stock</th><th className="text-right">Committed</th><th className="p-3 text-right">Available</th></tr></thead>
      <tbody className="divide-y">{q.data.data.map((p: any) => <tr key={p.id}><td className="p-3">{p.name}<span className="block text-xs text-muted-foreground">{p.sku}</span></td><td className="text-right">{p.stock_qty}</td><td className="text-right">{p.committed}</td><td className={`p-3 text-right font-medium ${p.low ? "text-destructive" : ""}`}>{num(p.stock_qty) - num(p.committed)}{p.low && " · low"}</td></tr>)}</tbody></table>}</Card></>;
}

export function SupplierOrders() {
  const navigate = useNavigate();
  return <ListPage title="Purchase orders" description="Orders from merchants for you to fulfil." endpoint="/s/purchase-orders" queryKey="/s/purchase-orders" search={false} onRowClick={(r) => navigate(`/supplier/purchase-orders/${r.id}`)}
    filters={[{ name: "status", label: "Status", type: "select", options: ["sent", "accepted", "rejected", "shipped", "received", "closed", "cancelled"].map((s) => [s, s] as [string, string]) }]}
    columns={[{ key: "po_no", label: "PO", render: (r) => <span className="font-medium">{r.po_no}</span> }, { key: "merchant", label: "Merchant" }, { key: "fulfillment_type", label: "Type", render: (r) => <Badge tone="gray">{r.fulfillment_type}</Badge> }, { key: "items", label: "Lines", align: "right" }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }, { key: "sent_at", label: "Received", render: (r) => dateTime(r.sent_at) }, { key: "total_cost", label: "Total", align: "right", render: (r) => peso(r.total_cost) }]} />;
}

export function SupplierOrderDetail() {
  const { id = "" } = useParams();
  const qc = useQueryClient();
  const q = useQuery({ queryKey: ["s-po", id], queryFn: () => get<any>(`/s/purchase-orders/${id}`) });
  const m = useMutation({ mutationFn: ({ a, b }: { a: string; b?: object }) => post(`/s/purchase-orders/${id}/${a}`, b ?? {}), onSuccess: () => { toast.success("Updated"); void qc.invalidateQueries({ queryKey: ["s-po", id] }); }, onError: (e: Error) => toast.error(e.message) });
  const [ship, setShip] = React.useState(false); const [carrier, setCarrier] = React.useState(""); const [tracking, setTracking] = React.useState(""); const [reason, setReason] = React.useState(""); const [rej, setRej] = React.useState(false);
  if (q.isLoading) return <Spinner />;
  if (q.isError) return <ErrorBox error={q.error} />;
  const p = q.data; const to = p.ship_to ?? {}; const a = to.address ?? {};
  return (<>
    <PageHeader title={`Purchase order ${p.po_no}`} description={`From ${p.merchant}`} actions={<Button asChild variant="outline"><Link to="/supplier/purchase-orders">All orders</Link></Button>} />
    <div className="mb-4 flex flex-wrap items-center gap-2"><Badge>{p.status}</Badge><Badge tone="gray">{p.fulfillment_type}</Badge>
      <div className="ml-auto flex gap-2">{p.status === "sent" && <><Button onClick={() => m.mutate({ a: "accept" })}>Accept order</Button><Button variant="outline" onClick={() => setRej(true)}>Reject</Button></>}{p.status === "accepted" && <Button onClick={() => setShip(true)}>Mark shipped</Button>}</div></div>
    <div className="grid gap-4 lg:grid-cols-3">
      <Card className="lg:col-span-2"><CardHeader><CardTitle>Items</CardTitle></CardHeader><CardContent className="overflow-x-auto"><table className="w-full min-w-[420px] text-sm"><thead className="text-left text-xs uppercase text-muted-foreground"><tr><th className="py-2">Product</th><th>SKU</th><th>Qty</th><th className="text-right">Unit</th><th className="text-right">Total</th></tr></thead><tbody className="divide-y">{p.items.map((i: any) => <tr key={i.id}><td className="py-2">{i.product_name}</td><td>{i.sku}</td><td>{i.qty}</td><td className="text-right">{peso(i.unit_cost)}</td><td className="text-right">{peso(i.line_total)}</td></tr>)}</tbody></table><p className="mt-3 text-right font-semibold">Total {peso(p.total_cost)}</p></CardContent></Card>
      <Card><CardHeader><CardTitle>{p.fulfillment_type === "dropship" ? "Ship directly to customer" : "Ship to merchant"}</CardTitle></CardHeader><CardContent className="space-y-1 text-sm">{p.fulfillment_type === "dropship" ? <><p className="font-medium">{to.name} · {to.phone}</p><p className="text-muted-foreground">{[a.line1, a.line2, a.city, a.province, a.postal_code].filter(Boolean).join(", ")}</p></> : <p className="text-muted-foreground">Deliver to {p.merchant}.</p>}{p.expected_date && <p>Expected by {dateOnly(p.expected_date)}</p>}{p.notes && <p className="italic">“{p.notes}”</p>}{p.rejected_reason && <p className="text-destructive">Rejected: {p.rejected_reason}</p>}</CardContent></Card>
    </div>
    {p.shipments.length > 0 && <Card className="mt-4"><CardHeader><CardTitle>Shipments</CardTitle></CardHeader><CardContent className="space-y-1 text-sm">{p.shipments.map((s: any) => <p key={s.id}>{s.shipment_no} · {s.carrier ?? "—"} · {s.tracking_no ?? "—"} <Badge>{s.status}</Badge></p>)}</CardContent></Card>}
    <Dialog open={ship} onOpenChange={setShip}><DialogContent title="Mark as shipped" description="The customer and merchant can follow this tracking number."><div className="space-y-3"><Field label="Courier" htmlFor="sc"><Input id="sc" value={carrier} onChange={(e) => setCarrier(e.target.value)} /></Field><Field label="Tracking number" htmlFor="st"><Input id="st" value={tracking} onChange={(e) => setTracking(e.target.value)} /></Field><div className="flex justify-end"><Button onClick={() => { m.mutate({ a: "ship", b: { carrier, tracking_no: tracking } }); setShip(false); }}>Confirm shipment</Button></div></div></DialogContent></Dialog>
    <Dialog open={rej} onOpenChange={setRej}><DialogContent title="Reject purchase order"><div className="space-y-3"><Field label="Reason" htmlFor="rr"><Input id="rr" value={reason} onChange={(e) => setReason(e.target.value)} /></Field><div className="flex justify-end"><ConfirmButton title="Reject this order?" description="The merchant will be told so they can re-assign it." confirmLabel="Reject" onConfirm={() => { m.mutate({ a: "reject", b: { reason } }); setRej(false); }}>Reject order</ConfirmButton></div></div></DialogContent></Dialog>
  </>);
}

const NEXT: Record<string, string[]> = { shipped: ["in_transit", "delivered", "failed"], in_transit: ["delivered", "failed"], failed: ["shipped"], pending: ["shipped"], packed: ["shipped"] };

export function SupplierShipments() {
  const qc = useQueryClient();
  const [edit, setEdit] = React.useState<any | null>(null);
  return (<>
    <ListPage title="Shipments" description="Update tracking and delivery status. This is entered by you; there is no live courier tracking." endpoint="/s/shipments" queryKey="/s/shipments" search={false}
      columns={[{ key: "shipment_no", label: "Shipment" }, { key: "po_no", label: "PO" }, { key: "carrier", label: "Courier", render: (r) => `${r.carrier ?? "—"} ${r.tracking_no ?? ""}` }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }, { key: "shipped_at", label: "Shipped", render: (r) => dateTime(r.shipped_at) }]}
      rowActions={(r) => (NEXT[r.status] ? <Button size="sm" variant="outline" onClick={() => setEdit(r)}>Update</Button> : null)} />
    <Dialog open={!!edit} onOpenChange={(o) => !o && setEdit(null)}><DialogContent title={`Update ${edit?.shipment_no ?? ""}`}>{edit && <RecordForm submitLabel="Save" row={{ status: "", carrier: edit.carrier, tracking_no: edit.tracking_no, note: "" }} fields={[{ name: "status", label: "Status", type: "select", options: (NEXT[edit.status] ?? []).map((s) => [s, titleCase(s)] as [string, string]) }, { name: "carrier", label: "Courier", type: "text" }, { name: "tracking_no", label: "Tracking number", type: "text" }, { name: "note", label: "Note for the customer", type: "text" }]}
      onSubmit={async (p) => { await patch(`/s/shipments/${edit.id}`, p); toast.success("Shipment updated"); setEdit(null); void qc.invalidateQueries(); }} />}</DialogContent></Dialog>
  </>);
}

export function SupplierPayouts() {
  const q = useQuery({ queryKey: ["s-payouts"], queryFn: () => get<any>("/s/payouts") });
  if (q.isLoading) return <Spinner />;
  const d = q.data;
  return (<><PageHeader title="Payouts" description="What merchants owe you and what has been paid." />
    <div className="mb-4 grid grid-cols-2 gap-3"><Stat label="Still owed to you" value={peso(d.summary.owed)} /><Stat label="Paid so far" value={peso(d.summary.paid)} /></div>
    <div className="grid gap-4 lg:grid-cols-2">
      <Card><CardHeader><CardTitle>Invoices</CardTitle></CardHeader><CardContent><ul className="divide-y text-sm">{d.payables.map((p: any) => <li key={p.id} className="flex justify-between gap-2 py-2"><span>{p.merchant}<span className="block text-xs text-muted-foreground">{p.description} · due {dateOnly(p.due_date)}</span></span><span className="text-right">{peso(p.amount)}<span className="block"><Badge>{p.status}</Badge></span></span></li>)}{d.payables.length === 0 && <li className="py-3 text-muted-foreground">Nothing yet.</li>}</ul></CardContent></Card>
      <Card><CardHeader><CardTitle>Payments received</CardTitle></CardHeader><CardContent><ul className="divide-y text-sm">{d.payments.map((p: any) => <li key={p.id} className="flex justify-between gap-2 py-2"><span>{p.merchant}<span className="block text-xs text-muted-foreground">{p.method} {p.reference} · {dateOnly(p.paid_at)}</span></span><span>{peso(p.amount)}</span></li>)}{d.payments.length === 0 && <li className="py-3 text-muted-foreground">No payments yet.</li>}</ul></CardContent></Card>
    </div></>);
}

export function SupplierProfile() {
  const qc = useQueryClient();
  const q = useQuery({ queryKey: ["s-profile"], queryFn: () => get<any>("/s/profile") });
  if (q.isLoading) return <Spinner />;
  return (<><PageHeader title="Supplier profile" description={`Account status: ${q.data.status}`} /><Card><CardContent className="p-5"><RecordForm row={q.data} fields={[{ name: "name", label: "Business or supplier name", type: "text", required: true }, { name: "kind", label: "Type", type: "select", required: true, options: [["business", "Business"], ["individual", "Individual"]] }, { name: "supplier_type", label: "Kind", type: "select", required: true, options: ["manufacturer", "wholesaler", "distributor", "importer", "local", "individual", "other"].map((x) => [x, x] as [string, string]) }, { name: "contact_name", label: "Contact person", type: "text" }, { name: "email", label: "Email", type: "text" }, { name: "phone", label: "Phone", type: "text" }, { name: "address", label: "Address", type: "text" }, { name: "business_reg_no", label: "Business registration no.", type: "text" }, { name: "payout_details", label: "Payout details (bank or e-wallet)", type: "textarea" }]}
    onSubmit={async (p) => { await patch("/s/profile", p); toast.success("Profile saved"); void qc.invalidateQueries({ queryKey: ["s-profile"] }); }} /></CardContent></Card></>);
}
void useNavigate;
