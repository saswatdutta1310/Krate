import type { components } from "@/api/schema";
import { Badge } from "@/components/ui/badge";
import { formatMinorMoney } from "@/lib/format";
import { resolveTierForSeats } from "@/lib/pricing";
import { cn } from "@/lib/utils";

type PriceVersion = components["schemas"]["PriceVersion"];

const SEAT_CHECKPOINTS = [3, 5, 10] as const;

interface PriceLadderProps {
  priceVersion: PriceVersion | null;
}

export function PriceLadder({ priceVersion }: PriceLadderProps) {
  if (!priceVersion || priceVersion.tiers.length === 0) {
    return (
      <section className="rounded-lg border border-border bg-surface p-4">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          PRICE LADDER
        </p>
        <p className="mt-2 text-sm text-ink-muted">
          No active price tiers published yet.
        </p>
      </section>
    );
  }

  const sortedTiers = [...priceVersion.tiers].sort(
    (a, b) => a.min_qty - b.min_qty,
  );
  const baseTier = sortedTiers[0];

  return (
    <section
      aria-label="Volume price ladder"
      className="space-y-4 rounded-lg border border-border bg-surface p-4"
    >
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border pb-3">
        <div>
          <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            WHAT DO I PAY AT 3, 5 OR 10 SEATS?
          </p>
          <p className="mt-0.5 text-xs text-ink-muted">
            You never pay more than the price shown when you join.
          </p>
        </div>
        <Badge variant={priceVersion.state === "published" ? "ok" : "warn"}>
          PRICE v{priceVersion.version} · {priceVersion.state}
        </Badge>
      </div>

      <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
        {SEAT_CHECKPOINTS.map((seatCount) => {
          const matched = resolveTierForSeats(sortedTiers, seatCount);
          const savingsMinor =
            matched && baseTier
              ? Math.max(0, baseTier.unit_price.amount - matched.unit_price.amount)
              : 0;

          return (
            <div
              key={seatCount}
              className={cn(
                "rounded-md border p-3 font-mono-tabular",
                matched
                  ? "slot-module border-border-strong"
                  : "slot-well border-border",
              )}
            >
              <div className="flex items-center justify-between">
                <span className="text-xs uppercase tracking-wider text-ink-muted">
                  At {seatCount} seats
                </span>
                {matched && (
                  <span className="text-[11px] text-ink-subtle">
                    tier {matched.min_qty}+
                  </span>
                )}
              </div>
              <div className="mt-1.5 text-lg font-semibold text-ink">
                {matched
                  ? formatMinorMoney(
                      matched.unit_price.amount,
                      matched.unit_price.currency,
                    )
                  : "Below min"}
              </div>
              <div className="mt-0.5 text-[11px] text-accent">
                {matched && savingsMinor > 0
                  ? `Save ${formatMinorMoney(savingsMinor, matched.unit_price.currency)}/seat`
                  : matched
                    ? "Base rate"
                    : `Needs ${baseTier?.min_qty ?? 1}+ seats`}
              </div>
            </div>
          );
        })}
      </div>

      <div className="space-y-2">
        <h3 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          FULL TIER SCHEDULE
        </h3>
        <div className="overflow-hidden rounded-md border border-border">
          <table className="w-full border-collapse text-left font-mono-tabular text-xs">
            <thead>
              <tr className="border-b border-border bg-sunken text-ink-muted">
                <th className="px-3 py-2 font-medium">MIN SEATS</th>
                <th className="px-3 py-2 font-medium">UNIT PRICE</th>
                <th className="px-3 py-2 text-right font-medium">SAVINGS</th>
              </tr>
            </thead>
            <tbody>
              {sortedTiers.map((tier) => {
                const diff = baseTier
                  ? Math.max(0, baseTier.unit_price.amount - tier.unit_price.amount)
                  : 0;
                return (
                  <tr
                    key={tier.id}
                    className="border-b border-border last:border-b-0"
                  >
                    <td className="px-3 py-2 text-ink">
                      {tier.min_qty}+ seats
                    </td>
                    <td className="px-3 py-2 font-semibold text-ink">
                      {formatMinorMoney(
                        tier.unit_price.amount,
                        tier.unit_price.currency,
                      )}
                    </td>
                    <td className="px-3 py-2 text-right text-ink-muted">
                      {diff > 0
                        ? `-${formatMinorMoney(diff, tier.unit_price.currency)}`
                        : "—"}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      </div>
    </section>
  );
}
