import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";

export const cn = (...v: ClassValue[]) => twMerge(clsx(v));
export const num = (v: unknown): number => (v === null || v === undefined || v === "" ? 0 : Number(v));
export const peso = (v: unknown, currency = "PHP") =>
  new Intl.NumberFormat("en-PH", { style: "currency", currency }).format(num(v));
export const dateTime = (v?: string | null) => (v ? new Date(v).toLocaleString("en-PH", { dateStyle: "medium", timeStyle: "short" }) : "—");
export const dateOnly = (v?: string | null) => (v ? new Date(v).toLocaleDateString("en-PH", { dateStyle: "medium" }) : "—");
export const titleCase = (s: string) => s.replace(/_/g, " ").replace(/\b\w/g, (c) => c.toUpperCase());
export const slugify = (s: string) => s.toLowerCase().trim().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
