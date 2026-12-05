import * as React from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { get, patch, post, del, put as _p } from "@/lib/api";
import { Badge, Button, Card, CardContent, ConfirmButton, Dialog, DialogContent, Field, Input, PageHeader, Select, Spinner, Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui";
import { RecordForm, ResourcePage } from "@/components/ResourcePage";
import { ListPage } from "@/components/ListPage";
import { toast } from "@/store/toast";
import { useAuth } from "@/store/auth";
import { dateOnly, peso, titleCase } from "@/lib/utils";
void _p;

const METHODS = ["cod", "gcash", "maya", "card", "bank_transfer"];
const NOTIFS = ["new_order", "payment", "low_stock", "purchase_order", "shipment", "refund"];

function StoreForm() {
  const qc = useQueryClient();
  const q = useQuery({ queryKey: ["m-store"], queryFn: () => get<any>("/m/store") });
  const me = useAuth((s) => s.me);
  if (q.isLoading) return <Spinner />;
  return (
    <Card><CardContent className="p-5">
      <p className="mb-4 text-sm text-muted-foreground">Your storefront is at <code>/s/{me?.tenant?.slug}</code>. {q.data.is_published ? <Badge tone="green">published</Badge> : <Badge tone="amber">not published</Badge>}</p>
      <RecordForm row={q.data} fields={[
        { name: "name", label: "Store name", type: "text", required: true }, { name: "tagline", label: "Tagline", type: "text" }, { name: "logo_url", label: "Logo", type: "image" }, { name: "banner_url", label: "Banner", type: "image" },
        { name: "description", label: "About the store", type: "textarea" }, { name: "contact_email", label: "Contact email", type: "text" }, { name: "phone", label: "Contact phone", type: "text" }, { name: "address", label: "Address", type: "text" },
        { name: "theme_color", label: "Brand color (hex)", type: "text", hint: "Example: #0f766e" }, { name: "policies", label: "Store policies (returns, shipping, warranty)", type: "textarea" },
        { name: "is_published", label: "Publish my store (visible to customers; requires an approved business)", type: "checkbox" },
      ]} onSubmit={async (p) => { await patch("/m/store", p); toast.success("Store saved"); void qc.invalidateQueries({ queryKey: ["m-store"] }); }} />
    </CardContent></Card>
  );
}

function BusinessForm() {
  const qc = useQueryClient();
  const q = useQuery({ queryKey: ["m-settings"], queryFn: () => get<any>("/m/settings") });
  const [methods, setMethods] = React.useState<string[] | null>(null);
  const [prefs, setPrefs] = React.useState<Record<string, boolean> | null>(null);
  if (q.isLoading) return <Spinner />;
  const m = methods ?? q.data.enabled_payment_methods; const n = prefs ?? q.data.notify_prefs;
  return (
    <Card><CardContent className="space-y-6 p-5">
      <RecordForm row={q.data} fields={[
        { name: "currency", label: "Currency (ISO code)", type: "text", required: true }, { name: "tax_name", label: "Tax name", type: "text", required: true }, { name: "tax_rate", label: "Tax rate (%)", type: "number", required: true, hint: "Nothing is hard-coded. Set the rate that applies to your business." },
        { name: "tax_inclusive", label: "Prices already include tax", type: "checkbox" }, { name: "fiscal_year_start_month", label: "Fiscal year starts (month 1-12)", type: "number" }, { name: "payment_terms_days", label: "Default supplier payment terms (days)", type: "number" },
        { name: "low_stock_default", label: "Default low-stock threshold", type: "number" },
        { name: "out_of_stock_behavior", label: "When an item is out of stock", type: "select", required: true, options: [["show_unavailable", "Show as unavailable"], ["hide", "Hide from the store"], ["backorder", "Allow backorders"]] },
        { name: "reservation_rule", label: "Reserve stock", type: "select", required: true, options: [["on_order", "As soon as the order is placed"], ["on_payment", "Only after payment"]] },
        { name: "auto_confirm_orders", label: "Auto-confirm cash-on-delivery orders when stock is available", type: "checkbox" },
        { name: "loyalty_points_per_peso", label: "Loyalty points earned per ₱1", type: "number" }, { name: "loyalty_peso_per_point", label: "Peso value of one point", type: "number" },
        { name: "bank_transfer_instructions", label: "Bank transfer instructions shown at checkout", type: "textarea" },
      ]} onSubmit={async (p) => { await patch("/m/settings", { ...p, enabled_payment_methods: m, notify_prefs: n }); toast.success("Settings saved"); void qc.invalidateQueries({ queryKey: ["m-settings"] }); }} />
      <fieldset className="space-y-2"><legend className="text-sm font-medium">Payment methods offered at checkout</legend>
        <p className="text-xs text-muted-foreground">GCash, Maya and card run in <strong>test mode</strong> (no real money) through a built-in sandbox. COD and bank transfer are recorded manually.</p>
        <div className="flex flex-wrap gap-4">{METHODS.map((x) => <label key={x} className="flex items-center gap-2 text-sm"><input type="checkbox" checked={m.includes(x)} onChange={(e) => setMethods(e.target.checked ? [...m, x] : m.filter((y: string) => y !== x))} />{titleCase(x)}</label>)}</div></fieldset>
      <fieldset className="space-y-2"><legend className="text-sm font-medium">In-app notifications</legend>
        <div className="flex flex-wrap gap-4">{NOTIFS.map((x) => <label key={x} className="flex items-center gap-2 text-sm"><input type="checkbox" checked={!!n[x]} onChange={(e) => setPrefs({ ...n, [x]: e.target.checked })} />{titleCase(x)}</label>)}</div>
        <p className="text-xs text-muted-foreground">Click “Save” above to apply payment and notification choices.</p></fieldset>
    </CardContent></Card>
  );
}

export default function Settings() {
  const can = useAuth((s) => s.can);
  return (
    <>
      <PageHeader title="Settings" description="Store profile, business preferences, shipping, and promotions. Saved per business." />
      <Tabs defaultValue="store"><TabsList>{[["store", "Store"], ["business", "Business & orders"], ["shipping", "Shipping"], ["promos", "Coupons"]].map(([v, l]) => <TabsTrigger key={v} value={v}>{l}</TabsTrigger>)}</TabsList>
        <TabsContent value="store">{can("settings.view") ? <StoreForm /> : null}</TabsContent>
        <TabsContent value="business">{can("settings.view") ? <BusinessForm /> : null}</TabsContent>
        <TabsContent value="shipping"><ResourcePage embedded title="Shipping options" scope="m" name="shipping-options" perm="settings" singular="shipping option"
          fields={[{ name: "name", label: "Name", type: "text", required: true }, { name: "kind", label: "Kind", type: "select", required: true, defaultValue: "standard", options: ["standard", "express", "same_day", "local", "pickup", "custom"].map((x) => [x, titleCase(x)] as [string, string]) }, { name: "fee", label: "Fee", type: "number", defaultValue: 0 }, { name: "free_over", label: "Free shipping above", type: "number" }, { name: "provider", label: "Courier / provider", type: "text" }, { name: "est_days", label: "Estimated days", type: "number" }, { name: "provinces", label: "Only deliver to provinces (comma separated)", type: "tags", hint: "Leave empty to deliver everywhere" }, { name: "active", label: "Active", type: "checkbox", defaultValue: true }]}
          columns={[{ key: "name", label: "Option" }, { key: "kind", label: "Kind", render: (r) => <Badge tone="gray">{r.kind}</Badge> }, { key: "fee", label: "Fee", align: "right", render: (r) => peso(r.fee) }, { key: "free_over", label: "Free over", align: "right", render: (r) => (r.free_over ? peso(r.free_over) : "—") }, { key: "est_days", label: "Days" }, { key: "active", label: "Status", render: (r) => <Badge>{r.active ? "active" : "off"}</Badge> }]} /></TabsContent>
        <TabsContent value="promos"><ResourcePage embedded title="Coupons" description="Validated on the server at checkout." scope="m" name="discounts" perm="promotions" singular="coupon"
          fields={[{ name: "code", label: "Code", type: "text", required: true }, { name: "name", label: "Name", type: "text", required: true }, { name: "kind", label: "Type", type: "select", required: true, options: [["percent", "Percent off"], ["fixed", "Fixed amount off"], ["free_shipping", "Free shipping"]] }, { name: "value", label: "Value", type: "number", defaultValue: 0 }, { name: "min_purchase", label: "Minimum purchase", type: "number", defaultValue: 0 }, { name: "usage_limit", label: "Usage limit", type: "number" }, { name: "starts_at", label: "Starts", type: "datetime" }, { name: "ends_at", label: "Ends", type: "datetime" }, { name: "product_id", label: "Only this product", type: "lookup", lookup: { endpoint: "/m/r/products", label: (r) => r.name } }, { name: "category_id", label: "Only this category", type: "lookup", lookup: { endpoint: "/m/r/categories", label: (r) => r.name } }, { name: "active", label: "Active", type: "checkbox", defaultValue: true }]}
          columns={[{ key: "code", label: "Code", render: (r) => <span className="font-mono font-medium">{r.code}</span> }, { key: "kind", label: "Type" }, { key: "value", label: "Value", align: "right" }, { key: "used_count", label: "Used", render: (r) => `${r.used_count}${r.usage_limit ? ` / ${r.usage_limit}` : ""}` }, { key: "ends_at", label: "Ends", render: (r) => dateOnly(r.ends_at) }, { key: "active", label: "Status", render: (r) => <Badge>{r.active ? "active" : "off"}</Badge> }]} /></TabsContent>
      </Tabs>
    </>
  );
}
void ListPage; void Field; void Input; void Select; void Button; void ConfirmButton; void Dialog; void DialogContent; void post; void del;
