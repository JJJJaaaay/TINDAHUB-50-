import * as React from "react";
import { Link, useNavigate } from "react-router-dom";
import { Boxes, Store, Truck, ShieldCheck } from "lucide-react";
import { useAuth, homeFor } from "@/store/auth";
import { Button, Card, CardContent, Input } from "@/components/ui";

export default function Landing() {
  const me = useAuth((s) => s.me); const navigate = useNavigate(); const [slug, setSlug] = React.useState("");
  return (
    <div className="min-h-screen bg-gradient-to-b from-accent/60 to-background">
      <header className="container flex h-16 items-center justify-between"><span className="flex items-center gap-2 text-lg font-semibold"><Store className="h-6 w-6 text-primary" aria-hidden />TindaHUB</span>
        <nav className="flex gap-2">{me ? <Button asChild><Link to={homeFor(me)}>{me.user.role === "customer" ? "My account" : "Open dashboard"}</Link></Button> : <><Button asChild variant="ghost"><Link to="/login">Log in</Link></Button><Button asChild><Link to="/register">Get started</Link></Button></>}</nav></header>
      <main className="container py-12 sm:py-20">
        <div className="mx-auto max-w-2xl text-center"><h1 className="text-3xl font-bold tracking-tight sm:text-5xl">Run your dropshipping business in one place</h1>
          <p className="mt-4 text-muted-foreground">Products, suppliers, orders, stock, payments and profit. Each business keeps its own private data on one shared platform.</p>
          <div className="mt-6 flex flex-wrap justify-center gap-3"><Button asChild size="lg"><Link to="/register?as=merchant">Start selling</Link></Button><Button asChild size="lg" variant="outline"><Link to="/register?as=supplier">Become a supplier</Link></Button></div>
          <form className="mx-auto mt-10 flex max-w-sm gap-2" onSubmit={(e) => { e.preventDefault(); if (slug.trim()) navigate(`/s/${slug.trim().toLowerCase()}`); }}><Input aria-label="Store link" placeholder="Shopping? Enter a store link" value={slug} onChange={(e) => setSlug(e.target.value)} /><Button type="submit" variant="secondary">Visit store</Button></form></div>
        <div className="mx-auto mt-16 grid max-w-4xl gap-4 sm:grid-cols-3">{[[Boxes, "Orders to suppliers", "Customer orders and supplier purchase orders stay separate but connected."], [Truck, "Tracking you control", "Suppliers and merchants enter tracking numbers and statuses. No fake live tracking."], [ShieldCheck, "Private by design", "Row-level security keeps every business's data apart."]].map(([Icon, t, d]: any) => <Card key={t}><CardContent className="space-y-2 p-5"><Icon className="h-6 w-6 text-primary" aria-hidden /><p className="font-medium">{t}</p><p className="text-sm text-muted-foreground">{d}</p></CardContent></Card>)}</div>
      </main>
    </div>
  );
}
