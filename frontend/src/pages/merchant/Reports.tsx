import * as React from "react";
import { useQuery } from "@tanstack/react-query";
import { Download } from "lucide-react";
import { download, get, qs } from "@/lib/api";
import { Button, Card, CardContent, CardHeader, CardTitle, ErrorBox, Input, PageHeader, Select, Spinner, Stat } from "@/components/ui";
import { Chart } from "@/components/Chart";
import { toast } from "@/store/toast";
import { useAuth } from "@/store/auth";
import { num, peso, titleCase } from "@/lib/utils";

const REPORTS: Record<string, { label: string; money: string[]; perm?: string }> = {
  sales: { label: "Sales report", money: ["online_total", "pos_total", "discounts", "shipping", "tax", "total"] },
  pnl: { label: "Profit and loss", money: ["amount"], perm: "accounting.view" },
  payables: { label: "Supplier payables", money: ["amount", "paid", "balance"] },
  inventory: { label: "Inventory", money: ["unit_cost", "value"] },
  tax: { label: "Tax summary", money: ["sales_net", "output_tax", "input_tax", "net_tax"], perm: "accounting.view" },
  suppliers: { label: "Supplier analytics", money: ["total_cost", "outstanding"] },
};

export default function Reports() {
  const can = useAuth((s) => s.can);
  const available = Object.entries(REPORTS).filter(([, r]) => !r.perm || can(r.perm));
  const [name, setName] = React.useState(available[0]?.[0] ?? "sales");
  const [from, setFrom] = React.useState(""); const [to, setTo] = React.useState("");
  const q = useQuery({ queryKey: ["report", name, from, to], queryFn: () => get<any>(`/m/reports/${name}` + qs({ from, to })) });
  const meta = REPORTS[name];
  const fmt = (k: string, v: any) => meta.money.includes(k) ? peso(v) : typeof v === "boolean" ? (v ? "Yes" : "No") : (v ?? "—");
  return (
    <>
      <PageHeader title="Reports" description="Calculated from recorded orders, POS sales, payments, expenses and stock movements." actions={<Button variant="outline" onClick={() => download(`/m/reports/${name}` + qs({ from, to, format: "csv" }), `${name}-report.csv`).catch((e) => toast.error(e.message))}><Download className="h-4 w-4" />Export CSV</Button>} />
      <Card className="mb-4"><CardContent className="flex flex-wrap items-end gap-3 p-4">
        <div className="min-w-[200px]"><label className="mb-1 block text-xs font-medium" htmlFor="rn">Report</label><Select id="rn" value={name} onChange={(e) => setName(e.target.value)}>{available.map(([k, r]) => <option key={k} value={k}>{r.label}</option>)}</Select></div>
        <div><label className="mb-1 block text-xs font-medium" htmlFor="rf">From</label><Input id="rf" type="date" value={from} onChange={(e) => setFrom(e.target.value)} /></div>
        <div><label className="mb-1 block text-xs font-medium" htmlFor="rt">To</label><Input id="rt" type="date" value={to} onChange={(e) => setTo(e.target.value)} /></div>
      </CardContent></Card>
      {q.isLoading ? <Spinner /> : q.isError ? <ErrorBox error={q.error} retry={() => void q.refetch()} /> : (() => {
        const d = q.data;
        return (
          <div className="space-y-4">
            {name === "sales" && <div className="grid gap-4 lg:grid-cols-3"><Stat label="Total sales" value={peso(d.summary.total)} /><Card className="lg:col-span-2"><CardContent className="p-4"><Chart label="Sales by period" height={220} option={{ tooltip: { trigger: "axis" }, grid: { left: 50, right: 10, top: 10, bottom: 30 }, xAxis: { type: "category", data: d.rows.map((r: any) => String(r.period).slice(5)) }, yAxis: { type: "value" }, series: [{ name: "Online", type: "bar", stack: "s", data: d.rows.map((r: any) => num(r.online_total)) }, { name: "POS", type: "bar", stack: "s", data: d.rows.map((r: any) => num(r.pos_total)) }] }} /></CardContent></Card></div>}
            {name === "pnl" && <div className="grid grid-cols-2 gap-3 lg:grid-cols-4"><Stat label="Gross profit" value={peso(d.summary.gross_profit)} /><Stat label="Net profit (realized)" value={peso(d.summary.net_profit)} /><Stat label="Cost of goods" value={peso(d.summary.cogs)} /><p className="col-span-2 text-xs text-muted-foreground lg:col-span-1">{d.summary.note}</p></div>}
            {name === "payables" && <Stat label="Total owed to suppliers" value={peso(d.summary.total_owed)} />}
            {name === "inventory" && <Stat label="Stock value at cost" value={peso(d.summary.stock_value_at_cost)} />}
            {name === "tax" && <><Stat label="Net tax (output − input)" value={peso(d.summary.net_tax)} /><p className="text-xs text-muted-foreground">{d.summary.note}</p></>}
            <Card><CardHeader><CardTitle>{meta.label}</CardTitle></CardHeader><CardContent className="overflow-x-auto">
              {d.rows.length === 0 ? <p className="text-sm text-muted-foreground">No records for this period.</p> : <table className="w-full min-w-[560px] text-sm"><thead className="text-left text-xs uppercase text-muted-foreground"><tr>{d.columns.map((c: string) => <th key={c} className={`py-2 ${meta.money.includes(c) || ["qty", "on_hand", "reserved", "received", "issued"].includes(c) ? "text-right" : ""}`}>{titleCase(c)}</th>)}</tr></thead>
                <tbody className="divide-y">{d.rows.map((r: any, i: number) => <tr key={i}>{d.columns.map((c: string) => <td key={c} className={`py-2 ${meta.money.includes(c) ? "text-right tabular-nums" : ""}`}>{fmt(c, r[c])}</td>)}</tr>)}</tbody></table>}
            </CardContent></Card>
          </div>
        );
      })()}
    </>
  );
}
