import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import {
  API_BASE_URL,
  apiClient,
  clearSession,
  getCsrfToken,
  refreshAccessToken,
  setSessionFromAuthResponse,
  subscribeSession,
  toApiError,
  type LoginRequest,
  type RegisterRequest,
  type UserProfile,
} from "@/api/client";
import { AuthContext, type AuthStatus } from "./auth-context";

export function AuthProvider({ children }: { children: ReactNode }) {
  const [status, setStatus] = useState<AuthStatus>("loading");
  const [user, setUser] = useState<UserProfile | null>(null);

  useEffect(() => {
    const unsubscribe = subscribeSession((event) => {
      if (event.type === "updated") {
        setUser(event.session.user);
        setStatus("authenticated");
      } else {
        setUser(null);
        setStatus(event.expired ? "expired" : "unauthenticated");
      }
    });

    let active = true;
    void refreshAccessToken().then((auth) => {
      if (!active) {
        return;
      }
      if (auth) {
        setUser(auth.user);
        setStatus("authenticated");
      } else {
        setUser(null);
        setStatus("unauthenticated");
      }
    });

    return () => {
      active = false;
      unsubscribe();
    };
  }, []);

  const login = useCallback(async (payload: LoginRequest) => {
    const { data, error, response } = await apiClient.POST("/auth/login", {
      body: payload,
    });
    if (error || !data) {
      throw toApiError(error, response);
    }
    setSessionFromAuthResponse(data);
    return data.user;
  }, []);

  const register = useCallback(async (payload: RegisterRequest) => {
    const { data, error, response } = await apiClient.POST("/auth/register", {
      body: payload,
    });
    if (error || !data) {
      throw toApiError(error, response);
    }
    setSessionFromAuthResponse(data);
    return data.user;
  }, []);

  const logout = useCallback(async () => {
    const csrf = getCsrfToken();
    try {
      await globalThis.fetch(`${API_BASE_URL}/auth/logout`, {
        method: "POST",
        credentials: "include",
        headers: csrf ? { "X-CSRF-Token": csrf } : {},
      });
    } finally {
      clearSession(false);
    }
  }, []);

  const refreshSession = useCallback(async () => {
    const auth = await refreshAccessToken();
    return auth !== null;
  }, []);

  const clearExpiredNotice = useCallback(() => {
    setStatus((prev) => (prev === "expired" ? "unauthenticated" : prev));
  }, []);

  const value = useMemo(
    () => ({
      status,
      user,
      login,
      register,
      logout,
      refreshSession,
      clearExpiredNotice,
    }),
    [status, user, login, register, logout, refreshSession, clearExpiredNotice],
  );

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}
