import { createContext, useContext } from "react";
import type {
  LoginRequest,
  RegisterRequest,
  UserProfile,
} from "@/api/client";

export type AuthStatus =
  | "loading"
  | "authenticated"
  | "unauthenticated"
  | "expired";

export interface AuthContextValue {
  status: AuthStatus;
  user: UserProfile | null;
  login: (payload: LoginRequest) => Promise<UserProfile>;
  register: (payload: RegisterRequest) => Promise<UserProfile>;
  logout: () => Promise<void>;
  refreshSession: () => Promise<boolean>;
  clearExpiredNotice: () => void;
}

export const AuthContext = createContext<AuthContextValue | null>(null);

export function useAuth(): AuthContextValue {
  const ctx = useContext(AuthContext);
  if (!ctx) {
    throw new Error("useAuth must be used within an AuthProvider");
  }
  return ctx;
}
