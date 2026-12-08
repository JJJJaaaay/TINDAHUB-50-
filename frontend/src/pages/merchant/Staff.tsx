import * as React from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { del, get, patch, post } from "@/lib/api";
import { Badge, Button, Card, CardContent, ConfirmButton, Dialog, DialogContent, Field, Input, PageHeader, Select, Spinner, Tabs, TabsContent, TabsList, TabsTrigger, Textarea } from "@/components/ui";
import { RecordForm } from "@/components/ResourcePage";
import { toast } from "@/store/toast";
import { useAuth } from "@/store/auth";
import { dateTime, titleCase } from "@/lib/utils";

function RoleEditor({ role, resources, actions, mine, onSaved }: { role: any | null; resources: string[]; actions: string[]; mine: string[]; onSaved: () => void }) {
  const [name, setName] = React.useState(role?.name ?? ""); const [desc, setDesc] = React.useState(role?.description ?? ""); const [perms, setPerms] = React.useState<string[]>(role?.permissions ?? []); const [err, setErr] = React.useState("");
  const toggle = (p: string) => setPerms((x) => x.includes(p) ? x.filter((y) => y !== p) : [...x, p]);
  return (
    <div className="space-y-3">
      <div className="grid gap-3 sm:grid-cols-2"><Field label="Role name" htmlFor="rn"><Input id="rn" value={name} onChange={(e) => setName(e.target.value)} /></Field><Field label="Description" htmlFor="rd"><Input id="rd" value={desc} onChange={(e) => setDesc(e.target.value)} /></Field></div>
      <div className="overflow-x-auto rounded-md border"><table className="w-full min-w-[520px] text-sm"><thead className="bg-muted/50 text-left text-xs uppercase text-muted-foreground"><tr><th className="p-2">Area</th>{actions.map((a) => <th key={a} className="p-2 text-center">{a}</th>)}</tr></thead>
        <tbody className="divide-y">{resources.map((r) => <tr key={r}><td className="p-2 font-medium">{titleCase(r)}</td>{actions.map((a) => { const code = `${r}.${a}`; return <td key={a} className="p-2 text-center"><input type="checkbox" aria-label={code} disabled={!mine.includes(code)} checked={perms.includes(code)} onChange={() => toggle(code)} /></td>; })}</tr>)}</tbody></table></div>
      {err && <p role="alert" className="text-sm text-destructive">{err}</p>}
      <div className="flex justify-end"><Button onClick={async () => { try { const body = { name, description: desc || null, permissions: perms }; if (role) await patch(`/m/roles/${role.id}`, body); else await post("/m/roles", body); toast.success("Role saved"); onSaved(); } catch (e) { setErr((e as Error).message); } }}>Save role</Button></div>
    </div>
  );
}

export default function Staff() {
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  const staff = useQuery({ queryKey: ["staff"], queryFn: () => get<any>("/m/staff") });
  const roles = useQuery({ queryKey: ["roles"], queryFn: () => get<any>("/m/roles") });
  const cat = useQuery({ queryKey: ["perm-catalog"], queryFn: () => get<any>("/m/permissions") });
  const [reset, setReset] = React.useState<any | null>(null); const [add, setAdd] = React.useState(false); const [roleEdit, setRoleEdit] = React.useState<any | "new" | null>(null);
  const refresh = () => { void qc.invalidateQueries({ queryKey: ["staff"] }); void qc.invalidateQueries({ queryKey: ["roles"] }); };
  return (
    <>
      <PageHeader title="Staff & roles" description="Staff accounts belong to your business. Permissions are enforced by the server on every request." />
      <Tabs defaultValue="staff"><TabsList><TabsTrigger value="staff">Staff</TabsTrigger><TabsTrigger value="roles">Roles & permissions</TabsTrigger></TabsList>
        <TabsContent value="staff"><Card><div className="flex justify-end border-b p-3">{can("staff.create") && <Button onClick={() => setAdd(true)}>Add staff</Button>}</div>
          {staff.isLoading ? <Spinner /> : <ul className="divide-y text-sm">{staff.data.data.map((s: any) => (
            <li key={s.id} className="flex flex-wrap items-center justify-between gap-2 p-3"><div><p className="font-medium">{s.full_name} {s.kind === "owner" && <Badge tone="purple">owner</Badge>}</p><p className="text-xs text-muted-foreground">{s.email} · last login {dateTime(s.last_login_at)}</p></div>
              <div className="flex flex-wrap items-center gap-2">{s.kind === "staff" && can("staff.edit") ? <><Select aria-label={`Role for ${s.full_name}`} className="w-44" value={s.role_id ?? ""} onChange={async (e) => { try { await patch(`/m/staff/${s.id}`, { role_id: e.target.value }); toast.success("Role changed"); refresh(); } catch (x) { toast.error((x as Error).message); } }}>{roles.data?.data.map((r: any) => <option key={r.id} value={r.id}>{r.name}</option>)}</Select><Badge>{s.status}</Badge><Button size="sm" variant="outline" onClick={async () => { await patch(`/m/staff/${s.id}`, { status: s.status === "active" ? "disabled" : "active" }); refresh(); }}>{s.status === "active" ? "Disable" : "Enable"}</Button><Button size="sm" variant="outline" onClick={() => setReset(s)}>Reset password</Button></> : <span className="text-muted-foreground">{s.role ?? "Full access"}</span>}</div></li>
          ))}</ul>}</Card></TabsContent>
        <TabsContent value="roles"><div className="mb-3 flex justify-end">{can("staff.create") && <Button onClick={() => setRoleEdit("new")}>New role</Button>}</div>
          <div className="grid gap-3 md:grid-cols-2">{roles.data?.data.map((r: any) => <Card key={r.id}><CardContent className="space-y-2 p-4"><div className="flex items-start justify-between"><div><p className="font-medium">{r.name}</p><p className="text-xs text-muted-foreground">{r.description}</p></div><Badge tone="gray">{r.members} staff</Badge></div><p className="text-xs text-muted-foreground">{r.permissions.length} permissions</p>
            <div className="flex gap-2">{can("staff.edit") && <Button size="sm" variant="outline" onClick={() => setRoleEdit(r)}>Edit permissions</Button>}{can("staff.delete") && <ConfirmButton title="Delete this role?" description="Roles that still have staff assigned cannot be deleted." onConfirm={async () => { try { await del(`/m/roles/${r.id}`); refresh(); } catch (e) { toast.error((e as Error).message); } }}>Delete</ConfirmButton>}</div></CardContent></Card>)}</div></TabsContent>
      </Tabs>
      <Dialog open={!!reset} onOpenChange={(o) => !o && setReset(null)}><DialogContent title={`Reset password for ${reset?.full_name ?? ""}`} description="Set a temporary password and share it securely. All of their sessions are logged out.">
        {reset && <RecordForm submitLabel="Reset password" fields={[{ name: "password", label: "New temporary password", type: "text", required: true }]} onSubmit={async (p) => { await post(`/m/staff/${reset.id}/reset-password`, p); toast.success("Password reset"); setReset(null); }} />}
      </DialogContent></Dialog>
      <Dialog open={add} onOpenChange={setAdd}><DialogContent title="Add staff account" description="Share the password securely. They can change it after logging in.">
        <RecordForm submitLabel="Create account" fields={[{ name: "full_name", label: "Full name", type: "text", required: true }, { name: "email", label: "Email", type: "text", required: true }, { name: "phone", label: "Phone", type: "text" }, { name: "password", label: "Temporary password (10+ characters, with a number)", type: "text", required: true }, { name: "role_id", label: "Role", type: "select", required: true, options: (roles.data?.data ?? []).map((r: any) => [r.id, r.name] as [string, string]) }]}
          onSubmit={async (p) => { await post("/m/staff", p); toast.success("Staff account created"); setAdd(false); refresh(); }} />
      </DialogContent></Dialog>
      <Dialog open={!!roleEdit} onOpenChange={(o) => !o && setRoleEdit(null)}><DialogContent wide title={roleEdit === "new" ? "New role" : `Edit ${roleEdit?.name ?? ""}`} description="You can only grant permissions that you have yourself.">
        {roleEdit && cat.data && <RoleEditor role={roleEdit === "new" ? null : roleEdit} resources={cat.data.resources} actions={cat.data.actions} mine={cat.data.yours} onSaved={() => { setRoleEdit(null); refresh(); }} />}
      </DialogContent></Dialog>
    </>
  );
}
void Textarea;
