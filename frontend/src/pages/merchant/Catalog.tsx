import * as React from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { get, patch, post, put as _put } from "@/lib/api";
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Dialog, DialogContent, ErrorBox, Field, Input, PageHeader, Select, Spinner } from "@/components/ui";
import { ResourcePage, type FieldDef } from "@/components/ResourcePage";
import { ListPage } from "@/components/ListPage";
import { RecordForm } from "@/components/ResourcePage";
import { toast } from "@/store/toast";
import { useAuth } from "@/store/auth";
import { num, peso, slugify } from "@/lib/utils";
void _put;

export function Categories() {
  return <ResourcePage title="Categories" description="Organize products into your own categories." scope="m" name="categories" perm="products" singular="category"
    fields={[{ name: "name", label: "Name", type: "text", required: true }, { name: "slug", label: "URL slug", type: "text", required: true, hint: "Lowercase letters, numbers, dashes" }, { name: "parent_id", label: "Parent category", type: "lookup", lookup: { endpoint: "/m/r/categories", label: (r) => r.name } }, { name: "sort_order", label: "Sort order", type: "number", defaultValue: 0 }, { name: "active", label: "Visible in store", type: "checkbox", defaultValue: true }]}
    columns={[{ key: "name", label: "Name" }, { key: "slug", label: "Slug" }, { key: "sort_order", label: "Order" }, { key: "active", label: "Status", render: (r) => <Badge>{r.active ? "active" : "hidden"}</Badge> }]} />;
}

const productFields: FieldDef[] = [
  { name: "name", label: "Product name", type: "text", required: true },
  { name: "slug", label: "URL slug", type: "text", required: true, hint: "Used in the storefront link" },
  { name: "category_id", label: "Category", type: "lookup", lookup: { endpoint: "/m/r/categories", label: (r) => r.name } },
  { name: "status", label: "Status", type: "select", required: true, defaultValue: "draft", options: [["draft", "Draft"], ["active", "Active (visible in store)"], ["archived", "Archived"]] },
  { name: "inventory_method", label: "Inventory method", type: "select", required: true, defaultValue: "supplier", options: [["supplier", "Supplier-managed (dropship)"], ["merchant", "Merchant-managed (my own stock)"], ["none", "Not tracked"]], hint: "Supplier stock is what the supplier enters; it is not a live sync." },
  { name: "pricing_method", label: "Pricing method", type: "select", required: true, defaultValue: "manual", options: [["manual", "Manual selling price"], ["fixed_markup", "Fixed markup amount"], ["percent_markup", "Percentage markup"]] },
  { name: "markup_value", label: "Markup value", type: "number", defaultValue: 0, hint: "Amount or percent, depending on the method" },
  { name: "is_featured", label: "Featured on storefront", type: "checkbox" },
  { name: "description", label: "Description", type: "textarea" },
  { name: "image_urls", label: "Images", type: "images" },
  { name: "attributes", label: "Custom attributes (JSON)", type: "json", hint: 'Example: {"material": "silicone"}' },
];

export function Products() {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  return (
    <ResourcePage title="Products" description="Create products, then add variants, supplier costs, and selling prices." scope="m" name="products" perm="products" singular="product" fields={productFields}
      filters={[{ name: "status", label: "Status", type: "select", options: [["draft", "Draft"], ["active", "Active"], ["archived", "Archived"]] }, { name: "inventory_method", label: "Inventory", type: "select", options: [["supplier", "Supplier"], ["merchant", "Merchant"], ["none", "Not tracked"]] }]}
      headerExtra={can("products.edit") ? <Button variant="outline" onClick={async () => { try { const r = await post<{ variants_changed: number }>("/m/reprice", {}); toast.success(`${r.variants_changed} variant prices updated from supplier costs`); void qc.invalidateQueries(); } catch (e) { toast.error((e as Error).message); } }}>Recalculate marked-up prices</Button> : null}
      columns={[
        { key: "name", label: "Product", render: (r) => <Link className="font-medium text-primary hover:underline" to={`/app/products/${r.id}`} onClick={(e) => e.stopPropagation()}>{r.name}</Link> },
        { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> },
        { key: "inventory_method", label: "Inventory", render: (r) => <Badge tone="gray">{r.inventory_method}</Badge> },
        { key: "pricing_method", label: "Pricing", render: (r) => r.pricing_method === "manual" ? "Manual" : `${r.pricing_method === "fixed_markup" ? peso(r.markup_value) : `${num(r.markup_value)}%`} markup` },
        { key: "is_featured", label: "Featured", render: (r) => (r.is_featured ? "Yes" : "") },
      ]}
      extraRowActions={(r) => <Button size="sm" variant="outline" onClick={() => navigate(`/app/products/${r.id}`)}>Variants</Button>} />
  );
}

function SupplierLinks({ variant, onClose }: { variant: any; onClose: () => void }) {
  const [adding, setAdding] = React.useState(false);
  const sup = useQuery({ queryKey: ["lk-suppliers"], queryFn: () => get<any>("/m/suppliers") });
  const links = useQuery({ queryKey: ["links", variant.id], queryFn: () => get<any>(`/m/r/supplier-links?variant_id=${variant.id}&per_page=100`) });
  const qc = useQueryClient();
  const supplierId = (id: string) => sup.data?.data.find((s: any) => s.supplier_id === id);
  return (
    <div className="space-y-4">
      <p className="text-sm text-muted-foreground">Each supplier can have its own cost for this variant. The preferred supplier is used for dropship orders and profit calculations.</p>
      {links.isLoading ? <Spinner /> : links.data.data.length === 0 ? <p className="text-sm">No suppliers linked yet.</p> : (
        <ul className="divide-y rounded-md border text-sm">{links.data.data.map((l: any) => (
          <li key={l.id} className="flex items-center justify-between gap-2 p-3"><div><p className="font-medium">{supplierId(l.supplier_id)?.name ?? "Supplier"} {l.is_preferred && <Badge tone="green">preferred</Badge>}</p><p className="text-xs text-muted-foreground">Cost {peso(l.supplier_cost)}{l.supplier_stock != null ? ` · stock ${l.supplier_stock}` : ""}{l.lead_days != null ? ` · ${l.lead_days} day lead time` : ""}</p></div></li>
        ))}</ul>
      )}
      {adding ? (
        <RecordForm submitLabel="Link supplier" fields={[
          { name: "supplier_id", label: "Supplier", type: "select", required: true, options: (sup.data?.data ?? []).map((s: any) => [s.supplier_id, s.name] as [string, string]) },
          { name: "supplier_cost", label: "Supplier cost", type: "number", required: true },
          { name: "supplier_sku", label: "Supplier SKU", type: "text" }, { name: "supplier_stock", label: "Known supplier stock", type: "number", hint: "Leave blank if unknown" },
          { name: "lead_days", label: "Lead time (days)", type: "number" }, { name: "is_preferred", label: "Preferred supplier", type: "checkbox" },
        ]} onSubmit={async (p) => { await post("/m/r/supplier-links", { ...p, variant_id: variant.id }); toast.success("Supplier linked"); setAdding(false); void qc.invalidateQueries({ queryKey: ["links", variant.id] }); }} />
      ) : <div className="flex justify-between"><Button variant="outline" onClick={() => setAdding(true)}>Link a supplier</Button><Button onClick={onClose}>Done</Button></div>}
    </div>
  );
}

export function ProductDetail() {
  const { id = "" } = useParams();
  const q = useQuery({ queryKey: ["product", id], queryFn: () => get<any>(`/m/r/products/${id}`) });
  const [linkFor, setLinkFor] = React.useState<any | null>(null);
  if (q.isLoading) return <Spinner />;
  if (q.isError) return <ErrorBox error={q.error} />;
  const p = q.data;
  return (
    <>
      <PageHeader title={p.name} description={`${p.inventory_method} inventory · ${p.status}`} actions={<Button asChild variant="outline"><Link to="/app/products">All products</Link></Button>} />
      <ResourcePage embedded title="Variants" scope="m" name="variants" perm="products" singular="variant" fixed={{ product_id: id }}
        fields={[
          { name: "sku", label: "SKU", type: "text", required: true }, { name: "name", label: "Variant name", type: "text", required: true, defaultValue: "Default" },
          { name: "selling_price", label: "Selling price", type: "number", required: true }, { name: "cost_price", label: "Default cost", type: "number", defaultValue: 0, hint: "Used when no supplier cost is linked" },
          { name: "low_stock_threshold", label: "Low-stock threshold", type: "number" }, { name: "options", label: "Options (JSON)", type: "json", hint: 'Example: {"color": "Black", "size": "M"}' },
          { name: "image_url", label: "Image", type: "image" }, { name: "active", label: "Active", type: "checkbox", defaultValue: true },
        ]}
        columns={[
          { key: "sku", label: "SKU" }, { key: "name", label: "Variant" },
          { key: "selling_price", label: "Price", align: "right", render: (r) => peso(r.selling_price) }, { key: "cost_price", label: "Default cost", align: "right", render: (r) => peso(r.cost_price) },
          { key: "margin", label: "Est. profit", align: "right", render: (r) => <span title="Estimated: selling price minus default cost. Actual profit depends on fees, refunds and expenses.">{peso(num(r.selling_price) - num(r.cost_price))}</span> },
          { key: "active", label: "Status", render: (r) => <Badge>{r.active ? "active" : "inactive"}</Badge> },
        ]}
        extraRowActions={(r) => <Button size="sm" variant="outline" onClick={() => setLinkFor(r)}>Suppliers</Button>} />
      <Dialog open={!!linkFor} onOpenChange={(o) => !o && setLinkFor(null)}>
        <DialogContent title={`Suppliers for ${linkFor?.sku ?? ""}`} wide>{linkFor && <SupplierLinks variant={linkFor} onClose={() => setLinkFor(null)} />}</DialogContent>
      </Dialog>
      <Card className="mt-4"><CardHeader><CardTitle>Estimated vs. realized profit</CardTitle></CardHeader><CardContent className="text-sm text-muted-foreground">Estimated profit above uses the selling price and the current cost. Realized profit is on the Profit & Loss report, after refunds and business expenses.</CardContent></Card>
    </>
  );
}

export function Inventory() {
  const [adjust, setAdjust] = React.useState<any | null>(null);
  const [detail, setDetail] = React.useState<any | null>(null);
  const locs = useQuery({ queryKey: ["lk-locs"], queryFn: () => get<any>("/m/r/locations?per_page=100&active=true") });
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  const lowParam = typeof window !== "undefined" && new URLSearchParams(window.location.search).get("low") === "true";
  return (
    <>
      <ListPage title="Product & stock" description="Look up products, variants and stock levels. Supplier stock is what the supplier reported, not a live sync." endpoint="/m/inventory" queryKey="/m/inventory" search="SKU or product name"
        filters={[{ name: "low", label: "Stock", type: "select", options: [["true", "Low stock only"]] }]} fixed={lowParam ? { low: "true" } : undefined}
        columns={[
          { key: "sku", label: "SKU", render: (r) => <span className="font-medium">{r.sku}</span> },
          { key: "product", label: "Product", render: (r) => <div>{r.product}<div className="text-xs text-muted-foreground">{r.variant}</div></div> },
          { key: "inventory_method", label: "Method", render: (r) => <Badge tone="gray">{r.inventory_method}</Badge> },
          { key: "on_hand", label: "On hand", align: "right", render: (r) => r.inventory_method === "merchant" ? r.on_hand : "—" },
          { key: "reserved", label: "Reserved", align: "right", render: (r) => r.inventory_method === "merchant" ? r.reserved : "—" },
          { key: "available", label: "Available", align: "right", render: (r) => r.available === null ? "Not tracked" : <span className={r.low ? "font-semibold text-destructive" : ""}>{r.available}{r.low && " · low"}</span> },
          { key: "preferred_supplier", label: "Preferred supplier", render: (r) => r.preferred_supplier ? <div className="text-xs">{r.preferred_supplier.supplier}<div className="text-muted-foreground">cost {peso(r.preferred_supplier.cost)}{r.preferred_supplier.stock != null ? ` · stock ${r.preferred_supplier.stock}` : ""}</div></div> : "—" },
        ]}
        rowActions={(r) => <><Button size="sm" variant="ghost" onClick={() => get(`/m/inventory/${r.variant_id}`).then((d) => setDetail({ ...r, ...d }))}>History</Button>{r.inventory_method === "merchant" && can("inventory.process") && <Button size="sm" variant="outline" onClick={() => setAdjust(r)}>Adjust</Button>}</>} />
      <Dialog open={!!adjust} onOpenChange={(o) => !o && setAdjust(null)}>
        <DialogContent title={`Adjust stock — ${adjust?.sku ?? ""}`} description="Every change is recorded as a stock movement.">
          {adjust && <RecordForm submitLabel="Apply adjustment" fields={[
            { name: "location_id", label: "Location", type: "select", required: true, options: (locs.data?.data ?? []).map((l: any) => [l.id, `${l.code} — ${l.name}`] as [string, string]) },
            { name: "delta", label: "Change (use a negative number to remove)", type: "text", required: true }, { name: "note", label: "Note", type: "text" },
          ]} onSubmit={async (p) => { await post("/m/inventory/adjust", { variant_id: adjust.variant_id, location_id: p.location_id, delta: parseInt(String(p.delta), 10), note: p.note }); toast.success("Stock updated"); setAdjust(null); void qc.invalidateQueries({ queryKey: ["/m/inventory"] }); }} />}
        </DialogContent>
      </Dialog>
      <Dialog open={!!detail} onOpenChange={(o) => !o && setDetail(null)}>
        <DialogContent title={`Stock history — ${detail?.sku ?? ""}`} wide>
          {detail && <div className="grid gap-4 sm:grid-cols-2">
            <div><p className="mb-2 text-sm font-medium">By location</p><ul className="divide-y rounded-md border text-sm">{detail.locations.map((l: any) => <li key={l.location_id} className="flex justify-between p-2"><span>{l.code} <span className="text-muted-foreground">({l.kind})</span></span><span>{l.on_hand} on hand · {l.reserved} reserved</span></li>)}</ul></div>
            <div><p className="mb-2 text-sm font-medium">Recent movements</p><ul className="max-h-72 divide-y overflow-y-auto rounded-md border text-sm">{detail.movements.length === 0 ? <li className="p-2 text-muted-foreground">No movements yet</li> : detail.movements.map((m: any, i: number) => <li key={i} className="flex justify-between p-2"><span>{m.reason.replace(/_/g, " ")} · {m.location}</span><span className={m.delta < 0 ? "text-destructive" : "text-emerald-600"}>{m.delta > 0 ? "+" : ""}{m.delta}</span></li>)}</ul></div>
          </div>}
        </DialogContent>
      </Dialog>
    </>
  );
}

export function Suppliers() {
  const qc = useQueryClient();
  const [open, setOpen] = React.useState<"manual" | "link" | "catalog" | null>(null);
  const [cat, setCat] = React.useState<any | null>(null);
  const dir = useQuery({ queryKey: ["supplier-dir"], queryFn: () => get<any>("/m/supplier-directory"), enabled: open === "link" });
  const catalog = useQuery({ queryKey: ["supplier-cat", cat?.supplier_id], queryFn: () => get<any>(`/m/supplier-catalog/${cat.supplier_id}`), enabled: !!cat });
  const can = useAuth((s) => s.can);
  const refresh = () => void qc.invalidateQueries({ queryKey: ["/m/suppliers"] });
  return (
    <>
      <ListPage title="Suppliers" description="Individuals and businesses you buy from. Manual coordination works without any integration." endpoint="/m/suppliers" queryKey="/m/suppliers" search
        headerActions={can("suppliers.create") ? <><Button variant="outline" onClick={() => setOpen("link")}>Find registered supplier</Button><Button onClick={() => setOpen("manual")}>Add supplier</Button></> : null}
        columns={[
          { key: "name", label: "Supplier", render: (r) => <div><span className="font-medium">{r.name}</span><div className="text-xs text-muted-foreground">{r.supplier_type} · {r.kind}</div></div> },
          { key: "registered", label: "Account", render: (r) => <Badge tone={r.registered ? "blue" : "gray"}>{r.registered ? "registered" : "manual"}</Badge> },
          { key: "contact_name", label: "Contact", render: (r) => <div className="text-xs">{r.contact_name}<div className="text-muted-foreground">{r.email} {r.phone}</div></div> },
          { key: "linked_products", label: "Linked variants", align: "right" },
          { key: "payment_terms_days", label: "Terms", render: (r) => `${r.payment_terms_days} days` },
          { key: "owed", label: "We owe", align: "right", render: (r) => peso(r.owed) },
          { key: "is_active", label: "Status", render: (r) => <Badge>{r.is_active ? "active" : "disabled"}</Badge> },
        ]}
        rowActions={(r) => <>{r.registered && <Button size="sm" variant="ghost" onClick={() => setCat(r)}>Catalogue</Button>}{can("suppliers.edit") && <Button size="sm" variant="outline" onClick={async () => { try { await _patchSupplier(r.id, { is_active: !r.is_active }); toast.success(r.is_active ? "Supplier disabled" : "Supplier enabled"); refresh(); } catch (e) { toast.error((e as Error).message); } }}>{r.is_active ? "Disable" : "Enable"}</Button>}</>} />
      <Dialog open={open === "manual"} onOpenChange={(o) => !o && setOpen(null)}>
        <DialogContent title="Add supplier" description="For suppliers without a TindaHUB account, such as a local seller you message directly.">
          <RecordForm fields={[
            { name: "name", label: "Name", type: "text", required: true }, { name: "kind", label: "Type", type: "select", defaultValue: "business", options: [["business", "Business"], ["individual", "Individual"]] },
            { name: "supplier_type", label: "Supplier kind", type: "select", defaultValue: "other", options: ["manufacturer", "wholesaler", "distributor", "importer", "local", "individual", "other"].map((x) => [x, x] as [string, string]) },
            { name: "contact_name", label: "Contact person", type: "text" }, { name: "email", label: "Email", type: "text" }, { name: "phone", label: "Phone", type: "text" },
            { name: "address", label: "Address", type: "text" }, { name: "payment_terms_days", label: "Payment terms (days)", type: "number", defaultValue: 30 }, { name: "notes", label: "Notes", type: "textarea" },
          ]} onSubmit={async (p) => { await post("/m/suppliers", { ...p, payment_terms_days: p.payment_terms_days ? Number(p.payment_terms_days) : undefined }); toast.success("Supplier added"); setOpen(null); refresh(); }} />
        </DialogContent>
      </Dialog>
      <Dialog open={open === "link"} onOpenChange={(o) => !o && setOpen(null)}>
        <DialogContent title="Registered suppliers" description="Suppliers with an approved TindaHUB account. Linking lets them receive your purchase orders and update shipping." wide>
          {dir.isLoading ? <Spinner /> : <ul className="divide-y rounded-md border text-sm">{(dir.data?.data ?? []).map((s: any) => (
            <li key={s.id} className="flex items-center justify-between gap-2 p-3"><div><p className="font-medium">{s.name}</p><p className="text-xs text-muted-foreground">{s.supplier_type} · {s.kind}</p></div>
              {s.linked ? <Badge tone="green">linked</Badge> : <Button size="sm" onClick={async () => { try { await post("/m/suppliers/link", { supplier_id: s.id }); toast.success("Supplier linked"); setOpen(null); refresh(); } catch (e) { toast.error((e as Error).message); } }}>Link</Button>}</li>
          ))}{dir.data?.data.length === 0 && <li className="p-4 text-center text-muted-foreground">No approved suppliers yet.</li>}</ul>}
        </DialogContent>
      </Dialog>
      <Dialog open={!!cat} onOpenChange={(o) => !o && setCat(null)}>
        <DialogContent title={`${cat?.name ?? ""} catalogue`} wide>
          {catalog.isLoading ? <Spinner /> : <ul className="divide-y rounded-md border text-sm">{(catalog.data?.data ?? []).map((p: any) => <li key={p.id} className="flex justify-between gap-2 p-3"><span>{p.name}<span className="block text-xs text-muted-foreground">{p.sku}</span></span><span className="text-right">{peso(p.unit_cost)}<span className="block text-xs text-muted-foreground">stock {p.stock_qty}</span></span></li>)}</ul>}
        </DialogContent>
      </Dialog>
    </>
  );
}
const _patchSupplier = (id: string, body: object) => patch(`/m/suppliers/${id}`, body);
void slugify; void Field; void Input; void Select;
