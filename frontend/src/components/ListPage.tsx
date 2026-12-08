import * as React from "react";
import { useQuery } from "@tanstack/react-query";
import { Download } from "lucide-react";
import type { ColumnDef } from "@tanstack/react-table";
import { download, get, qs, type Page } from "@/lib/api";
import { DataTable } from "@/components/DataTable";
import { Button, Card, EmptyState, ErrorBox, Input, PageHeader, Pagination, Select, Spinner } from "@/components/ui";
import { toast } from "@/store/toast";

export interface Col { key: string; label: string; render?: (row: any) => React.ReactNode; align?: "right"; sortable?: boolean }
export interface Filter { name: string; label: string; type: "text" | "select" | "date"; options?: [string, string][] }

export function useDebounced<T>(value: T, ms = 300) {
  const [v, setV] = React.useState(value);
  React.useEffect(() => { const t = setTimeout(() => setV(value), ms); return () => clearTimeout(t); }, [value, ms]);
  return v;
}

export function toColumns(cols: Col[]): ColumnDef<any, any>[] {
  return cols.map((c) => ({
    id: c.key,
    header: c.label,
    accessorFn: (row: any) => row[c.key],
    enableSorting: c.sortable ?? false,
    cell: ({ row, getValue }) => <div className={c.align === "right" ? "text-right tabular-nums" : ""}>{c.render ? c.render(row.original) : (getValue() ?? "—") as React.ReactNode}</div>,
  }));
}

interface Props {
  title: string; description?: string; endpoint: string; columns: Col[]; filters?: Filter[]; search?: boolean | string;
  headerActions?: React.ReactNode; onRowClick?: (row: any) => void; rowActions?: (row: any, refetch: () => void) => React.ReactNode;
  csv?: string; queryKey?: string; fixed?: Record<string, unknown>; embedded?: boolean; emptyHint?: string; perPage?: number;
}

export function ListPage({ title, description, endpoint, columns, filters = [], search = true, headerActions, onRowClick, rowActions, csv, queryKey, fixed, embedded, emptyHint, perPage }: Props) {
  const [page, setPage] = React.useState(1);
  const [q, setQ] = React.useState("");
  const [vals, setVals] = React.useState<Record<string, string>>({});
  const dq = useDebounced(q);
  const params = { page, per_page: perPage, q: dq, ...vals, ...fixed };
  const query = useQuery({ queryKey: [queryKey ?? endpoint, params], queryFn: () => get<Page<any> & { data: any[] }>(endpoint + qs(params)), placeholderData: (p) => p });
  const cols = React.useMemo(() => {
    const base = toColumns(columns);
    if (!rowActions) return base;
    return [...base, { id: "_actions", header: "", cell: ({ row }: any) => <div className="flex justify-end gap-2" onClick={(e) => e.stopPropagation()}>{rowActions(row.original, () => void query.refetch())}</div> } as ColumnDef<any, any>];
  }, [columns, rowActions, query]);
  const rows = query.data?.data ?? [];
  const Wrapper: React.ElementType = embedded ? "div" : React.Fragment;
  return (
    <Wrapper>
      {!embedded && <PageHeader title={title} description={description} actions={<>{csv && <Button variant="outline" size="sm" onClick={() => download(csv + qs({ ...vals, format: "csv" }), `${title}.csv`).catch((e) => toast.error(e.message))}><Download className="h-4 w-4" />Export CSV</Button>}{headerActions}</>} />}
      {embedded && headerActions && <div className="mb-3 flex flex-wrap items-center justify-end gap-2">{headerActions}</div>}
      <Card>
        {(search || filters.length > 0) && (
          <div className="flex flex-wrap items-end gap-3 border-b p-3">
            {search && <div className="min-w-[180px] flex-1"><Input aria-label="Search" placeholder={typeof search === "string" ? search : "Search…"} value={q} onChange={(e) => { setQ(e.target.value); setPage(1); }} /></div>}
            {filters.map((f) => (
              <div key={f.name} className="min-w-[140px]">
                {f.type === "select" ? (
                  <Select aria-label={f.label} value={vals[f.name] ?? ""} onChange={(e) => { setVals({ ...vals, [f.name]: e.target.value }); setPage(1); }}>
                    <option value="">{f.label}: all</option>
                    {f.options?.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
                  </Select>
                ) : (
                  <Input aria-label={f.label} type={f.type === "date" ? "date" : "text"} title={f.label} placeholder={f.label} value={vals[f.name] ?? ""} onChange={(e) => { setVals({ ...vals, [f.name]: e.target.value }); setPage(1); }} />
                )}
              </div>
            ))}
          </div>
        )}
        {query.isLoading ? <Spinner /> : query.isError ? <ErrorBox error={query.error} retry={() => void query.refetch()} /> : rows.length === 0 ? <EmptyState title="Nothing here yet" hint={emptyHint ?? "No records match your filters."} /> : (
          <>
            <DataTable columns={cols} data={rows} onRowClick={onRowClick} caption={title} />
            {query.data?.total !== undefined && <Pagination page={query.data.page ?? 1} perPage={query.data.per_page ?? 25} total={query.data.total} onPage={setPage} />}
          </>
        )}
      </Card>
    </Wrapper>
  );
}
