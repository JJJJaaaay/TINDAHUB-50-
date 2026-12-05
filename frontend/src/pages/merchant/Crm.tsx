import * as React from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { get, patch, post } from "@/lib/api";
import { Badge, Button, Card, CardContent, Dialog, DialogContent, EmptyState, Field, Input, PageHeader, Spinner, Tabs, TabsContent, TabsList, TabsTrigger, Textarea } from "@/components/ui";
import { ListPage } from "@/components/ListPage";
import { ResourcePage, RecordForm } from "@/components/ResourcePage";
import { toast } from "@/store/toast";
import { useAuth } from "@/store/auth";
import { dateOnly, dateTime, num, peso } from "@/lib/utils";

function Contacts() {
  const [view, setView] = React.useState<any | null>(null);
  return (
    <>
      <ResourcePage embedded title="Contacts" scope="m" name="customers" perm="customers" singular="customer" noDelete
        fields={[{ name: "name", label: "Name", type: "text", required: true }, { name: "email", label: "Email", type: "text" }, { name: "phone", label: "Phone", type: "text" }, { name: "address", label: "Address", type: "text" }, { name: "tags", label: "Tags (comma separated)", type: "tags" }, { name: "notes", label: "Notes", type: "textarea" }, { name: "is_active", label: "Active", type: "checkbox", defaultValue: true }]}
        filters={[{ name: "source", label: "Source", type: "select", options: [["manual", "Manual"], ["storefront", "Storefront"], ["pos", "POS"]] }]}
        columns={[{ key: "name", label: "Name", render: (r) => <div><span className="font-medium">{r.name}</span><div className="text-xs text-muted-foreground">{r.email}</div></div> }, { key: "phone", label: "Phone" }, { key: "tags", label: "Tags", render: (r) => (r.tags ?? []).map((t: string) => <Badge key={t} tone="gray" className="mr-1">{t}</Badge>) }, { key: "source", label: "Source" }, { key: "loyalty_points", label: "Points", align: "right" }]}
        extraRowActions={(r) => <Button size="sm" variant="ghost" onClick={() => get(`/m/customers/${r.id}/history`).then(setView)}>Purchases</Button>} />
      <Dialog open={!!view} onOpenChange={(o) => !o && setView(null)}><DialogContent title={`Purchase history — ${view?.name ?? ""}`} wide>
        {view && <div className="space-y-3 text-sm"><p>Total spent <strong>{peso(view.total_spent)}</strong> · {view.orders.length} online orders · {view.pos_sales.length} POS sales · {view.loyalty_points} points</p>
          <ul className="divide-y rounded-md border">{view.orders.map((o: any) => <li key={o.id} className="flex justify-between gap-2 p-2"><span>{o.order_no} · {dateOnly(o.placed_at)}</span><span className="flex gap-2"><Badge>{o.status}</Badge>{peso(o.grand_total)}</span></li>)}{view.pos_sales.map((s: any) => <li key={s.id} className="flex justify-between p-2"><span>{s.receipt_no} · {dateOnly(s.created_at)} (POS)</span><span>{peso(s.grand_total)}</span></li>)}{view.orders.length + view.pos_sales.length === 0 && <li className="p-3 text-muted-foreground">No purchases yet.</li>}</ul></div>}
      </DialogContent></Dialog>
    </>
  );
}

function Segments() {
  const [members, setMembers] = React.useState<any | null>(null);
  return (
    <>
      <ResourcePage embedded title="Segments" scope="m" name="segments" perm="crm" singular="segment"
        fields={[{ name: "name", label: "Name", type: "text", required: true }, { name: "description", label: "Description", type: "text" }, { name: "criteria", label: "Criteria (JSON)", type: "json", hint: 'Supported: {"min_total_spent": 5000, "min_orders": 2, "tag": "vip", "inactive_days": 90, "source": "storefront"}' }]}
        columns={[{ key: "name", label: "Segment" }, { key: "description", label: "Description" }, { key: "criteria", label: "Criteria", render: (r) => <code className="text-xs">{JSON.stringify(r.criteria)}</code> }]}
        extraRowActions={(r) => <Button size="sm" variant="outline" onClick={() => get(`/m/crm/segments/${r.id}/members`).then((d) => setMembers({ ...d, name: r.name }))}>View members</Button>} />
      <Dialog open={!!members} onOpenChange={(o) => !o && setMembers(null)}><DialogContent title={`${members?.name ?? ""}: ${members?.count ?? 0} customers`} wide>
        <ul className="max-h-80 divide-y overflow-y-auto rounded-md border text-sm">{(members?.data ?? []).map((m: any) => <li key={m.id} className="flex justify-between p-2"><span>{m.name} <span className="text-muted-foreground">{m.email}</span></span><span>{peso(m.spent)} · {m.orders} orders</span></li>)}</ul>
      </DialogContent></Dialog>
    </>
  );
}

function Campaigns() {
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  return <ResourcePage embedded title="Campaigns" scope="m" name="campaigns" perm="crm" singular="campaign"
    fields={[{ name: "name", label: "Name", type: "text", required: true }, { name: "segment_id", label: "Audience (segment)", type: "lookup", lookup: { endpoint: "/m/r/segments", label: (r) => r.name }, hint: "Leave empty for all customers" },
      { name: "channel", label: "Channel", type: "select", required: true, defaultValue: "in_app", options: [["in_app", "In-app notification"], ["manual", "Manual (you send it yourself)"], ["email", "Email (needs an email service)"]] }, { name: "subject", label: "Subject", type: "text", required: true }, { name: "body", label: "Message", type: "textarea", required: true }]}
    columns={[{ key: "name", label: "Campaign" }, { key: "channel", label: "Channel", render: (r) => <Badge tone="gray">{r.channel}</Badge> }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }, { key: "recipients_count", label: "Recipients", align: "right" }, { key: "sent_at", label: "Sent", render: (r) => dateTime(r.sent_at) }]}
    extraRowActions={(r) => r.status === "draft" && can("crm.process") ? <Button size="sm" onClick={async () => { if (!window.confirm("Send this campaign now?")) return; try { const d = await post<any>(`/m/crm/campaigns/${r.id}/send`, {}); toast.success(`Sent to ${d.delivered} of ${d.audience} customers`); void qc.invalidateQueries(); } catch (e) { toast.error((e as Error).message); } }}>Send</Button> : null} canEditRow={(r) => r.status === "draft"} />;
}

function Inbox() {
  const qc = useQueryClient();
  const [open, setOpen] = React.useState<string | null>(null);
  const t = useQuery({ queryKey: ["thread", open], queryFn: () => get<any>(`/m/crm/threads/${open}`), enabled: !!open });
  const [reply, setReply] = React.useState("");
  const can = useAuth((s) => s.can);
  return (
    <>
      <ListPage title="Support inbox" description="Customer questions and messages." endpoint="/m/crm/threads" queryKey="/m/crm/threads" search={false} filters={[{ name: "status", label: "Status", type: "select", options: [["open", "Open"], ["pending", "Waiting on customer"], ["closed", "Closed"]] }]} onRowClick={(r) => setOpen(r.id)}
        columns={[{ key: "subject", label: "Subject", render: (r) => <span className="font-medium">{r.subject}</span> }, { key: "customer", label: "Customer", render: (r) => `${r.customer}${r.order_no ? ` · ${r.order_no}` : ""}` }, { key: "messages", label: "Msgs", align: "right" }, { key: "last_from", label: "Last from", render: (r) => r.last_from === "customer" ? <Badge tone="amber">customer</Badge> : "staff" }, { key: "status", label: "Status", render: (r) => <Badge>{r.status}</Badge> }, { key: "updated_at", label: "Updated", render: (r) => dateTime(r.updated_at) }]} />
      <Dialog open={!!open} onOpenChange={(o) => !o && setOpen(null)}><DialogContent title={t.data?.subject ?? "Conversation"} description={t.data ? `${t.data.customer} · ${t.data.email}` : undefined} wide>
        {t.isLoading ? <Spinner /> : t.data && <div className="space-y-3">
          <ul className="max-h-72 space-y-2 overflow-y-auto">{t.data.messages.map((m: any, i: number) => <li key={i} className={`max-w-[85%] rounded-lg p-3 text-sm ${m.from === "staff" ? "ml-auto bg-accent" : "bg-muted"}`}><p>{m.body}</p><p className="mt-1 text-xs text-muted-foreground">{m.from} · {dateTime(m.at)}</p></li>)}</ul>
          {can("crm.edit") && <><Textarea aria-label="Reply" value={reply} onChange={(e) => setReply(e.target.value)} placeholder="Write a reply…" /><div className="flex justify-between"><Button variant="outline" onClick={() => patch(`/m/crm/threads/${open}`, { status: "closed" }).then(() => { toast.success("Closed"); setOpen(null); void qc.invalidateQueries(); })}>Close conversation</Button><Button disabled={!reply.trim()} onClick={async () => { try { await post(`/m/crm/threads/${open}/reply`, { body: reply }); setReply(""); void qc.invalidateQueries(); } catch (e) { toast.error((e as Error).message); } }}>Send reply</Button></div></>}
        </div>}
      </DialogContent></Dialog>
    </>
  );
}

function Loyalty() {
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  const [row, setRow] = React.useState<any | null>(null);
  return (
    <>
      <ListPage title="Loyalty" description="Points are earned from completed orders and POS sales (rate set in CRM settings). Adjust manually for rewards or redemptions." endpoint="/m/crm/loyalty" queryKey="/m/crm/loyalty"
        columns={[{ key: "name", label: "Customer", render: (r) => <div>{r.name}<div className="text-xs text-muted-foreground">{r.email}</div></div> }, { key: "points", label: "Balance", align: "right" }, { key: "earned", label: "Earned", align: "right" }, { key: "redeemed", label: "Redeemed", align: "right" }]}
        rowActions={(r) => can("crm.process") ? <Button size="sm" variant="outline" onClick={() => setRow(r)}>Adjust</Button> : null} />
      <Dialog open={!!row} onOpenChange={(o) => !o && setRow(null)}><DialogContent title={`Adjust points — ${row?.name ?? ""}`}>{row && <RecordForm submitLabel="Apply" fields={[{ name: "points", label: "Points (negative to redeem)", type: "text", required: true }, { name: "reason", label: "Reason", type: "text", required: true }]} onSubmit={async (p) => { await post("/m/crm/loyalty/adjust", { customer_id: row.id, points: parseInt(String(p.points), 10), reason: p.reason }); toast.success("Points updated"); setRow(null); void qc.invalidateQueries(); }} />}</DialogContent></Dialog>
    </>
  );
}

function Automations() {
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  return <ResourcePage embedded title="Automations" description="Rules that run on their own when something happens, or on demand." scope="m" name="automations" perm="crm" singular="automation"
    fields={[{ name: "name", label: "Name", type: "text", required: true }, { name: "trigger_event", label: "When", type: "select", required: true, options: [["order_delivered", "An order is delivered"], ["new_customer", "A new customer joins"], ["low_stock", "An item runs low on stock"]] }, { name: "action", label: "Then", type: "select", required: true, options: [["award_points", "Award loyalty points"], ["add_tag", "Add a tag to the customer"], ["notify_owner", "Notify me"]] }, { name: "config", label: "Settings (JSON)", type: "json", hint: 'Examples: {"points": 50}, {"tag": "vip"}, {"message": "Check stock"}' }, { name: "active", label: "Active", type: "checkbox", defaultValue: true }]}
    columns={[{ key: "name", label: "Automation" }, { key: "rule", label: "Rule", render: (r) => `${r.trigger_event.replace(/_/g, " ")} → ${r.action.replace(/_/g, " ")}` }, { key: "run_count", label: "Runs", align: "right" }, { key: "last_run_at", label: "Last run", render: (r) => dateTime(r.last_run_at) }, { key: "active", label: "Status", render: (r) => <Badge>{r.active ? "active" : "paused"}</Badge> }]}
    extraRowActions={(r) => can("crm.process") && r.active ? <Button size="sm" variant="outline" onClick={async () => { if (!window.confirm("Run this automation now for all active customers?")) return; try { const d = await post<any>(`/m/crm/automations/${r.id}/run`, {}); toast.success(`Applied to ${d.affected}`); void qc.invalidateQueries(); } catch (e) { toast.error((e as Error).message); } }}>Run now</Button> : null} />;
}

export default function Crm() {
  return (
    <>
      <PageHeader title="Customers & CRM" description="Contacts, segments, campaigns, support inbox, loyalty and automations." />
      <Tabs defaultValue="contacts"><TabsList>{[["contacts", "Contacts"], ["segments", "Segments"], ["campaigns", "Campaigns"], ["inbox", "Support inbox"], ["loyalty", "Loyalty"], ["automations", "Automations"]].map(([v, l]) => <TabsTrigger key={v} value={v}>{l}</TabsTrigger>)}</TabsList>
        <TabsContent value="contacts"><Contacts /></TabsContent><TabsContent value="segments"><Segments /></TabsContent><TabsContent value="campaigns"><Campaigns /></TabsContent><TabsContent value="inbox"><Inbox /></TabsContent><TabsContent value="loyalty"><Loyalty /></TabsContent><TabsContent value="automations"><Automations /></TabsContent></Tabs>
    </>
  );
}
void EmptyState; void Field; void Input; void Card; void CardContent; void num;
