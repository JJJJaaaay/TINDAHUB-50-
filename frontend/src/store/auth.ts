import { create } from "zustand";

export interface Membership { id: string; name: string; slug: string; status: string; kind: string }
export interface Me {
  user: { id: string; email: string; full_name: string; role: "platform_admin" | "merchant_owner" | "staff" | "supplier" | "customer"; mfa_enabled: boolean };
  tenant: Membership | null;
  memberships: Membership[];
  permissions: string[];
  supplier: { id: string; status: string } | null;
  csrf_token: string;
  mfa_required: boolean;
  mfa_enrollment_required: boolean;
}

interface AuthState {
  me: Me | null;
  loaded: boolean;
  setMe: (me: Me | null) => void;
  can: (perm: string) => boolean;
}

export const useAuth = create<AuthState>((set, get) => ({
  me: null,
  loaded: false,
  setMe: (me) => set({ me, loaded: true }),
  can: (perm) => !!get().me?.permissions.includes(perm),
}));

export const homeFor = (me: Me | null): string => {
  if (!me) return "/login";
  switch (me.user.role) {
    case "platform_admin": return "/admin";
    case "supplier": return "/supplier";
    case "customer": return "/";
    default: return "/app";
  }
};
