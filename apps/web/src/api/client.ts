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

const foreignSignalMap = new WeakMap<Request, AbortSignal>();

function SafeRequest(input: RequestInfo | URL, init?: RequestInit): Request {
  try {
    return new globalThis.Request(input, init);
  } catch (err) {
    if (init?.signal && err instanceof TypeError) {
      const { signal, ...rest } = init;
      const req = new globalThis.Request(input, rest);
      foreignSignalMap.set(req, signal);
      return req;
    }
    throw err;
  }
}

async function fetchWithForeignSignal(req: Request): Promise<Response> {
  const signal = foreignSignalMap.get(req);
  if (!signal) {
    return globalThis.fetch(req);
  }
  if (signal.aborted) {
    throw new DOMException("The operation was aborted.", "AbortError");
  }
  return new Promise<Response>((resolve, reject) => {
    const onAbort = () => {
      reject(new DOMException("The operation was aborted.", "AbortError"));
    };
    signal.addEventListener("abort", onAbort, { once: true });
    globalThis.fetch(req).then(
      (res) => {
        signal.removeEventListener("abort", onAbort);
        resolve(res);
      },
      (err: unknown) => {
        signal.removeEventListener("abort", onAbort);
        reject(err instanceof Error ? err : new Error(String(err)));
      },
    );
  });
}

export interface IdempotencyRecord {
  id: string;
  method: string;
  path: string;
  idempotencyKey: string;
  status: number;
  outcome: string;
  timestamp: string;
}

const idempotencyRecords: IdempotencyRecord[] = [];
const telemetryListeners = new Set<() => void>();

export function getIdempotencyRecords(): IdempotencyRecord[] {
  return idempotencyRecords;
}

export function subscribeIdempotencyRecords(listener: () => void): () => void {
  telemetryListeners.add(listener);
  return () => {
    telemetryListeners.delete(listener);
  };
}

function recordIdempotencyAttempt(
  input: Request,
  response: Response,
  idempotencyKey: string,
): void {
  let path = input.url;
  try {
    path = new URL(input.url).pathname;
  } catch {
    // Keep raw url if relative.
  }

  const clone = response.clone();
  void clone
    .json()
    .then((body: unknown) => {
      let outcome = `HTTP ${response.status}`;
      if (body && typeof body === "object" && "code" in body && typeof body.code === "string") {
        outcome = body.code;
      } else if (response.status >= 200 && response.status < 300) {
        outcome = response.status === 201 ? "CREATED" : "OK";
      }
      idempotencyRecords.unshift({
        id: `${Date.now()}-${Math.random().toString(16).slice(2, 6)}`,
        method: input.method,
        path,
        idempotencyKey,
        status: response.status,
        outcome,
        timestamp: new Date().toISOString(),
      });
      if (idempotencyRecords.length > 30) {
        idempotencyRecords.length = 30;
      }
      for (const listener of telemetryListeners) {
        listener();
      }
    })
    .catch(() => {
      idempotencyRecords.unshift({
        id: `${Date.now()}-${Math.random().toString(16).slice(2, 6)}`,
        method: input.method,
        path,
        idempotencyKey,
        status: response.status,
        outcome: `HTTP ${response.status}`,
        timestamp: new Date().toISOString(),
      });
      if (idempotencyRecords.length > 30) {
        idempotencyRecords.length = 30;
      }
      for (const listener of telemetryListeners) {
        listener();
      }
    });
}

async function authFetch(input: Request): Promise<Response> {
  const skipAuth = shouldSkipAuthRefresh(input.url);
  const originalClone = skipAuth ? null : input.clone();
  const idempotencyKey = input.headers.get("Idempotency-Key");

  if (!skipAuth && currentSession?.accessToken) {
    input.headers.set(
      "Authorization",
      `Bearer ${currentSession.accessToken}`,
    );
  }

  const response = await fetchWithForeignSignal(input);

  if (response.status !== 401 || skipAuth || !originalClone) {
    if (idempotencyKey) {
      recordIdempotencyAttempt(input, response, idempotencyKey);
    }
    return response;
  }

  const refreshed = await refreshAccessToken();
  if (!refreshed) {
    if (idempotencyKey) {
      recordIdempotencyAttempt(input, response, idempotencyKey);
    }
    return response;
  }

  const retryRequest = SafeRequest(originalClone);
  retryRequest.headers.set("Authorization", `Bearer ${refreshed.access_token}`);
  const retryResponse = await globalThis.fetch(retryRequest);
  if (idempotencyKey) {
    recordIdempotencyAttempt(retryRequest, retryResponse, idempotencyKey);
  }
  return retryResponse;
}

export const apiClient = createClient<paths>({
  baseUrl: API_BASE_URL,
  credentials: "include",
  fetch: authFetch,
  Request: SafeRequest as unknown as typeof Request,
});

export function authorizedFetch(
  path: string,
  init?: RequestInit,
): Promise<Response> {
  const url = path.startsWith("http") ? path : `${API_BASE_URL}${path}`;
  const req = SafeRequest(url, {
    credentials: "include",
    ...init,
  });
  return authFetch(req);
}
