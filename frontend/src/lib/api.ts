import { useAuth, type Me } from "@/store/auth";

export class ApiError extends Error {
  status: number;
  code: string;
  constructor(status: number, code: string, message: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

const BASE = "/api/v1";

export async function api<T = any>(method: string, path: string, body?: unknown): Promise<T> {
  const me = useAuth.getState().me;
  const headers: Record<string, string> = { Accept: "application/json" };
  if (body !== undefined) headers["Content-Type"] = "application/json";
  if (me?.csrf_token && method !== "GET") headers["X-CSRF-Token"] = me.csrf_token;
  const res = await fetch(BASE + path, { method, headers, credentials: "same-origin", body: body === undefined ? undefined : JSON.stringify(body) });
  if (res.status === 204) return undefined as T;
  const text = await res.text();
  let data: any = null;
  try { data = text ? JSON.parse(text) : null; } catch { data = null; }
  if (!res.ok) {
    if (res.status === 401 && path !== "/auth/me" && path !== "/auth/login") useAuth.getState().setMe(null);
    throw new ApiError(res.status, data?.error?.code ?? "error", data?.error?.message ?? `Request failed (${res.status})`);
  }
  return data as T;
}

export const get = <T = any>(path: string) => api<T>("GET", path);
export const post = <T = any>(path: string, body: unknown = {}) => api<T>("POST", path, body);
export const patch = <T = any>(path: string, body: unknown) => api<T>("PATCH", path, body);
export const put = <T = any>(path: string, body: unknown) => api<T>("PUT", path, body);
export const del = <T = any>(path: string) => api<T>("DELETE", path);

export function qs(params: Record<string, unknown>): string {
  const p = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== null && v !== "") p.set(k, String(v));
  const s = p.toString();
  return s ? `?${s}` : "";
}

export async function download(path: string, filename: string) {
  const res = await fetch(BASE + path, { credentials: "same-origin" });
  if (!res.ok) throw new ApiError(res.status, "error", "Download failed");
  const blob = await res.blob();
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url; a.download = filename; a.click();
  URL.revokeObjectURL(url);
}

export async function uploadImage(file: File): Promise<string> {
  const fd = new FormData();
  fd.append("file", file);
  const me = useAuth.getState().me;
  const res = await fetch(BASE + "/uploads", { method: "POST", body: fd, credentials: "same-origin", headers: me?.csrf_token ? { "X-CSRF-Token": me.csrf_token } : {} });
  const data = await res.json().catch(() => null);
  if (!res.ok) throw new ApiError(res.status, "error", data?.error?.message ?? "Upload failed");
  return data.url as string;
}

export async function loadMe(): Promise<Me | null> {
  try {
    const me = await get<Me>("/auth/me");
    useAuth.getState().setMe(me);
    return me;
  } catch {
    useAuth.getState().setMe(null);
    return null;
  }
}

export interface Page<T> { data: T[]; page: number; per_page: number; total: number }
