import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { get, post } from "@/lib/api";
import { Button, Card, EmptyState, ErrorBox, PageHeader, Spinner } from "@/components/ui";
import { dateTime } from "@/lib/utils";
import { ListPage } from "@/components/ListPage";
import { Badge } from "@/components/ui";

export function Notifications() {
  const qc = useQueryClient();
  const q = useQuery({ queryKey: ["notifications"], queryFn: () => get<{ data: any[]; unread: number }>("/me/notifications") });
  const read = useMutation({ mutationFn: () => post("/me/notifications/read"), onSuccess: () => { void qc.invalidateQueries({ queryKey: ["notifications"] }); void qc.invalidateQueries({ queryKey: ["notifications-count"] }); } });
  return (
    <>
      <PageHeader title="Notifications" description="Orders, payments, stock alerts, supplier and shipment updates." actions={<Button variant="outline" size="sm" disabled={!q.data?.unread} onClick={() => read.mutate()}>Mark all as read</Button>} />
      <Card>
        {q.isLoading ? <Spinner /> : q.isError ? <ErrorBox error={q.error} retry={() => void q.refetch()} /> : q.data!.data.length === 0 ? <EmptyState title="You're all caught up" hint="New activity will show up here." /> : (
          <ul className="divide-y">
            {q.data!.data.map((n) => (
              <li key={n.id} className="flex items-start justify-between gap-3 p-4">
                <div><p className={n.read_at ? "text-sm" : "text-sm font-semibold"}>{n.title}</p>{n.body && <p className="text-sm text-muted-foreground">{n.body}</p>}</div>
                <span className="shrink-0 text-xs text-muted-foreground">{dateTime(n.created_at)}</span>
              </li>
            ))}
          </ul>
        )}
      </Card>
    </>
  );
}

export function AuditPage({ endpoint }: { endpoint: string }) {
  return (
    <ListPage title="Audit trail" description="Who did what, and when. Passwords and secrets are never recorded." endpoint={endpoint} search="Search actor, resource or detail"
      filters={[{ name: "action", label: "Action starts with", type: "text" }, { name: "from", label: "From", type: "date" }, { name: "to", label: "To", type: "date" }]}
      columns={[
        { key: "at", label: "When", render: (r) => dateTime(r.at) },
        { key: "actor", label: "Actor", render: (r) => <div><div>{r.actor ?? "—"}</div><div className="text-xs text-muted-foreground">{r.actor_role}</div></div> },
        { key: "action", label: "Action", render: (r) => <Badge tone="gray">{r.action}</Badge> },
        { key: "resource_type", label: "Resource", render: (r) => <span className="text-xs">{r.resource_type}{r.resource_id ? ` · ${String(r.resource_id).slice(0, 8)}` : ""}</span> },
        { key: "tenant", label: "Business" },
        { key: "detail", label: "Detail", render: (r) => <code className="block max-w-xs truncate text-xs text-muted-foreground" title={JSON.stringify(r.detail)}>{JSON.stringify(r.detail)}</code> },
      ]} />
  );
}
