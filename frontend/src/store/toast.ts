import { create } from "zustand";

export interface ToastItem { id: number; title: string; kind: "success" | "error" | "info" }
interface ToastState { items: ToastItem[]; push: (title: string, kind?: ToastItem["kind"]) => void; dismiss: (id: number) => void }
let seq = 1;

export const useToasts = create<ToastState>((set, get) => ({
  items: [],
  push: (title, kind = "info") => {
    const id = seq++;
    set({ items: [...get().items, { id, title, kind }] });
    setTimeout(() => get().dismiss(id), 5000);
  },
  dismiss: (id) => set({ items: get().items.filter((t) => t.id !== id) }),
}));

export const toast = {
  success: (m: string) => useToasts.getState().push(m, "success"),
  error: (m: string) => useToasts.getState().push(m, "error"),
  info: (m: string) => useToasts.getState().push(m, "info"),
};
