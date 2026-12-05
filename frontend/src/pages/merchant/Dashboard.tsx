import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router-dom";
import { get } from "@/lib/api";
import { Card, CardContent, CardHeader, CardTitle, ErrorBox, PageHeader, Spinner, Stat } from "@/components/ui";
import { Chart } from "@/components/Chart";
import { useAuth } from "@/store/auth";
import { num, peso, titleCase } from "@/lib/utils";

export default function Dashboard() {
  const me = useAuth((s) => s.me);
  const q = useQuery({ queryKey: ["m-dashboard"], queryFn: () => get<any>("/m/dashboard"), enabled: me?.tenant?.status === "active" });
  if (me?.tenant && me.tenant.status !== "active") return (
    <><PageHeader title="Dashboard" /><Card><CardContent className="p-6 text-sm">Your business account is <strong>{me.tenant.status}</strong>. {me.tenant.status === "pending" ? "A platform administrator needs to approve it before you can start selling. You will be notified." : "Please contact the platform administrator."}</CardContent></Card></>
  );
  if (q.isLoading) return <Spinner />;
  if (q.isError) return <ErrorBox error={q.error} retry={() => void q.refetch()} />;
  const d = q.data;
  const days: any[] = d.daily_sales;
  return (
    <>
      <PageHeader title="Dashboard" description={`Overview of ${me?.tenant?.name ?? "your business"}`} />
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <Stat label="Sales today" value={peso(d.sales_today)} />
        <Stat label="Sales (30 days)" value={peso(d.sales_30d)} hint={`${d.orders_30d} online orders`} />
        <Stat label="Supplier payables" value={peso(d.payables_due)} />
        <Stat label="Receivables" value={peso(d.receivables_due)} />
        <Stat label="Active products" value={d.products} />
        <Stat label="Low-stock items" value={<Link className={num(d.low_stock) ? "text-destructive" : ""} to="/app/inventory?low=true">{d.low_stock}</Link>} />
        <Stat label="Customers" value={d.customers} />
        <Stat label="Open support" value={<Link to="/app/crm">{d.open_support}</Link>} hint={`${d.pending_refunds} refunds waiting`} />
      </div>
      <div className="mt-4 grid gap-4 lg:grid-cols-3">
        <Card className="lg:col-span-2"><CardHeader><CardTitle>Sales, last 14 days</CardTitle></CardHeader><CardContent>
          <Chart label="Daily sales for the last 14 days" option={{ tooltip: { trigger: "axis" }, grid: { left: 48, right: 12, top: 12, bottom: 28 }, xAxis: { type: "category", data: days.map((x) => String(x.day).slice(5)) }, yAxis: { type: "value" }, series: [{ type: "line", smooth: true, areaStyle: { opacity: 0.12 }, data: days.map((x) => num(x.total)) }] }} />
        </CardContent></Card>
        <Card><CardHeader><CardTitle>Orders by status</CardTitle></CardHeader><CardContent>
          <Chart label="Orders by status" option={{ tooltip: {}, legend: { bottom: 0 }, series: [{ type: "pie", radius: ["45%", "70%"], data: Object.entries(d.orders_by_status).map(([k, v]) => ({ name: titleCase(k), value: v })) }] }} />
        </CardContent></Card>
      </div>
      <Card className="mt-4"><CardHeader><CardTitle>Top products (30 days)</CardTitle></CardHeader><CardContent>
        {d.top_products.length === 0 ? <p className="text-sm text-muted-foreground">No sales yet.</p> : (
          <ul className="divide-y text-sm">{d.top_products.map((p: any) => <li key={p.name} className="flex justify-between py-2"><span>{p.name} <span className="text-muted-foreground">× {p.qty}</span></span><span className="tabular-nums">{peso(p.revenue)}</span></li>)}</ul>
        )}
      </CardContent></Card>
    </>
  );
}
