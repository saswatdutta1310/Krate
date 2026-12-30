import type { components } from "@/api/schema";

export type CrateState = components["schemas"]["CrateState"];
export type CrateSummary = components["schemas"]["CrateSummary"];
export type CratePreview = components["schemas"]["CratePreview"];
export type CrateDetail = components["schemas"]["CrateDetail"];
export type SeatSummary = components["schemas"]["SeatSummary"];

const CROCKFORD_CODE_RE = /^[0-9A-HJKMNP-TV-Z]{6}$/;

export function normalizeCrateCode(raw: string): string {
  return raw.trim().toUpperCase();
}

export function isValidCrateCode(code: string): boolean {
  return CROCKFORD_CODE_RE.test(normalizeCrateCode(code));
}

/**
 * Computes `serverTimeMs - clientTimeMs` from the HTTP `Date` response header.
 * Returns 0 when the header is missing or unparseable.
 */
export function parseServerClockOffsetMs(
  response?: Response,
  nowMs = Date.now(),
): number {
  const dateHeader = response?.headers.get("Date");
  if (!dateHeader) {
    return 0;
  }
  const serverMs = Date.parse(dateHeader);
  if (!Number.isFinite(serverMs)) {
    return 0;
  }
  return serverMs - nowMs;
}

export function computeRemainingSeconds(
  expiresAtIso: string,
  serverClockOffsetMs = 0,
  nowMs = Date.now(),
): number {
  const expiresMs = Date.parse(expiresAtIso);
  if (!Number.isFinite(expiresMs)) {
    return 0;
  }
  const estimatedServerNowMs = nowMs + serverClockOffsetMs;
  return Math.max(0, Math.floor((expiresMs - estimatedServerNowMs) / 1000));
}

export interface CrateStatePresentation {
  label: string;
  badgeVariant: "accent" | "ok" | "warn" | "danger" | "neutral";
  isTerminal: boolean;
}

export function describeCrateState(state: CrateState): CrateStatePresentation {
  switch (state) {
    case "OPEN":
      return { label: "OPEN", badgeVariant: "accent", isTerminal: false };
    case "LOCKED":
      return { label: "LOCKED", badgeVariant: "ok", isTerminal: false };
    case "CAPTURING":
      return { label: "CAPTURING", badgeVariant: "warn", isTerminal: false };
    case "UNWINDING":
      return { label: "UNWINDING", badgeVariant: "warn", isTerminal: false };
    case "COMPLETED":
      return { label: "COMPLETED", badgeVariant: "ok", isTerminal: true };
    case "EXPIRED":
      return { label: "EXPIRED", badgeVariant: "neutral", isTerminal: true };
    case "CANCELLED":
      return { label: "CANCELLED", badgeVariant: "neutral", isTerminal: true };
    case "FAILED":
      return { label: "FAILED", badgeVariant: "danger", isTerminal: true };
  }
}
