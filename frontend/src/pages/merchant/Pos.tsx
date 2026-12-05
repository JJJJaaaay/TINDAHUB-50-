import * as React from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Minus, Plus, Trash2 } from "lucide-react";
import { get, post, qs } from "@/lib/api";
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Dialog, DialogContent, Field, Input, PageHeader, Select, Spinner } from "@/components/ui";
import { ListPage, useDebounced } from "@/components/ListPage";
import { toast } from "@/store/toast";
import { useAuth } from "@/store/auth";
import { dateTime, num, peso } from "@/lib/utils";

export function Pos() {
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  const [q, setQ] = React.useState(""); const dq = useDebounced(q);
  const products = useQuery({ queryKey: ["pos-products", dq], queryFn: () => get<any>("/m/pos/products" + qs({ q: dq })) });
  const customers = useQuery({ queryKey: ["lk-customers"], queryFn: () => get<any>("/m/r/customers?per_page=200") });
  const [cart, setCart] = React.useState<Record<string, { item: any; qty: number }>>({});
  const [method, setMethod] = React.useState("cash"); const [tendered, setTendered] = React.useState(""); const [customer, setCustomer] = React.useState(""); const [discount, setDiscount] = React.useState("");
  const [receipt, setReceipt] = React.useState<any | null>(null); const [busy, setBusy] = React.useState(false);
  const lines = Object.values(cart);
  const subtotal = lines.reduce((s, l) => s + num(l.item.price) * l.qty, 0);
  const total = Math.max(0, subtotal - num(discount));
  const add = (item: any, d = 1) => setCart((c) => { const cur = c[item.variant_id]?.qty ?? 0; const n = cur + d; if (n <= 0) { const { [item.variant_id]: _x, ...rest } = c; void _x; return rest; } if (item.available !== null && n > item.available) { toast.error(`Only ${item.available} in stock`); return c; } return { ...c, [item.variant_id]: { item, qty: n } }; });
  const checkout = async () => {
    setBusy(true);
    try {
      const r = await post<any>("/m/pos/sales", { items: lines.map((l) => ({ variant_id: l.item.variant_id, qty: l.qty })), payment_method: method, amount_tendered: method === "cash" ? tendered : total.toFixed(2), customer_id: customer || undefined, discount_amount: discount || undefined });
      setReceipt(r); setCart({}); setTendered(""); setDiscount(""); void qc.invalidateQueries({ queryKey: ["pos-products"] }); void qc.invalidateQueries({ queryKey: ["/m/pos/sales"] });
    } catch (e) { toast.error((e as Error).message); } finally { setBusy(false); }
  };
  if (!can("pos.process")) return <><PageHeader title="Point of sale" /><SalesHistory /></>;
  return (
    <>
      <PageHeader title="Point of sale" description="Record walk-in sales. Warehouse-managed stock is deducted immediately." />
      <div className="grid gap-4 lg:grid-cols-5">
        <Card className="lg:col-span-3"><CardContent className="space-y-3 p-4">
          <Input aria-label="Search products" placeholder="Scan or search SKU / name" value={q} onChange={(e) => setQ(e.target.value)} autoFocus />
          {products.isLoading ? <Spinner /> : <div className="grid max-h-[28rem] gap-2 overflow-y-auto sm:grid-cols-2">{products.data?.data.map((p: any) => (
            <button key={p.variant_id} disabled={p.available === 0} onClick={() => add(p)} className="rounded-md border p-3 text-left hover:bg-accent disabled:opacity-50"><p className="text-sm font-medium">{p.name}</p><p className="text-xs text-muted-foreground">{p.sku} · {p.variant}</p><p className="mt-1 flex justify-between text-sm"><span>{peso(p.price)}</span><span className={p.available === 0 ? "text-destructive" : "text-muted-foreground"}>{p.available === null ? "" : `${p.available} left`}</span></p></button>
          ))}{products.data?.data.length === 0 && <p className="col-span-2 p-6 text-center text-sm text-muted-foreground">No stocked products found. Supplier-fulfilled items are sold through online orders.</p>}</div>}
        </CardContent></Card>
        <Card className="lg:col-span-2"><CardHeader><CardTitle>Current sale</CardTitle></CardHeader><CardContent className="space-y-3">
          {lines.length === 0 ? <p className="text-sm text-muted-foreground">Add items from the list.</p> : <ul className="divide-y text-sm">{lines.map((l) => (
            <li key={l.item.variant_id} className="flex items-center justify-between gap-2 py-2"><span className="min-w-0 flex-1 truncate">{l.item.name}<span className="block text-xs text-muted-foreground">{peso(l.item.price)}</span></span>
              <span className="flex items-center gap-1"><Button size="icon" variant="outline" aria-label="Decrease" onClick={() => add(l.item, -1)}><Minus className="h-3 w-3" /></Button><span className="w-6 text-center tabular-nums">{l.qty}</span><Button size="icon" variant="outline" aria-label="Increase" onClick={() => add(l.item, 1)}><Plus className="h-3 w-3" /></Button></span>
              <span className="w-20 text-right tabular-nums">{peso(num(l.item.price) * l.qty)}</span><Button size="icon" variant="ghost" aria-label="Remove" onClick={() => add(l.item, -l.qty)}><Trash2 className="h-3.5 w-3.5" /></Button></li>))}</ul>}
          <div className="grid grid-cols-2 gap-2">
            <Field label="Customer" htmlFor="pc"><Select id="pc" value={customer} onChange={(e) => setCustomer(e.target.value)}><option value="">Walk-in</option>{customers.data?.data.map((c: any) => <option key={c.id} value={c.id}>{c.name}</option>)}</Select></Field>
            <Field label="Discount (₱)" htmlFor="pd"><Input id="pd" type="number" min={0} value={discount} onChange={(e) => setDiscount(e.target.value)} /></Field>
            <Field label="Payment" htmlFor="pm"><Select id="pm" value={method} onChange={(e) => setMethod(e.target.value)}>{["cash", "gcash", "maya", "card", "bank_transfer"].map((m) => <option key={m} value={m}>{m.replace("_", " ")}</option>)}</Select></Field>
            {method === "cash" && <Field label="Cash received" htmlFor="pt"><Input id="pt" type="number" value={tendered} onChange={(e) => setTendered(e.target.value)} /></Field>}
          </div>
          <div className="space-y-1 border-t pt-3 text-sm"><div className="flex justify-between"><span>Subtotal</span><span>{peso(subtotal)}</span></div>{method === "cash" && num(tendered) >= total && lines.length > 0 && <div className="flex justify-between text-muted-foreground"><span>Change</span><span>{peso(num(tendered) - total)}</span></div>}<div className="flex justify-between text-lg font-semibold"><span>Total</span><span>{peso(total)}</span></div></div>
          <Button className="w-full" size="lg" disabled={lines.length === 0 || (method === "cash" && num(tendered) < total)} loading={busy} onClick={checkout}>Charge {peso(total)}</Button>
        </CardContent></Card>
      </div>
      <Dialog open={!!receipt} onOpenChange={(o) => !o && setReceipt(null)}>
        <DialogContent title="Sale complete">{receipt && <div className="space-y-2 text-sm"><p className="font-mono">{receipt.receipt_no}</p><div className="flex justify-between"><span>Total</span><strong>{peso(receipt.total)}</strong></div><div className="flex justify-between"><span>Tendered</span><span>{peso(receipt.tendered)}</span></div><div className="flex justify-between"><span>Change</span><span>{peso(receipt.change)}</span></div><div className="flex justify-between text-muted-foreground"><span>Tax included/added</span><span>{peso(receipt.tax)}</span></div><div className="flex justify-end gap-2 pt-2"><Button variant="outline" onClick={() => window.print()}>Print</Button><Button onClick={() => setReceipt(null)}>New sale</Button></div></div>}</DialogContent>
      </Dialog>
      <div className="mt-8"><SalesHistory /></div>
    </>
  );
}

function SalesHistory() {
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  return <ListPage title="Recent POS sales" endpoint="/m/pos/sales" queryKey="/m/pos/sales" search={false} filters={[{ name: "from", label: "From", type: "date" }, { name: "to", label: "To", type: "date" }]}
    columns={[{ key: "receipt_no", label: "Receipt" }, { key: "created_at", label: "Time", render: (r) => dateTime(r.created_at) }, { key: "cashier", label: "Cashier" }, { key: "customer", label: "Customer", render: (r) => r.customer ?? "Walk-in" }, { key: "payment_method", label: "Method", render: (r) => <span className="uppercase">{r.payment_method}</span> }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }, { key: "grand_total", label: "Total", align: "right", render: (r) => peso(r.grand_total) }]}
    rowActions={(r) => r.status === "completed" && can("pos.approve") ? <Button size="sm" variant="outline" onClick={async () => { if (!window.confirm(`Void sale ${r.receipt_no}? Stock is returned and income reversed.`)) return; try { await post(`/m/pos/sales/${r.id}/void`, {}); toast.success("Sale voided"); void qc.invalidateQueries({ queryKey: ["/m/pos/sales"] }); } catch (e) { toast.error((e as Error).message); } }}>Void</Button> : null} />;
}
