import * as React from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { get, patch, post } from "@/lib/api";
import { Badge, Button, Card, CardContent, Dialog, DialogContent, Field, Input, PageHeader, Select, Spinner, Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui";
import { ListPage } from "@/components/ListPage";
import { ResourcePage, RecordForm } from "@/components/ResourcePage";
import { toast } from "@/store/toast";
import { useAuth } from "@/store/auth";
import { dateTime, num } from "@/lib/utils";

const run = async (fn: () => Promise<unknown>, msg: string, done?: () => void) => { try { await fn(); toast.success(msg); done?.(); } catch (e) { toast.error((e as Error).message); } };

function Receiving() {
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  const [open, setOpen] = React.useState(false);
  const pos = useQuery({ queryKey: ["wms-pos"], queryFn: () => get<any>("/m/purchase-orders?per_page=100"), enabled: open });
  const [poId, setPoId] = React.useState("");
  const po = useQuery({ queryKey: ["wms-po", poId], queryFn: () => get<any>(`/m/purchase-orders/${poId}`), enabled: !!poId });
  const [qty, setQty] = React.useState<Record<string, string>>({});
  const eligible = (pos.data?.data ?? []).filter((p: any) => p.fulfillment_type === "stock" && ["sent", "accepted", "shipped"].includes(p.status));
  return (
    <>
      <ListPage title="Receiving" description="Record goods received from suppliers against a stock purchase order." endpoint="/m/wms/receipts" queryKey="/m/wms/receipts" search={false}
        headerActions={can("warehouse.process") ? <Button onClick={() => setOpen(true)}>Receive goods</Button> : null}
        columns={[{ key: "receipt_no", label: "Receipt" }, { key: "received_at", label: "Received", render: (r) => dateTime(r.received_at) }, { key: "po_no", label: "PO" }, { key: "supplier", label: "Supplier" }, { key: "location", label: "Location" }, { key: "items", label: "Items", render: (r) => r.items.map((i: any) => `${i.qty}× ${i.sku}`).join(", ") }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }]} />
      <Dialog open={open} onOpenChange={setOpen}><DialogContent title="Receive goods" wide>
        <div className="space-y-3">
          <Field label="Purchase order" htmlFor="rp"><Select id="rp" value={poId} onChange={(e) => { setPoId(e.target.value); setQty({}); }}><option value="">Select…</option>{eligible.map((p: any) => <option key={p.id} value={p.id}>{p.po_no} — {p.supplier} ({p.status})</option>)}</Select></Field>
          {poId && (po.isLoading ? <Spinner /> : <ul className="divide-y rounded-md border text-sm">{po.data.items.map((i: any) => (
            <li key={i.id} className="flex items-center justify-between gap-2 p-2"><span>{i.product_name}<span className="block text-xs text-muted-foreground">{i.sku} · ordered {i.qty} · received {i.received_qty}</span></span><Input aria-label={`Receive quantity for ${i.sku}`} className="w-24" type="number" min={0} max={i.qty - i.received_qty} value={qty[i.id] ?? ""} onChange={(e) => setQty({ ...qty, [i.id]: e.target.value })} /></li>))}</ul>)}
          <div className="flex justify-end"><Button disabled={!poId} onClick={() => run(() => post("/m/wms/receipts", { po_id: poId, lines: Object.entries(qty).filter(([, v]) => num(v) > 0).map(([po_item_id, v]) => ({ po_item_id, qty: num(v) })) }), "Goods received", () => { setOpen(false); void qc.invalidateQueries(); })}>Save receipt</Button></div>
        </div>
      </DialogContent></Dialog>
    </>
  );
}

function Putaway() {
  const qc = useQueryClient();
  const q = useQuery({ queryKey: ["putaway-queue"], queryFn: () => get<any>("/m/wms/receipts?pending_putaway=true&per_page=50") });
  const locs = useQuery({ queryKey: ["lk-locs"], queryFn: () => get<any>("/m/r/locations?per_page=100&active=true") });
  const [row, setRow] = React.useState<any | null>(null);
  const can = useAuth((s) => s.can);
  const items = (q.data?.data ?? []).flatMap((r: any) => r.items.filter((i: any) => i.putaway_qty < i.qty).map((i: any) => ({ ...i, receipt_no: r.receipt_no, location: r.location })));
  return (
    <Card>{q.isLoading ? <Spinner /> : items.length === 0 ? <p className="p-6 text-center text-sm text-muted-foreground">Nothing waiting to be put away.</p> : (
      <ul className="divide-y text-sm">{items.map((i: any) => <li key={i.id} className="flex flex-wrap items-center justify-between gap-2 p-3"><span><strong>{i.sku}</strong> {i.name}<span className="block text-xs text-muted-foreground">{i.receipt_no} · at {i.location} · {i.qty - i.putaway_qty} to place</span></span>{can("warehouse.process") && <Button size="sm" onClick={() => setRow(i)}>Put away</Button>}</li>)}</ul>)}
      <Dialog open={!!row} onOpenChange={(o) => !o && setRow(null)}><DialogContent title={`Put away ${row?.sku ?? ""}`}>
        {row && <RecordForm submitLabel="Move to location" row={{ qty: row.qty - row.putaway_qty }} fields={[{ name: "to_location_id", label: "Storage location", type: "select", required: true, options: (locs.data?.data ?? []).map((l: any) => [l.id, `${l.code} — ${l.name}`] as [string, string]) }, { name: "qty", label: "Quantity", type: "number", required: true }]}
          onSubmit={async (p) => { await post("/m/wms/putaways", { receipt_item_id: row.id, to_location_id: p.to_location_id, qty: num(p.qty) }); toast.success("Placed in location"); setRow(null); void qc.invalidateQueries(); }} />}
      </DialogContent></Dialog>
    </Card>
  );
}

function Picking() {
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  const [picked, setPicked] = React.useState<Record<string, string>>({});
  return (
    <ListPage title="Picking & packing" description="Pick items from locations, then pack them into a shipment." endpoint="/m/wms/pick-lists" queryKey="/m/wms/pick-lists" search={false} filters={[{ name: "status", label: "Status", type: "select", options: ["pending", "picking", "picked", "packed"].map((s) => [s, s] as [string, string]) }]}
      columns={[{ key: "pick_no", label: "Pick list" }, { key: "order_no", label: "Order", render: (r) => `${r.order_no} · ${r.ship_name}` },
        { key: "items", label: "Items", render: (r) => <ul className="space-y-1 text-xs">{r.items.map((i: any) => <li key={i.id} className="flex items-center gap-2"><span>{i.location} — {i.name} ×{i.qty}</span>{["pending", "picking"].includes(r.status) && can("warehouse.process") && <Input aria-label={`Picked quantity ${i.sku}`} className="h-7 w-16" type="number" min={0} max={i.qty} placeholder={String(i.picked_qty)} value={picked[i.id] ?? ""} onChange={(e) => setPicked({ ...picked, [i.id]: e.target.value })} />}</li>)}</ul> },
        { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }]}
      rowActions={(r, refetch) => <>
        {["pending", "picking"].includes(r.status) && can("warehouse.process") && <Button size="sm" variant="outline" onClick={() => run(() => post(`/m/wms/pick-lists/${r.id}/pick`, { lines: r.items.map((i: any) => ({ id: i.id, picked_qty: picked[i.id] !== undefined && picked[i.id] !== "" ? num(picked[i.id]) : i.qty })) }), "Pick saved", () => { setPicked({}); refetch(); })}>Confirm picked</Button>}
        {r.status === "picked" && can("warehouse.process") && <Button size="sm" onClick={() => run(() => post(`/m/wms/pick-lists/${r.id}/pack`, {}), "Packed. Mark the shipment as shipped under Shipments", () => { refetch(); void qc.invalidateQueries(); })}>Pack</Button>}
      </>} />
  );
}

function Transfers() {
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  const [open, setOpen] = React.useState(false);
  const locs = useQuery({ queryKey: ["lk-locs"], queryFn: () => get<any>("/m/r/locations?per_page=100&active=true") });
  const inv = useQuery({ queryKey: ["lk-inv"], queryFn: () => get<any>("/m/inventory?per_page=200"), enabled: open });
  const [f, setF] = React.useState({ from: "", to: "", variant: "", qty: "1" }); const [err, setErr] = React.useState("");
  return (
    <>
      <ListPage title="Stock transfers" description="Move inventory between storage locations." endpoint="/m/wms/transfers" queryKey="/m/wms/transfers" search={false} headerActions={can("warehouse.process") ? <Button onClick={() => setOpen(true)}>New transfer</Button> : null}
        columns={[{ key: "transfer_no", label: "Transfer" }, { key: "created_at", label: "Date", render: (r) => dateTime(r.created_at) }, { key: "from", label: "From" }, { key: "to", label: "To" }, { key: "items", label: "Items", render: (r) => r.items.map((i: any) => `${i.qty}× ${i.sku}`).join(", ") }]} />
      <Dialog open={open} onOpenChange={setOpen}><DialogContent title="Transfer stock"><div className="space-y-3">
        {["from", "to"].map((k) => <Field key={k} label={k === "from" ? "From location" : "To location"} htmlFor={k}><Select id={k} value={(f as any)[k]} onChange={(e) => setF({ ...f, [k]: e.target.value })}><option value="">Select…</option>{locs.data?.data.map((l: any) => <option key={l.id} value={l.id}>{l.code} — {l.name}</option>)}</Select></Field>)}
        <Field label="Item" htmlFor="it"><Select id="it" value={f.variant} onChange={(e) => setF({ ...f, variant: e.target.value })}><option value="">Select…</option>{inv.data?.data.filter((i: any) => i.inventory_method === "merchant").map((i: any) => <option key={i.variant_id} value={i.variant_id}>{i.sku} — {i.product}</option>)}</Select></Field>
        <Field label="Quantity" htmlFor="q"><Input id="q" type="number" min={1} value={f.qty} onChange={(e) => setF({ ...f, qty: e.target.value })} /></Field>
        {err && <p role="alert" className="text-sm text-destructive">{err}</p>}
        <div className="flex justify-end"><Button onClick={async () => { try { await post("/m/wms/transfers", { from_location_id: f.from, to_location_id: f.to, items: [{ variant_id: f.variant, qty: num(f.qty) }] }); toast.success("Stock moved"); setOpen(false); void qc.invalidateQueries(); } catch (e) { setErr((e as Error).message); } }}>Move stock</Button></div>
      </div></DialogContent></Dialog>
    </>
  );
}

function CycleCounts() {
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  const locs = useQuery({ queryKey: ["lk-locs"], queryFn: () => get<any>("/m/r/locations?per_page=100&active=true") });
  const q = useQuery({ queryKey: ["cycle-counts"], queryFn: () => get<any>("/m/wms/cycle-counts") });
  const [loc, setLoc] = React.useState(""); const [vals, setVals] = React.useState<Record<string, string>>({});
  const refresh = () => void qc.invalidateQueries({ queryKey: ["cycle-counts"] });
  return (
    <div className="space-y-4">
      {can("warehouse.create") && <Card><CardContent className="flex flex-wrap items-end gap-2 p-4"><Field label="Start a count at" htmlFor="cl"><Select id="cl" value={loc} onChange={(e) => setLoc(e.target.value)}><option value="">Select location…</option>{locs.data?.data.map((l: any) => <option key={l.id} value={l.id}>{l.code} — {l.name}</option>)}</Select></Field><Button disabled={!loc} onClick={() => run(() => post("/m/wms/cycle-counts", { location_id: loc }), "Count started", refresh)}>Start count</Button></CardContent></Card>}
      {q.isLoading ? <Spinner /> : (q.data?.data ?? []).map((c: any) => (
        <Card key={c.id}><CardContent className="p-4">
          <div className="mb-2 flex flex-wrap items-center justify-between gap-2"><div><span className="font-medium">{c.count_no}</span> <span className="text-sm text-muted-foreground">at {c.location}</span> <Badge>{c.status}</Badge></div>
            {c.status === "open" && can("warehouse.process") && <div className="flex gap-2"><Button size="sm" variant="outline" onClick={() => run(() => patch(`/m/wms/cycle-counts/${c.id}/lines`, { lines: Object.entries(vals).filter(([k, v]) => k.startsWith(c.id) && v !== "").map(([k, v]) => ({ variant_id: k.slice(c.id.length), counted_qty: num(v) })) }), "Counts saved", refresh)}>Save counts</Button>{can("warehouse.approve") && <Button size="sm" onClick={() => run(() => post(`/m/wms/cycle-counts/${c.id}/complete`, {}), "Count completed and stock adjusted", () => { refresh(); void qc.invalidateQueries(); })}>Complete & adjust</Button>}</div>}</div>
          <table className="w-full text-sm"><thead className="text-left text-xs uppercase text-muted-foreground"><tr><th>Item</th><th className="text-right">System</th><th className="text-right">Counted</th><th className="text-right">Variance</th></tr></thead><tbody className="divide-y">
            {c.lines.map((l: any) => <tr key={l.variant_id}><td className="py-1.5">{l.sku} <span className="text-muted-foreground">{l.name}</span></td><td className="text-right">{l.system_qty}</td><td className="text-right">{c.status === "open" ? <Input aria-label={`Counted ${l.sku}`} className="ml-auto h-8 w-20" type="number" min={0} defaultValue={l.counted_qty ?? ""} onChange={(e) => setVals({ ...vals, [c.id + l.variant_id]: e.target.value })} /> : l.counted_qty}</td><td className={`text-right ${l.variance ? "font-medium text-destructive" : ""}`}>{l.variance ?? "—"}</td></tr>)}</tbody></table>
        </CardContent></Card>
      ))}
    </div>
  );
}

export default function Wms() {
  return (
    <>
      <PageHeader title="Warehouse" description="Receiving, put-away, picking and packing, transfers and cycle counts for stock you keep yourself." />
      <Tabs defaultValue="receiving"><TabsList>{[["receiving", "Receiving"], ["putaway", "Put-away"], ["picking", "Picking & packing"], ["transfers", "Transfers"], ["counts", "Cycle counts"], ["locations", "Locations"]].map(([v, l]) => <TabsTrigger key={v} value={v}>{l}</TabsTrigger>)}</TabsList>
        <TabsContent value="receiving"><Receiving /></TabsContent><TabsContent value="putaway"><Putaway /></TabsContent><TabsContent value="picking"><Picking /></TabsContent><TabsContent value="transfers"><Transfers /></TabsContent><TabsContent value="counts"><CycleCounts /></TabsContent>
        <TabsContent value="locations"><ResourcePage embedded title="Locations" description="Storage locations" scope="m" name="locations" perm="warehouse" singular="location"
          fields={[{ name: "code", label: "Code", type: "text", required: true }, { name: "name", label: "Name", type: "text", required: true }, { name: "kind", label: "Kind", type: "select", required: true, defaultValue: "storage", options: [["storage", "Storage (sellable stock)"], ["receiving", "Receiving"], ["packing", "Packing"], ["staging", "Staging"]] }, { name: "active", label: "Active", type: "checkbox", defaultValue: true }]}
          columns={[{ key: "code", label: "Code" }, { key: "name", label: "Name" }, { key: "kind", label: "Kind", render: (r) => <Badge tone="gray">{r.kind}</Badge> }, { key: "active", label: "Status", render: (r) => <Badge>{r.active ? "active" : "inactive"}</Badge> }]} /></TabsContent>
      </Tabs>
    </>
  );
}
