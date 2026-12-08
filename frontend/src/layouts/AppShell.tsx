import * as React from "react";
import { NavLink, Outlet, useNavigate } from "react-router-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Bell, LogOut, Menu, ShieldCheck, Store, X, type LucideIcon } from "lucide-react";
import { get, post } from "@/lib/api";
import { homeFor, useAuth } from "@/store/auth";
import { Badge, Button } from "@/components/ui";
import { cn, titleCase } from "@/lib/utils";

export interface NavItem { to: string; label: string; icon: LucideIcon; perm?: string; end?: boolean }
export interface NavSection { title?: string; items: NavItem[] }

export function AppShell({ brand, nav, notifPath }: { brand: string; nav: NavSection[]; notifPath: string }) {
  const [open, setOpen] = React.useState(false);
  const me = useAuth((s) => s.me);
  const can = useAuth((s) => s.can);
  const setMe = useAuth((s) => s.setMe);
  const navigate = useNavigate();
  const qc = useQueryClient();
  const notif = useQuery({ queryKey: ["notifications-count"], queryFn: () => get<{ unread: number }>("/me/notifications"), refetchInterval: 60000 });
  const logout = async () => { try { await post("/auth/logout"); } finally { setMe(null); qc.clear(); navigate("/login"); } };
  const visible = nav.map((s) => ({ ...s, items: s.items.filter((i) => !i.perm || can(i.perm)) })).filter((s) => s.items.length > 0);
  const sidebar = (
    <nav aria-label="Main" className="flex h-full flex-col gap-4 overflow-y-auto p-3">
      {visible.map((s, i) => (
        <div key={i}>
          {s.title && <p className="px-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">{s.title}</p>}
          <ul className="space-y-0.5">
            {s.items.map((it) => (
              <li key={it.to}>
                <NavLink to={it.to} end={it.end} onClick={() => setOpen(false)} className={({ isActive }) => cn("flex items-center gap-2.5 rounded-md px-3 py-2 text-sm font-medium text-muted-foreground hover:bg-accent hover:text-accent-foreground", isActive && "bg-accent text-accent-foreground")}>
                  <it.icon className="h-4 w-4 shrink-0" aria-hidden />{it.label}
                </NavLink>
              </li>
            ))}
          </ul>
        </div>
      ))}
    </nav>
  );
  return (
    <div className="flex min-h-screen">
      <aside className="sticky top-0 hidden h-screen w-60 shrink-0 border-r bg-card lg:block">
        <div className="flex h-14 items-center gap-2 border-b px-4 font-semibold"><Store className="h-5 w-5 text-primary" aria-hidden />{brand}</div>
        <div className="h-[calc(100%-3.5rem)]">{sidebar}</div>
      </aside>
      {open && (
        <div className="fixed inset-0 z-40 lg:hidden" role="dialog" aria-modal="true" aria-label="Navigation">
          <div className="absolute inset-0 bg-black/50" onClick={() => setOpen(false)} />
          <div className="absolute left-0 top-0 h-full w-64 bg-card shadow-xl">
            <div className="flex h-14 items-center justify-between border-b px-4 font-semibold"><span>{brand}</span><button aria-label="Close menu" onClick={() => setOpen(false)}><X className="h-5 w-5" /></button></div>
            <div className="h-[calc(100%-3.5rem)]">{sidebar}</div>
          </div>
        </div>
      )}
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="sticky top-0 z-30 flex h-14 items-center justify-between gap-3 border-b bg-card/95 px-3 backdrop-blur sm:px-5">
          <div className="flex items-center gap-2">
            <Button variant="ghost" size="icon" className="lg:hidden" aria-label="Open menu" onClick={() => setOpen(true)}><Menu className="h-5 w-5" /></Button>
            {me?.tenant && <span className="hidden text-sm font-medium sm:inline">{me.tenant.name}</span>}
            {me?.tenant && me.tenant.status !== "active" && <Badge>{me.tenant.status}</Badge>}
          </div>
          <div className="flex items-center gap-2">
            <Button variant="ghost" size="icon" onClick={() => navigate(notifPath)} className="relative">
              <Bell className="h-5 w-5" aria-hidden /><span className="sr-only">Notifications{notif.data?.unread ? `, ${notif.data.unread} unread` : ""}</span>
              {!!notif.data?.unread && <span aria-hidden className="absolute right-1 top-1 flex h-4 min-w-4 items-center justify-center rounded-full bg-destructive px-1 text-[10px] text-white">{notif.data.unread}</span>}
            </Button>
            <div className="hidden text-right text-xs leading-tight sm:block"><div className="font-medium">{me?.user.full_name}</div><div className="text-muted-foreground">{me && titleCase(me.user.role)}</div></div>
            <Button asChild variant="ghost" size="sm"><NavLink to="/security"><ShieldCheck className="h-4 w-4" /><span className="hidden md:inline">Security</span></NavLink></Button>
            <Button variant="outline" size="sm" onClick={logout}><LogOut className="h-4 w-4" /><span className="hidden sm:inline">Log out</span></Button>
          </div>
        </header>
        <main className="flex-1 p-3 sm:p-6"><Outlet /></main>
      </div>
    </div>
  );
}

export function RequireRole({ roles, children }: { roles: string[]; children: React.ReactNode }) {
  const me = useAuth((s) => s.me);
  const loaded = useAuth((s) => s.loaded);
  const navigate = useNavigate();
  React.useEffect(() => {
    if (!loaded) return;
    if (!me) navigate(`/login?next=${encodeURIComponent(window.location.pathname)}`, { replace: true });
    else if (me.mfa_required || me.mfa_enrollment_required) navigate("/security", { replace: true });
    else if (!roles.includes(me.user.role)) navigate(homeFor(me), { replace: true });
  }, [me, loaded, roles, navigate]);
  if (!loaded || !me || !roles.includes(me.user.role) || me.mfa_required || me.mfa_enrollment_required) return <div className="p-10 text-center text-sm text-muted-foreground">Loading…</div>;
  return <>{children}</>;
}
