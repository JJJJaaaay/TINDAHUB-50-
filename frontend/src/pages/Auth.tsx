import * as React from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { useForm } from "react-hook-form";
import { z } from "zod";
import { zodResolver } from "@hookform/resolvers/zod";
import { ShieldCheck, Store } from "lucide-react";
import { loadMe, post, api, get, del } from "@/lib/api";
import { homeFor, useAuth, type Me } from "@/store/auth";
import { Button, Card, CardContent, CardHeader, CardTitle, Field, Input, Select, Spinner } from "@/components/ui";
import { toast } from "@/store/toast";
import { slugify } from "@/lib/utils";

function Shell({ title, subtitle, children }: { title: string; subtitle?: string; children: React.ReactNode }) {
  return (
    <div className="flex min-h-screen items-center justify-center bg-gradient-to-br from-accent via-background to-background p-4">
      <div className="w-full max-w-md">
        <Link to="/" className="mb-5 flex items-center justify-center gap-2 text-lg font-semibold"><Store className="h-6 w-6 text-primary" aria-hidden />TindaHUB</Link>
        <Card><CardHeader><CardTitle className="text-xl">{title}</CardTitle>{subtitle && <p className="text-sm text-muted-foreground">{subtitle}</p>}</CardHeader><CardContent>{children}</CardContent></Card>
      </div>
    </div>
  );
}

const loginSchema = z.object({ email: z.string().email("Enter a valid email"), password: z.string().min(1, "Enter your password") });

export function Login() {
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const setMe = useAuth((s) => s.setMe);
  const [mfa, setMfa] = React.useState(false);
  const form = useForm({ resolver: zodResolver(loginSchema), defaultValues: { email: "", password: "" } });
  const { register, handleSubmit, formState: { errors, isSubmitting }, setError } = form;
  const go = (me: Me) => {
    if (me.mfa_required || me.mfa_enrollment_required) { navigate("/security"); return; }
    const next = params.get("next");
    navigate(next && next.startsWith("/") && !next.startsWith("//") ? next : homeFor(me), { replace: true });
  };
  const submit = handleSubmit(async (v) => {
    try {
      const me = await post<Me>("/auth/login", v);
      setMe(me);
      if (me.mfa_required) setMfa(true); else go(me);
    } catch (e) { setError("root", { message: (e as Error).message }); }
  });
  if (mfa) return <Shell title="Two-factor verification" subtitle="Enter the 6-digit code from your authenticator app, or a recovery code."><MfaVerify onDone={go} /></Shell>;
  return (
    <Shell title="Welcome back" subtitle="Log in to manage your business or your orders.">
      <form onSubmit={submit} className="space-y-4" noValidate>
        <Field label="Email" error={errors.email?.message} htmlFor="email"><Input id="email" type="email" autoComplete="username" {...register("email")} /></Field>
        <Field label="Password" error={errors.password?.message} htmlFor="password"><Input id="password" type="password" autoComplete="current-password" {...register("password")} /></Field>
        {errors.root?.message && <p role="alert" className="text-sm text-destructive">{errors.root.message}</p>}
        <Button type="submit" className="w-full" loading={isSubmitting}>Log in</Button>
        <p className="text-center text-sm text-muted-foreground">No account? <Link className="text-primary underline" to="/register">Register</Link></p>
      </form>
    </Shell>
  );
}

export function MfaVerify({ onDone }: { onDone: (me: Me) => void }) {
  const setMe = useAuth((s) => s.setMe);
  const [code, setCode] = React.useState("");
  const [err, setErr] = React.useState("");
  const [busy, setBusy] = React.useState(false);
  return (
    <form className="space-y-4" onSubmit={async (e) => {
      e.preventDefault(); setBusy(true); setErr("");
      try { const me = await post<Me>("/auth/mfa/verify", { code }); setMe(me); onDone(me); } catch (x) { setErr((x as Error).message); } finally { setBusy(false); }
    }}>
      <Field label="Authentication code" error={err} htmlFor="code"><Input id="code" inputMode="numeric" autoComplete="one-time-code" value={code} onChange={(e) => setCode(e.target.value)} /></Field>
      <Button type="submit" className="w-full" loading={busy}>Verify</Button>
    </form>
  );
}

const baseReg = { email: z.string().email("Enter a valid email"), password: z.string().min(10, "At least 10 characters").regex(/[0-9]/, "Include a number").regex(/[A-Za-z]/, "Include a letter"), full_name: z.string().trim().min(2, "Enter your name"), phone: z.string().optional() };
const regSchemas = {
  customer: z.object(baseReg),
  merchant: z.object({ ...baseReg, business_name: z.string().trim().min(2, "Enter your business name"), slug: z.string().min(3, "At least 3 characters").regex(/^[a-z0-9][a-z0-9-]*[a-z0-9]$/, "Lowercase letters, numbers and dashes") }),
  supplier: z.object({ ...baseReg, business_name: z.string().trim().min(2, "Enter the supplier name"), kind: z.enum(["business", "individual"]), supplier_type: z.string(), address: z.string().optional() }),
};

export function Register() {
  const [params] = useSearchParams();
  const initial = (params.get("as") as keyof typeof regSchemas) ?? "customer";
  const [kind, setKind] = React.useState<keyof typeof regSchemas>(["customer", "merchant", "supplier"].includes(initial) ? initial : "customer");
  const [done, setDone] = React.useState<string | null>(null);
  const form = useForm<any>({ resolver: zodResolver(regSchemas[kind] as any), defaultValues: { kind: "business", supplier_type: "wholesaler" } });
  const { register, handleSubmit, formState: { errors, isSubmitting }, setError, setValue, watch, reset } = form;
  React.useEffect(() => { reset({ kind: "business", supplier_type: "wholesaler" }); }, [kind, reset]);
  const submit = handleSubmit(async (v) => {
    try { const r = await post<{ message: string }>(`/auth/register-${kind}`, v); setDone(r.message); } catch (e) { setError("root", { message: (e as Error).message }); }
  });
  if (done) return <Shell title="You're registered"><p className="mb-4 text-sm">{done}</p><Button asChild className="w-full"><Link to="/login">Go to login</Link></Button></Shell>;
  const f = (name: string, label: string, props: React.InputHTMLAttributes<HTMLInputElement> = {}) => (
    <Field label={label} error={(errors as any)[name]?.message} htmlFor={name}><Input id={name} {...props} {...register(name)} /></Field>
  );
  return (
    <Shell title="Create your account" subtitle="Choose how you will use TindaHUB.">
      <div role="tablist" aria-label="Account type" className="mb-4 grid grid-cols-3 gap-1 rounded-lg bg-muted p-1 text-sm">
        {(["customer", "merchant", "supplier"] as const).map((k) => (
          <button key={k} role="tab" aria-selected={kind === k} onClick={() => setKind(k)} className={`rounded-md px-2 py-1.5 font-medium capitalize ${kind === k ? "bg-card shadow-sm" : "text-muted-foreground"}`}>{k === "merchant" ? "Business" : k}</button>
        ))}
      </div>
      <form onSubmit={submit} className="space-y-3" noValidate>
        {kind !== "customer" && f("business_name", kind === "merchant" ? "Business name" : "Supplier / company name")}
        {kind === "merchant" && (
          <Field label="Store link" error={(errors as any).slug?.message} hint="Customers shop at /s/your-store" htmlFor="slug">
            <Input id="slug" {...register("slug")} onFocus={() => { if (!watch("slug") && watch("business_name")) setValue("slug", slugify(watch("business_name"))); }} />
          </Field>
        )}
        {kind === "supplier" && (
          <div className="grid grid-cols-2 gap-3">
            <Field label="Type" htmlFor="kind"><Select id="kind" {...register("kind")}><option value="business">Business</option><option value="individual">Individual</option></Select></Field>
            <Field label="Supplier kind" htmlFor="supplier_type"><Select id="supplier_type" {...register("supplier_type")}>{["manufacturer", "wholesaler", "distributor", "importer", "local", "individual", "other"].map((o) => <option key={o} value={o}>{o}</option>)}</Select></Field>
          </div>
        )}
        {f("full_name", "Your full name")}
        {f("email", "Email", { type: "email", autoComplete: "username" })}
        {f("phone", "Mobile number (optional)", { type: "tel" })}
        {f("password", "Password", { type: "password", autoComplete: "new-password" })}
        {errors.root?.message && <p role="alert" className="text-sm text-destructive">{String(errors.root.message)}</p>}
        <Button type="submit" className="w-full" loading={isSubmitting}>Create account</Button>
        <p className="text-center text-sm text-muted-foreground">Already registered? <Link className="text-primary underline" to="/login">Log in</Link></p>
      </form>
    </Shell>
  );
}

export function Security() {
  const me = useAuth((s) => s.me);
  const setMe = useAuth((s) => s.setMe);
  const navigate = useNavigate();
  const [setup, setSetup] = React.useState<{ secret: string; otpauth_uri: string } | null>(null);
  const [codes, setCodes] = React.useState<string[] | null>(null);
  const [code, setCode] = React.useState("");
  const [err, setErr] = React.useState("");
  const [pw, setPw] = React.useState({ current: "", next: "", confirm: "" }); const [pwErr, setPwErr] = React.useState(""); const [pwBusy, setPwBusy] = React.useState(false);
  const [sessions, setSessions] = React.useState<any[] | null>(null);
  const [off, setOff] = React.useState({ password: "", code: "" }); const [offErr, setOffErr] = React.useState("");
  React.useEffect(() => { if (!me) void loadMe().then((m) => { if (!m) navigate("/login"); }); }, [me, navigate]);
  const loadSessions = React.useCallback(() => { get<any>("/auth/sessions").then((r) => setSessions(r.data)).catch(() => setSessions([])); }, []);
  React.useEffect(() => { if (me && !me.mfa_required && !me.mfa_enrollment_required) loadSessions(); }, [me, loadSessions]);
  if (!me) return <Spinner />;
  if (me.mfa_required) return <Shell title="Two-factor verification"><MfaVerify onDone={(m) => navigate(homeFor(m))} /></Shell>;
  const enrolling = me.mfa_enrollment_required;
  return (
    <Shell title="Account security" subtitle={enrolling ? "Platform administrators must enable two-factor authentication before continuing." : me.user.email}>
      <div className="space-y-8">
        <section aria-labelledby="mfa-h" className="space-y-3">
          <h2 id="mfa-h" className="text-sm font-semibold">Two-factor authentication</h2>
          {codes ? (
            <div className="space-y-3">
              <p className="text-sm">Two-factor authentication is on. Save these recovery codes somewhere safe. Each works once and they will not be shown again.</p>
              <pre className="rounded-md bg-muted p-3 text-sm">{codes.join("\n")}</pre>
              <Button className="w-full" onClick={async () => { const m = await loadMe(); navigate(homeFor(m)); }}>Continue</Button>
            </div>
          ) : me.user.mfa_enabled ? (
            <div className="space-y-3">
              <p className="flex items-center gap-2 text-sm"><ShieldCheck className="h-5 w-5 text-primary" />Enabled on your account.</p>
              {me.user.role !== "platform_admin" && (
                <form className="space-y-2" onSubmit={async (e) => { e.preventDefault(); setOffErr(""); try { await post("/auth/mfa/disable", off); toast.success("Two-factor authentication turned off"); const m = await loadMe(); if (m) setMe(m); } catch (x) { setOffErr((x as Error).message); } }}>
                  <p className="text-xs text-muted-foreground">To turn it off, confirm your password and a current code.</p>
                  <Field label="Password" htmlFor="off-pw"><Input id="off-pw" type="password" autoComplete="current-password" value={off.password} onChange={(e) => setOff({ ...off, password: e.target.value })} /></Field>
                  <Field label="Authenticator code" error={offErr} htmlFor="off-code"><Input id="off-code" inputMode="numeric" value={off.code} onChange={(e) => setOff({ ...off, code: e.target.value })} /></Field>
                  <Button type="submit" variant="outline" size="sm">Turn off</Button>
                </form>
              )}
            </div>
          ) : setup ? (
            <form className="space-y-3" onSubmit={async (e) => { e.preventDefault(); try { const r = await post<{ recovery_codes: string[] }>("/auth/mfa/enable", { code }); setCodes(r.recovery_codes); const m = await loadMe(); if (m) setMe(m); } catch (x) { setErr((x as Error).message); } }}>
              <p className="text-sm">Add this key to your authenticator app (manual entry), then enter the 6-digit code.</p>
              <code className="block break-all rounded-md bg-muted p-2 text-sm">{setup.secret}</code>
              <Field label="Code from app" error={err} htmlFor="c"><Input id="c" inputMode="numeric" value={code} onChange={(e) => setCode(e.target.value)} /></Field>
              <Button type="submit" className="w-full">Turn on two-factor</Button>
            </form>
          ) : (
            <Button className="w-full" onClick={async () => { try { setSetup(await post("/auth/mfa/setup")); } catch (x) { toast.error((x as Error).message); } }}>Set up authenticator app</Button>
          )}
        </section>
        {!enrolling && (
          <>
            <section aria-labelledby="pw-h" className="space-y-3">
              <h2 id="pw-h" className="text-sm font-semibold">Change password</h2>
              <form className="space-y-3" onSubmit={async (e) => {
                e.preventDefault(); setPwErr("");
                if (pw.next !== pw.confirm) { setPwErr("The new passwords do not match"); return; }
                setPwBusy(true);
                try { await post("/auth/change-password", { current_password: pw.current, new_password: pw.next }); toast.success("Password changed. Your other sessions were logged out."); setPw({ current: "", next: "", confirm: "" }); const m = await loadMe(); if (m) setMe(m); loadSessions(); } catch (x) { setPwErr((x as Error).message); } finally { setPwBusy(false); }
              }}>
                <Field label="Current password" htmlFor="pw-cur"><Input id="pw-cur" type="password" autoComplete="current-password" value={pw.current} onChange={(e) => setPw({ ...pw, current: e.target.value })} /></Field>
                <Field label="New password" hint="At least 10 characters with a letter and a number" htmlFor="pw-new"><Input id="pw-new" type="password" autoComplete="new-password" value={pw.next} onChange={(e) => setPw({ ...pw, next: e.target.value })} /></Field>
                <Field label="Confirm new password" error={pwErr} htmlFor="pw-conf"><Input id="pw-conf" type="password" autoComplete="new-password" value={pw.confirm} onChange={(e) => setPw({ ...pw, confirm: e.target.value })} /></Field>
                <Button type="submit" loading={pwBusy}>Change password</Button>
              </form>
            </section>
            <section aria-labelledby="ss-h" className="space-y-3">
              <h2 id="ss-h" className="text-sm font-semibold">Where you are logged in</h2>
              {sessions === null ? <Spinner /> : (
                <ul className="divide-y rounded-md border text-sm">
                  {sessions.map((s) => (
                    <li key={s.id} className="flex items-center justify-between gap-2 p-3">
                      <span className="min-w-0"><span className="block truncate">{s.user_agent ?? "Unknown device"}</span><span className="block text-xs text-muted-foreground">{s.ip ?? "unknown address"} · last active {new Date(s.last_seen_at).toLocaleString("en-PH")}</span></span>
                      {s.current ? <span className="text-xs font-medium text-primary">This device</span> : <Button size="sm" variant="outline" onClick={async () => { try { await del(`/auth/sessions/${s.id}`); loadSessions(); } catch (x) { toast.error((x as Error).message); } }}>Log out</Button>}
                    </li>
                  ))}
                </ul>
              )}
            </section>
            <Button variant="ghost" className="w-full" onClick={() => navigate(homeFor(me))}>Back</Button>
          </>
        )}
      </div>
    </Shell>
  );
}
void api; void get;
