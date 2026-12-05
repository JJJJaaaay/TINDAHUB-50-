import { X } from "lucide-react";
import { useToasts } from "@/store/toast";
import { cn } from "@/lib/utils";

export function Toaster() {
  const { items, dismiss } = useToasts();
  return (
    <div aria-live="polite" className="pointer-events-none fixed bottom-4 right-4 z-[100] flex w-[min(92vw,22rem)] flex-col gap-2">
      {items.map((t) => (
        <div key={t.id} role="status" className={cn("pointer-events-auto flex items-start justify-between gap-3 rounded-md border bg-card p-3 text-sm shadow-lg", t.kind === "error" && "border-destructive/50", t.kind === "success" && "border-emerald-500/50")}>
          <span>{t.title}</span>
          <button aria-label="Dismiss" onClick={() => dismiss(t.id)} className="opacity-60 hover:opacity-100"><X className="h-4 w-4" /></button>
        </div>
      ))}
    </div>
  );
}
