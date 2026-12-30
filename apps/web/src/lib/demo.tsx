import { useCallback, useState, type ReactNode } from "react";
import { apiClient, setSessionFromAuthResponse, toApiError } from "@/api/client";
import { DemoContext, type DemoSessionResponse } from "./demo-context";

const STORAGE_KEY = "stackcrate.demoSession";

function loadStoredSession(): DemoSessionResponse | null {
  if (typeof window === "undefined") {
    return null;
  }
  try {
    const raw = window.sessionStorage?.getItem(STORAGE_KEY);
    if (!raw) {
      return null;
    }
    const parsed = JSON.parse(raw) as Partial<DemoSessionResponse>;
    if (
      typeof parsed.demo_id === "string" &&
      typeof parsed.seeded_crate_code === "string" &&
      typeof parsed.expires_at === "string"
    ) {
      return parsed as DemoSessionResponse;
    }
  } catch {
    // Ignore storage errors in restricted environments.
  }
  return null;
}

function saveStoredSession(session: DemoSessionResponse | null): void {
  if (typeof window === "undefined") {
    return;
  }
  try {
    if (session) {
      window.sessionStorage?.setItem(STORAGE_KEY, JSON.stringify(session));
    } else {
      window.sessionStorage?.removeItem(STORAGE_KEY);
    }
  } catch {
    // Ignore storage errors.
  }
}

function activateInitialDemoPersona(data: DemoSessionResponse): void {
  const persona =
    data.personas?.find((p) => p.role === data.active_persona) ??
    data.personas?.[0];
  if (!persona) {
    return;
  }
  setSessionFromAuthResponse({
    access_token: persona.access_token,
    token_type: "Bearer",
    csrf_token: "",
    expires_in_seconds: 7200,
    user: {
      id: persona.user_id,
      email: persona.email,
      display_name: persona.display_name,
      is_vendor: persona.role === "vendor",
    },
  });
}

export function DemoProvider({ children }: { children: ReactNode }) {
  const [session, setSession] = useState<DemoSessionResponse | null>(
    loadStoredSession,
  );
  const [starting, setStarting] = useState(false);
  const [resetting, setResetting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const startDemo = useCallback(async () => {
    setStarting(true);
    setError(null);
    try {
      const { data, error: apiErr, response } = await apiClient.POST(
        "/demo/sessions",
      );
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      const typed = data as DemoSessionResponse;
      setSession(typed);
      saveStoredSession(typed);
      activateInitialDemoPersona(typed);
      return typed;
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Failed to start demo session.",
      );
      return null;
    } finally {
      setStarting(false);
    }
  }, []);

  const resetDemo = useCallback(async () => {
    if (!session) {
      return null;
    }
    setResetting(true);
    setError(null);
    try {
      const { data, error: apiErr, response } = await apiClient.POST(
        "/demo/sessions/{demoId}/reset",
        {
          params: { path: { demoId: session.demo_id } },
        },
      );
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      const typed = data as DemoSessionResponse;
      setSession(typed);
      saveStoredSession(typed);
      activateInitialDemoPersona(typed);
      return typed;
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Failed to reset demo session.",
      );
      return null;
    } finally {
      setResetting(false);
    }
  }, [session]);

  const clearDemo = useCallback(() => {
    setSession(null);
    saveStoredSession(null);
    setError(null);
  }, []);

  return (
    <DemoContext.Provider
      value={{
        session,
        starting,
        resetting,
        error,
        startDemo,
        resetDemo,
        clearDemo,
      }}
    >
      {children}
    </DemoContext.Provider>
  );
}
