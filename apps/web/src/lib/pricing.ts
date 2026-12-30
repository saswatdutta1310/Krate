import type { components } from "@/api/schema";

export type PriceTier = components["schemas"]["PriceTier"];
export type Money = components["schemas"]["Money"];

export interface TierValidationIssue {
  index: number;
  field: "min_qty" | "unit_price" | "general";
  message: string;
}

/**
 * Resolves the unit price for `seats` using the tier with the largest `min_qty <= seats`.
 * Returns null if no tier applies (e.g. `seats` is below the lowest `min_qty`).
 */
export function resolveTierForSeats(
  tiers: readonly PriceTier[],
  seats: number,
): PriceTier | null {
  if (tiers.length === 0 || seats < 1) {
    return null;
  }
  const sorted = [...tiers].sort((a, b) => a.min_qty - b.min_qty);
  let match: PriceTier | null = null;
  for (const tier of sorted) {
    if (tier.min_qty <= seats) {
      match = tier;
    } else {
      break;
    }
  }
  return match;
}

/**
 * Converts a decimal currency string (e.g. "49.00" or "35") into integer minor units
 * without floating-point arithmetic. Returns null if invalid.
 */
export function parseMinorUnitsInput(raw: string): number | null {
  const trimmed = raw.trim();
  if (!/^\d+(\.\d{1,2})?$/.test(trimmed)) {
    return null;
  }
  const [majorPart = "0", minorPart = ""] = trimmed.split(".");
  const major = Number.parseInt(majorPart, 10);
  const minor = Number.parseInt(minorPart.padEnd(2, "0"), 10);
  if (!Number.isSafeInteger(major) || !Number.isSafeInteger(minor)) {
    return null;
  }
  return major * 100 + minor;
}

export function formatMinorUnitsInput(minorUnits: number): string {
  const abs = Math.max(0, Math.trunc(minorUnits));
  const major = Math.floor(abs / 100);
  const minor = abs % 100;
  return `${major}.${String(minor).padStart(2, "0")}`;
}

/**
 * Validates a list of tier drafts:
 * - At least 1 tier
 * - `min_qty` strictly increasing integers >= 1
 * - `unit_price.amount` > 0 and strictly falling as `min_qty` rises
 */
export function validateTierDrafts(
  tiers: ReadonlyArray<{ min_qty: number; amount_minor: number }>,
): TierValidationIssue[] {
  const issues: TierValidationIssue[] = [];
  if (tiers.length === 0) {
    issues.push({
      index: 0,
      field: "general",
      message: "At least one price tier is required.",
    });
    return issues;
  }

  for (let i = 0; i < tiers.length; i++) {
    const tier = tiers[i];
    if (!tier) {
      continue;
    }
    if (!Number.isInteger(tier.min_qty) || tier.min_qty < 1) {
      issues.push({
        index: i,
        field: "min_qty",
        message: "Minimum seats must be a whole number of at least 1.",
      });
    }
    if (!Number.isInteger(tier.amount_minor) || tier.amount_minor <= 0) {
      issues.push({
        index: i,
        field: "unit_price",
        message: "Unit price must be greater than $0.00.",
      });
    }
    if (i > 0) {
      const prev = tiers[i - 1];
      if (prev) {
        if (tier.min_qty <= prev.min_qty) {
          issues.push({
            index: i,
            field: "min_qty",
            message: `Minimum seats must exceed the previous tier (${prev.min_qty}).`,
          });
        }
        if (tier.amount_minor >= prev.amount_minor) {
          issues.push({
            index: i,
            field: "unit_price",
            message: "Unit price must decrease as seat count increases.",
          });
        }
      }
    }
  }

  return issues;
}
