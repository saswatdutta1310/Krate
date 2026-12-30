import type { components } from "@/api/schema";
import type { CrateSlot, SlotState } from "@/components/crate/crate-slot-grid";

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

function isCrateDetail(
  crate: CratePreview | CrateDetail,
): crate is CrateDetail {
  return "seats" in crate && Array.isArray(crate.seats);
}

const ACTIVE_SEAT_STATES = new Set<SeatSummary["payment_state"]>([
  "AUTHORIZING",
  "AUTHORIZED",
  "CAPTURING",
  "CAPTURED",
]);

export function findMyActiveSeat(
  crate: CratePreview | CrateDetail,
  currentUserId?: string | null,
): SeatSummary | null {
  if (!currentUserId || !isCrateDetail(crate)) {
    return null;
  }
  return (
    crate.seats.find(
      (seat) =>
        seat.user_id === currentUserId &&
        ACTIVE_SEAT_STATES.has(seat.payment_state),
    ) ?? null
  );
}

export function findMyLatestSeat(
  crate: CratePreview | CrateDetail,
  currentUserId?: string | null,
): SeatSummary | null {
  if (!currentUserId || !isCrateDetail(crate)) {
    return null;
  }
  const mine = crate.seats
    .filter((seat) => seat.user_id === currentUserId)
    .sort((a, b) => Date.parse(b.joined_at) - Date.parse(a.joined_at));
  return mine[0] ?? null;
}

export function buildCrateSlots(
  crate: CratePreview | CrateDetail,
  currentUserId?: string | null,
): CrateSlot[] {
  if (!isCrateDetail(crate)) {
    return Array.from({ length: crate.authorized_seats }, (_, idx) => ({
      index: idx + 1,
      state: crate.state === "COMPLETED" ? "captured" : "authorized",
      label: "SEAT",
    }));
  }

  const activeSeats = [...crate.seats]
    .filter((seat) => ACTIVE_SEAT_STATES.has(seat.payment_state))
    .sort((a, b) => Date.parse(a.joined_at) - Date.parse(b.joined_at));

  const slots: CrateSlot[] = activeSeats.map((seat, idx) => {
    let state: SlotState = "authorized";
    if (seat.payment_state === "CAPTURED") {
      state = "captured";
    } else if (
      seat.payment_state === "AUTHORIZING" ||
      seat.payment_state === "CAPTURING"
    ) {
      state = "authorizing";
    }

    let label = "SEAT";
    if (currentUserId && seat.user_id === currentUserId) {
      label = "YOU";
    } else if (seat.user_id === crate.host_id) {
      label = "HOST";
    } else if (state === "authorizing") {
      label = "HOLD";
    }

    return {
      index: idx + 1,
      state,
      label,
    };
  });

  // If an SSE update incremented authorized_seats before full detail refetch completes,
  // pad remaining authorized slots up to authorized_seats.
  const targetCount = Math.min(crate.max_seats, crate.authorized_seats);
  while (slots.length < targetCount) {
    slots.push({
      index: slots.length + 1,
      state: crate.state === "COMPLETED" ? "captured" : "authorized",
      label: "SEAT",
    });
  }

  return slots;
}
