import { useEffect, useMemo, useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import type { CrateDetail, CratePreview } from "@/lib/crate";
import { formatMinorMoney } from "@/lib/format";
import { resolveTierForSeats, type PriceTier } from "@/lib/pricing";

interface CratePricingPanelProps {
  crate: CratePreview | CrateDetail;
}

function findNextTier(
  tiers: readonly PriceTier[],
  authorizedSeats: number,
  maxSeats: number,
): PriceTier | null {
  const sorted = [...tiers].sort((a, b) => a.min_qty - b.min_qty);
  for (const tier of sorted) {
    if (tier.min_qty > authorizedSeats && tier.min_qty <= maxSeats) {
      return tier;
    }
  }
  return null;
}

export function CratePricingPanel({ crate }: CratePricingPanelProps) {
  const defaultPreviewSeats = Math.max(
    crate.min_seats,
    Math.min(crate.max_seats, crate.authorized_seats),
  );
  const [previewSeats, setPreviewSeats] = useState(defaultPreviewSeats);

  useEffect(() => {
    setPreviewSeats((prev) =>
      Math.max(crate.min_seats, Math.min(crate.max_seats, prev)),
    );
  }, [crate.min_seats, crate.max_seats]);

  const sortedTiers = useMemo(
    () => [...crate.tiers].sort((a, b) => a.min_qty - b.min_qty),
    [crate.tiers],
  );

  const nextTier = useMemo(
    () => findNextTier(sortedTiers, crate.authorized_seats, crate.max_seats),
    [sortedTiers, crate.authorized_seats, crate.max_seats],
  );

  const seatsNeededForNext = nextTier
    ? Math.max(1, nextTier.min_qty - crate.authorized_seats)
    : 0;
  const nextTierSavingsMinor = nextTier
    ? Math.max(0, crate.current_unit_price.amount - nextTier.unit_price.amount)
    : 0;

  const activeTier = useMemo(
    () =>
      resolveTierForSeats(
        sortedTiers,
        Math.max(crate.min_seats, crate.authorized_seats),
      ),
    [sortedTiers, crate.min_seats, crate.authorized_seats],
  );

  const previewTier = useMemo(
    () => resolveTierForSeats(sortedTiers, previewSeats),
    [sortedTiers, previewSeats],
  );

  const previewSavingsVsCeiling = previewTier
    ? Math.max(
        0,
        crate.promised_max_unit_price.amount - previewTier.unit_price.amount,
      )
    : 0;

  return (
    <aside className="space-y-4">
      <div className="space-y-4 rounded-lg border border-border bg-surface p-4">
        <div className="flex items-center justify-between gap-2">
          <h2 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            LIVE SERVER PRICE
          </h2>
          <Badge variant="accent">ROLLING</Badge>
        </div>

        <div>
          <div className="font-mono-tabular text-2xl font-semibold text-ink">
            {formatMinorMoney(
              crate.current_unit_price.amount,
              crate.current_unit_price.currency,
            )}
            <span className="ml-1 text-xs font-normal text-ink-muted">
              / seat
            </span>
          </div>
          <p className="mt-1 text-xs text-ink-muted">
            Guaranteed maximum:{" "}
            <span className="font-mono-tabular font-semibold text-ink">
              {formatMinorMoney(
                crate.promised_max_unit_price.amount,
                crate.promised_max_unit_price.currency,
              )}
            </span>{" "}
            (you never pay more than this).
          </p>
        </div>

        {crate.state === "OPEN" && nextTier && nextTierSavingsMinor > 0 ? (
          <div className="rounded-md border border-accent/30 bg-accent-soft px-3 py-2">
            <p className="font-mono-tabular text-xs font-semibold text-accent">
              {seatsNeededForNext} more{" "}
              {seatsNeededForNext === 1 ? "person" : "people"} saves{" "}
              {formatMinorMoney(
                nextTierSavingsMinor,
                nextTier.unit_price.currency,
              )}
              /seat
            </p>
            <p className="mt-0.5 text-[11px] text-ink-muted">
              Unlocks {nextTier.min_qty}+ seat tier at{" "}
              {formatMinorMoney(
                nextTier.unit_price.amount,
                nextTier.unit_price.currency,
              )}
              .
            </p>
          </div>
        ) : (
          sortedTiers.length > 0 && (
            <div className="rounded-md border border-status-ok/30 bg-status-ok-soft px-3 py-2">
              <p className="font-mono-tabular text-xs font-semibold text-status-ok">
                Best tier unlocked for this crate
              </p>
            </div>
          )
        )}

        {sortedTiers.length > 0 && (
          <div className="space-y-1.5 border-t border-border pt-3">
            <h3 className="font-mono-tabular text-[11px] uppercase tracking-wider text-ink-subtle">
              PINNED PRICE LADDER
            </h3>
            <dl className="space-y-1.5 font-mono-tabular text-xs">
              {sortedTiers.map((tier) => {
                const isCurrent = activeTier?.id === tier.id;
                const beyondMax = tier.min_qty > crate.max_seats;
                return (
                  <div
                    key={tier.id}
                    className={`flex items-center justify-between rounded-sm px-2 py-1 ${
                      isCurrent
                        ? "bg-sunken font-semibold text-ink"
                        : beyondMax
                          ? "text-ink-subtle opacity-60"
                          : "text-ink-muted"
                    }`}
                  >
                    <dt>
                      {tier.min_qty}+ seats{isCurrent ? " (active)" : ""}
                    </dt>
                    <dd>
                      {formatMinorMoney(
                        tier.unit_price.amount,
                        tier.unit_price.currency,
                      )}
                    </dd>
                  </div>
                );
              })}
            </dl>
          </div>
        )}
      </div>

      {sortedTiers.length > 0 && (
        <section
          aria-label="What-if tier preview"
          className="space-y-3 rounded-lg border border-dashed border-border-strong bg-sunken/70 p-4"
        >
          <div className="flex items-center justify-between gap-2">
            <h2 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
              WHAT-IF PREVIEW
            </h2>
            <Badge variant="neutral">PREVIEW ONLY</Badge>
          </div>

          <div className="space-y-2">
            <div className="flex items-center justify-between gap-2">
              <label
                htmlFor="what-if-seats"
                className="font-mono-tabular text-xs text-ink-muted"
              >
                Simulate {previewSeats} seats
              </label>
              <div className="flex items-center gap-1">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  aria-label="Decrease preview seats"
                  disabled={previewSeats <= crate.min_seats}
                  onClick={() =>
                    setPreviewSeats((s) => Math.max(crate.min_seats, s - 1))
                  }
                >
                  -
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  aria-label="Increase preview seats"
                  disabled={previewSeats >= crate.max_seats}
                  onClick={() =>
                    setPreviewSeats((s) => Math.min(crate.max_seats, s + 1))
                  }
                >
                  +
                </Button>
              </div>
            </div>

            <input
              id="what-if-seats"
              type="range"
              min={crate.min_seats}
              max={crate.max_seats}
              value={previewSeats}
              onChange={(e) => setPreviewSeats(Number.parseInt(e.target.value, 10))}
              className="w-full accent-[var(--accent)]"
            />
          </div>

          {previewTier && (
            <div className="rounded-md border border-border bg-surface/80 px-3 py-2 font-mono-tabular text-xs">
              <div className="flex items-baseline justify-between gap-2">
                <span className="text-ink-muted">Simulated price:</span>
                <span className="text-sm font-semibold text-ink">
                  {formatMinorMoney(
                    previewTier.unit_price.amount,
                    previewTier.unit_price.currency,
                  )}
                  /seat
                </span>
              </div>
              {previewSavingsVsCeiling > 0 && (
                <p className="mt-1 text-[11px] text-ink-muted">
                  Saves{" "}
                  {formatMinorMoney(
                    previewSavingsVsCeiling,
                    previewTier.unit_price.currency,
                  )}
                  /seat vs. guaranteed max.
                </p>
              )}
            </div>
          )}

          <p className="text-[11px] leading-relaxed text-ink-subtle">
            Preview only — not a quote or guarantee. Charged price is always determined by the server when the crate locks.
          </p>
        </section>
      )}
    </aside>
  );
}
