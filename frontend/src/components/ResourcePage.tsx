import * as React from "react";
import { useForm } from "react-hook-form";
import { z } from "zod";
import { zodResolver } from "@hookform/resolvers/zod";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Pencil, Plus, Trash2 } from "lucide-react";
import { del, get, patch, post, uploadImage, ApiError } from "@/lib/api";
import { useAuth } from "@/store/auth";
import { toast } from "@/store/toast";
import { Button, ConfirmButton, Dialog, DialogContent, Field, Input, Select, Textarea } from "@/components/ui";
import { ListPage, type Col, type Filter } from "@/components/ListPage";

export interface FieldDef {
  name: string; label: string; required?: boolean; hint?: string; options?: [string, string][]; defaultValue?: unknown; readOnlyOnEdit?: boolean; createOnly?: boolean;
  type: "text" | "number" | "textarea" | "select" | "checkbox" | "date" | "datetime" | "tags" | "json" | "lookup" | "image" | "images";
  lookup?: { endpoint: string; label: (r: any) => string };
}

function schemaFor(fields: FieldDef[], editing: boolean) {
  const shape: Record<string, z.ZodTypeAny> = {};
  for (const f of fields) {
    if (editing && f.createOnly) continue;
    if (f.type === "checkbox") { shape[f.name] = z.boolean().optional(); continue; }
    let s: z.ZodTypeAny = z.string().max(10000);
    if (f.type === "number") s = z.string().refine((v) => v === "" || (!Number.isNaN(Number(v)) && Number(v) >= 0), "Enter a valid number");
    if (f.type === "json") s = z.string().refine((v) => { if (!v) return true; try { JSON.parse(v); return true; } catch { return false; } }, "Must be valid JSON");
    if (f.type === "images" || f.type === "tags") s = z.string();
    shape[f.name] = f.required ? (s as z.ZodString).refine((v) => String(v).trim().length > 0, `${f.label} is required`) : s.optional();
  }
  return z.object(shape);
}

function toForm(fields: FieldDef[], row?: any): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const f of fields) {
    const v = row?.[f.name];
    if (f.type === "checkbox") out[f.name] = row ? !!v : (f.defaultValue as boolean) ?? false;
    else if (f.type === "tags" || f.type === "images") out[f.name] = Array.isArray(v) ? v.join(f.type === "tags" ? ", " : "\n") : "";
    else if (f.type === "json") out[f.name] = v !== undefined && v !== null ? JSON.stringify(v) : "{}";
    else if (f.type === "datetime") out[f.name] = v ? String(v).slice(0, 16) : "";
    else if (f.type === "date") out[f.name] = v ? String(v).slice(0, 10) : "";
    else out[f.name] = v === null || v === undefined ? (f.defaultValue !== undefined && !row ? String(f.defaultValue) : "") : String(v);
  }
  return out;
}

function toPayload(fields: FieldDef[], values: Record<string, any>, editing: boolean) {
  const out: Record<string, unknown> = {};
  for (const f of fields) {
    if (editing && (f.createOnly || f.readOnlyOnEdit)) continue;
    const v = values[f.name];
    if (f.type === "checkbox") out[f.name] = !!v;
    else if (f.type === "tags") out[f.name] = String(v ?? "").split(",").map((s) => s.trim()).filter(Boolean);
    else if (f.type === "images") out[f.name] = String(v ?? "").split("\n").map((s) => s.trim()).filter(Boolean);
    else if (f.type === "json") out[f.name] = v ? JSON.parse(v) : {};
    else if (f.type === "datetime") out[f.name] = v ? new Date(v).toISOString() : null;
    else if (v === "" || v === undefined) { if (editing) out[f.name] = null; }
    else out[f.name] = v;
  }
  return out;
}

function LookupSelect({ f, reg }: { f: FieldDef; reg: any }) {
  const q = useQuery({ queryKey: ["lookup", f.lookup!.endpoint], queryFn: () => get<any>(f.lookup!.endpoint + (f.lookup!.endpoint.includes("?") ? "&" : "?") + "per_page=200") });
  const rows: any[] = q.data?.data ?? [];
  return (
    <Select id={f.name} {...reg}>
      <option value="">{q.isLoading ? "Loading…" : "Select…"}</option>
      {rows.map((r) => <option key={r.id} value={r.id}>{f.lookup!.label(r)}</option>)}
    </Select>
  );
}

function ImageInput({ f, value, onChange, multiple }: { f: FieldDef; value: string; onChange: (v: string) => void; multiple: boolean }) {
  const [busy, setBusy] = React.useState(false);
  const urls = value ? value.split("\n").filter(Boolean) : [];
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap gap-2">{urls.map((u) => <img key={u} src={u} alt="" className="h-16 w-16 rounded-md border object-cover" />)}</div>
      <Input id={f.name} type="file" accept="image/png,image/jpeg,image/gif,image/webp" disabled={busy} onChange={async (e) => {
        const file = e.target.files?.[0]; if (!file) return;
        setBusy(true);
        try { const url = await uploadImage(file); onChange(multiple ? [...urls, url].join("\n") : url); } catch (err) { toast.error((err as Error).message); } finally { setBusy(false); e.target.value = ""; }
      }} />
      {urls.length > 0 && <Button type="button" size="sm" variant="ghost" onClick={() => onChange("")}>Remove {multiple ? "all images" : "image"}</Button>}
    </div>
  );
}

export function RecordForm({ fields, row, onSubmit, submitLabel = "Save" }: { fields: FieldDef[]; row?: any; onSubmit: (payload: Record<string, unknown>) => Promise<void>; submitLabel?: string }) {
  const editing = !!row;
  const form = useForm({ resolver: zodResolver(schemaFor(fields, editing)), defaultValues: toForm(fields, row) as any });
  const { register, handleSubmit, formState: { errors, isSubmitting }, setValue, watch, setError } = form;
  const submit = handleSubmit(async (values) => {
    try { await onSubmit(toPayload(fields, values, editing)); } catch (e) { setError("root", { message: (e as Error).message }); }
  });
  return (
    <form onSubmit={submit} className="space-y-4" noValidate>
      <div className="grid gap-4 sm:grid-cols-2">
        {fields.filter((f) => !(editing && f.createOnly)).map((f) => {
          const err = (errors as any)[f.name]?.message as string | undefined;
          const full = f.type === "textarea" || f.type === "json" || f.type === "images" || f.type === "image";
          const dis = editing && f.readOnlyOnEdit;
          return (
            <div key={f.name} className={full ? "sm:col-span-2" : ""}>
              {f.type === "checkbox" ? (
                <label className="flex items-center gap-2 pt-6 text-sm"><input type="checkbox" className="h-4 w-4 rounded border-input accent-[hsl(var(--primary))]" {...register(f.name)} />{f.label}</label>
              ) : (
                <Field label={f.label + (f.required ? " *" : "")} error={err} hint={f.hint} htmlFor={f.name}>
                  {f.type === "textarea" ? <Textarea id={f.name} {...register(f.name)} /> :
                    f.type === "json" ? <Textarea id={f.name} className="font-mono text-xs" {...register(f.name)} /> :
                    f.type === "select" ? <Select id={f.name} disabled={dis} {...register(f.name)}>{!f.required && <option value="">—</option>}{f.options?.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</Select> :
                    f.type === "lookup" ? <LookupSelect f={f} reg={register(f.name)} /> :
                    f.type === "image" || f.type === "images" ? <ImageInput f={f} multiple={f.type === "images"} value={String(watch(f.name) ?? "")} onChange={(v) => setValue(f.name, v, { shouldDirty: true })} /> :
                    <Input id={f.name} disabled={dis} type={f.type === "number" ? "number" : f.type === "date" ? "date" : f.type === "datetime" ? "datetime-local" : "text"} step={f.type === "number" ? "any" : undefined} {...register(f.name)} />}
                </Field>
              )}
            </div>
          );
        })}
      </div>
      {(errors as any).root?.message && <p role="alert" className="text-sm text-destructive">{(errors as any).root.message}</p>}
      <div className="flex justify-end"><Button type="submit" loading={isSubmitting}>{submitLabel}</Button></div>
    </form>
  );
}

interface ResourceProps {
  title: string; description?: string; scope: "m" | "s" | "a" | "c"; name: string; perm?: string; fields: FieldDef[]; columns: Col[]; filters?: Filter[];
  noCreate?: boolean; noDelete?: boolean; noEdit?: boolean; singular?: string; fixed?: Record<string, unknown>; extraRowActions?: (row: any) => React.ReactNode; canEditRow?: (row: any) => boolean; embedded?: boolean; headerExtra?: React.ReactNode;
}

export function ResourcePage({ title, description, scope, name, perm, fields, columns, filters, noCreate, noDelete, noEdit, singular = "record", fixed, extraRowActions, canEditRow, embedded, headerExtra }: ResourceProps) {
  const base = `/${scope}/r/${name}`;
  const qc = useQueryClient();
  const can = useAuth((s) => s.can);
  const allow = (a: string) => scope !== "m" || !perm || can(`${perm}.${a}`);
  const [editing, setEditing] = React.useState<any | null>(null);
  const [open, setOpen] = React.useState(false);
  const refresh = () => qc.invalidateQueries({ queryKey: [base] });
  const remove = useMutation({ mutationFn: (id: string) => del(`${base}/${id}`), onSuccess: () => { toast.success("Deleted"); void refresh(); }, onError: (e: ApiError) => toast.error(e.message) });
  const save = async (payload: Record<string, unknown>) => {
    if (editing) await patch(`${base}/${editing.id}`, payload); else await post(base, { ...payload, ...fixed });
    toast.success(editing ? "Changes saved" : `${singular[0].toUpperCase()}${singular.slice(1)} created`);
    setOpen(false); setEditing(null); void refresh();
  };
  const header = (
    <>
      {headerExtra}
      {!noCreate && allow("create") && <Button onClick={() => { setEditing(null); setOpen(true); }}><Plus className="h-4 w-4" />Add {singular}</Button>}
    </>
  );
  return (
    <>
      <ListPage title={title} description={description} endpoint={base} columns={columns} filters={filters} headerActions={header} fixed={fixed} embedded={embedded}
        rowActions={(row) => (
          <>
            {extraRowActions?.(row)}
            {!noEdit && allow("edit") && (canEditRow?.(row) ?? true) && <Button size="sm" variant="outline" aria-label={`Edit ${singular}`} onClick={() => { setEditing(row); setOpen(true); }}><Pencil className="h-3.5 w-3.5" />Edit</Button>}
            {!noDelete && allow("delete") && <ConfirmButton title={`Delete this ${singular}?`} description="This cannot be undone. Records used elsewhere cannot be deleted." onConfirm={() => remove.mutate(row.id)}><Trash2 className="h-3.5 w-3.5" /><span className="sr-only">Delete</span></ConfirmButton>}
          </>
        )} />
      <Dialog open={open} onOpenChange={(o) => { setOpen(o); if (!o) setEditing(null); }}>
        <DialogContent title={editing ? `Edit ${singular}` : `New ${singular}`} wide={fields.length > 6}>
          {open && <RecordForm fields={fields} row={editing ?? undefined} onSubmit={save} />}
        </DialogContent>
      </Dialog>
    </>
  );
}
