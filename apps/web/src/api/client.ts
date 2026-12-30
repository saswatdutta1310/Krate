import createClient from "openapi-fetch";
import type { components, paths } from "./schema";

export type ProblemDetails = components["schemas"]["ProblemDetails"];
export type AuthTokenResponse = components["schemas"]["AuthTokenResponse"];
export type UserProfile = components["schemas"]["UserProfile"];
export type RegisterRequest = components["schemas"]["RegisterRequest"];
export type LoginRequest = components["schemas"]["LoginRequest"];
export type CsrfResponse = components["schemas"]["CsrfResponse"];

function resolveApiBaseUrl(): string {
  if (import.meta.env.VITE_API_BASE_URL) {
    return import.meta.env.VITE_API_BASE_URL;
  }
  if (
    typeof window !== "undefined" &&
    window.location?.origin &&
    window.location.origin.startsWith("http")
  ) {
    return `${window.location.origin}/api/v1`;
  }
  return "/api/v1";
}

export const API_BASE_URL = resolveApiBaseUrl();

export class ApiError extends Error {
  readonly status: number;
  readonly code: string;
  readonly detail: string;
  readonly fieldErrors: Record<string, string>;
  readonly retryAfterSeconds: number | null;

  constructor(options: {
    status: number;
    code: string;
    detail: string;
    fieldErrors?: Record<string, string>;
    retryAfterSeconds?: number | null;
  }) {
    super(options.detail);
    this.name = "ApiError";
    this.status = options.status;
    this.code = options.code;
    this.detail = options.detail;
    this.fieldErrors = options.fieldErrors ?? {};
    this.retryAfterSeconds = options.retryAfterSeconds ?? null;
  }
}

interface SessionTokens {
  accessToken: string;
  csrfToken: string;
  expiresAtMs: number;
  user: UserProfile;
}

type SessionListener = (event: {
  type: "updated";
  session: SessionTokens;
} | {
  type: "cleared";
  expired: boolean;
}) => void;

let currentSession: SessionTokens | null = null;
let inFlightRefresh: Promise<AuthTokenResponse | null> | null = null;
const listeners = new Set<SessionListener>();

export function subscribeSession(listener: SessionListener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function notifySession(
  event:
    | { type: "updated"; session: SessionTokens }
    | { type: "cleared"; expired: boolean },
): void {
  for (const listener of listeners) {
    listener(event);
  }
}

export function getAccessToken(): string | null {
  return currentSession?.accessToken ?? null;
}

export function getCsrfToken(): string | null {
  return currentSession?.csrfToken ?? null;
}

export function setSessionFromAuthResponse(auth: AuthTokenResponse): SessionTokens {
  const session: SessionTokens = {
    accessToken: auth.access_token,
    csrfToken: auth.csrf_token,
    expiresAtMs: Date.now() + auth.expires_in_seconds * 1000,
    user: auth.user,
  };
  currentSession = session;
  notifySession({ type: "updated", session });
  return session;
}

export function clearSession(expired = false): void {
  const hadSession = currentSession !== null;
  currentSession = null;
  notifySession({ type: "cleared", expired: expired && hadSession });
}

function parseRetryAfter(headers: Headers): number | null {
  const raw = headers.get("Retry-After");
  if (!raw) {
    return null;
  }
  const seconds = Number.parseInt(raw, 10);
  if (Number.isFinite(seconds) && seconds > 0) {
    return seconds;
  }
  const dateMs = Date.parse(raw);
  if (Number.isFinite(dateMs)) {
    const diff = Math.ceil((dateMs - Date.now()) / 1000);
    return diff > 0 ? diff : 1;
  }
  return null;
}

export function toApiError(
  error: unknown,
  response?: Response,
): ApiError {
  const status = response?.status ?? 500;
  const retryAfterSeconds = response ? parseRetryAfter(response.headers) : null;

  if (error && typeof error === "object" && "detail" in error) {
    const problem = error as Partial<ProblemDetails>;
    const fieldErrors: Record<string, string> = {};
    if (Array.isArray(problem.errors)) {
      for (const item of problem.errors) {
        if (item && typeof item.field === "string" && typeof item.message === "string") {
          fieldErrors[item.field] = item.message;
        }
      }
    }
    return new ApiError({
      status: typeof problem.status === "number" ? problem.status : status,
      code: typeof problem.code === "string" ? problem.code : `HTTP_${status}`,
      detail:
        typeof problem.detail === "string"
          ? problem.detail
          : "Request failed. Please try again.",
      fieldErrors,
      retryAfterSeconds,
    });
  }

  if (status === 429) {
    return new ApiError({
      status: 429,
      code: "RATE_LIMITED",
      detail: retryAfterSeconds
        ? `Too many attempts. Retry in ${retryAfterSeconds}s.`
        : "Too many attempts. Please wait before retrying.",
      retryAfterSeconds,
    });
  }

  return new ApiError({
    status,
    code: `HTTP_${status}`,
    detail: "Request failed. Please try again.",
    retryAfterSeconds,
  });
}

async function fetchCsrfToken(): Promise<string | null> {
  const res = await globalThis.fetch(`${API_BASE_URL}/auth/csrf`, {
    method: "GET",
    credentials: "include",
  });
  if (!res.ok) {
    return null;
  }
  const data = (await res.json()) as CsrfResponse;
  return data.csrf_token ?? null;
}

async function performRefresh(): Promise<AuthTokenResponse | null> {
  const hadSession = currentSession !== null;
  let csrf = currentSession?.csrfToken ?? null;

  if (!csrf) {
    csrf = await fetchCsrfToken();
  }

  if (!csrf) {
    clearSession(hadSession);
    return null;
  }

  const res = await globalThis.fetch(`${API_BASE_URL}/auth/refresh`, {
    method: "POST",
    credentials: "include",
    headers: {
      "X-CSRF-Token": csrf,
    },
  });

  if (!res.ok) {
    clearSession(hadSession);
    return null;
  }

  const data = (await res.json()) as AuthTokenResponse;
  setSessionFromAuthResponse(data);
  return data;
}

/**
 * Deduplicates concurrent refresh calls into a single in-flight request.
 */
export function refreshAccessToken(): Promise<AuthTokenResponse | null> {
  if (!inFlightRefresh) {
    inFlightRefresh = performRefresh().finally(() => {
      inFlightRefresh = null;
    });
  }
  return inFlightRefresh;
}

const SKIP_AUTH_PATHS = new Set([
  "/auth/login",
  "/auth/register",
  "/auth/refresh",
  "/auth/logout",
  "/auth/csrf",
]);

function shouldSkipAuthRefresh(url: string): boolean {
  for (const path of SKIP_AUTH_PATHS) {
    if (url.endsWith(path)) {
      return true;
    }
  }
  return false;
}

async function authFetch(input: Request): Promise<Response> {
  const skipAuth = shouldSkipAuthRefresh(input.url);
  const originalClone = skipAuth ? null : input.clone();

  const requestWithToken = new Request(input);
  if (!skipAuth && currentSession?.accessToken) {
    requestWithToken.headers.set(
      "Authorization",
      `Bearer ${currentSession.accessToken}`,
    );
  }

  const response = await globalThis.fetch(requestWithToken);

  if (response.status !== 401 || skipAuth || !originalClone) {
    return response;
  }

  const refreshed = await refreshAccessToken();
  if (!refreshed) {
    return response;
  }

  const retryRequest = new Request(originalClone);
  retryRequest.headers.set("Authorization", `Bearer ${refreshed.access_token}`);
  return globalThis.fetch(retryRequest);
}

export const apiClient = createClient<paths>({
  baseUrl: API_BASE_URL,
  credentials: "include",
  fetch: authFetch,
});
