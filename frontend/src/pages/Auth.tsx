import * as React from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { useForm } from "react-hook-form";
import { z } from "zod";
import { zodResolver } from "@hookform/resolvers/zod";
import { ShieldCheck, Store } from "lucide-react";
import { loadMe, post, api, get } from "@/lib/api";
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
  React.useEffect(() => { if (!me) void loadMe().then((m) => { if (!m) navigate("/login"); }); }, [me, navigate]);
  if (!me) return <Spinner />;
  if (me.mfa_required) return <Shell title="Two-factor verification"><MfaVerify onDone={(m) => navigate(homeFor(m))} /></Shell>;
  return (
    <Shell title="Account security" subtitle={me.mfa_enrollment_required ? "Platform administrators must enable two-factor authentication before continuing." : "Protect your account with an authenticator app."}>
      {codes ? (
        <div className="space-y-3">
          <p className="text-sm">Two-factor authentication is on. Save these recovery codes somewhere safe. Each works once and they will not be shown again.</p>
          <pre className="rounded-md bg-muted p-3 text-sm">{codes.join("\n")}</pre>
          <Button className="w-full" onClick={async () => { const m = await loadMe(); navigate(homeFor(m)); }}>Continue</Button>
        </div>
      ) : me.user.mfa_enabled ? (
        <p className="flex items-center gap-2 text-sm"><ShieldCheck className="h-5 w-5 text-primary" />Two-factor authentication is enabled on your account.</p>
      ) : setup ? (
        <form className="space-y-3" onSubmit={async (e) => { e.preventDefault(); try { const r = await post<{ recovery_codes: string[] }>("/auth/mfa/enable", { code }); setCodes(r.recovery_codes); setMe({ ...me, user: { ...me.user, mfa_enabled: true }, mfa_enrollment_required: false }); } catch (x) { setErr((x as Error).message); } }}>
          <p className="text-sm">Add this key to your authenticator app (manual entry), then enter the 6-digit code.</p>
          <code className="block break-all rounded-md bg-muted p-2 text-sm">{setup.secret}</code>
          <Field label="Code from app" error={err} htmlFor="c"><Input id="c" inputMode="numeric" value={code} onChange={(e) => setCode(e.target.value)} /></Field>
          <Button type="submit" className="w-full">Turn on two-factor</Button>
        </form>
      ) : (
        <Button className="w-full" onClick={async () => { try { setSetup(await post("/auth/mfa/setup")); } catch (x) { toast.error((x as Error).message); } }}>Set up authenticator app</Button>
      )}
      {!me.mfa_enrollment_required && !codes && <Button variant="ghost" className="mt-3 w-full" onClick={() => navigate(homeFor(me))}>Back</Button>}
    </Shell>
  );
}
void api; void get;
