import { useCallback, useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { apiClient, toApiError } from "@/api/client";
import { CrateSlotGrid } from "@/components/crate/crate-slot-grid";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useAuth } from "@/lib/auth-context";
import {
  computeRemainingSeconds,
  describeCrateState,
  type CrateSummary,
} from "@/lib/crate";
import { formatCountdown, formatMinorMoney } from "@/lib/format";

export function CratesPage() {
  const { status } = useAuth();
  const [crates, setCrates] = useState<CrateSummary[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [clockOffsetMs, setClockOffsetMs] = useState(0);

  const loadCrates = useCallback(async () => {
    if (status !== "authenticated") {
      setCrates([]);
      setLoading(false);
      return;
    }
    setLoading(true);
    setError(null);
    try {
      const { data, error: apiErr, response } = await apiClient.GET("/crates", {
        params: { query: { limit: 20 } },
      });
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      const dateHeader = response.headers.get("Date");
      if (dateHeader) {
        const parsed = Date.parse(dateHeader);
        if (Number.isFinite(parsed)) {
          setClockOffsetMs(parsed - Date.now());
        }
      }
      setCrates(data.items);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load crates.");
    } finally {
      setLoading(false);
    }
  }, [status]);

  useEffect(() => {
    void loadCrates();
  }, [loadCrates]);

  return (
    <div className="space-y-6">
      <div className="flex flex-col gap-3 border-b border-border pb-4 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            PACKING BAY // YOUR CRATES
          </p>
          <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
            Crates
          </h1>
        </div>
        <div className="flex items-center gap-2">
          <Button asChild variant="secondary" size="sm">
            <Link to="/join">Join by code</Link>
          </Button>
          <Button asChild size="sm">
            <Link to="/host">New crate</Link>
          </Button>
        </div>
      </div>

      {status !== "authenticated" ? (
        <div className="rounded-lg border border-border bg-surface p-6 space-y-3">
          <h2 className="text-base font-semibold text-ink">
            Join an invite link or sign in to view your crates
          </h2>
          <p className="text-sm text-ink-muted">
            Have a 6-character crate code? Preview it right away or sign in to host and manage group checkouts.
          </p>
          <div className="flex flex-wrap items-center gap-2">
            <Button asChild size="sm">
              <Link to="/join">Enter crate code</Link>
            </Button>
            <Button asChild variant="outline" size="sm">
              <Link to="/catalog">Browse catalog</Link>
            </Button>
            <Button asChild variant="secondary" size="sm">
              <Link to="/login">Sign in</Link>
            </Button>
          </div>
        </div>
      ) : loading ? (
        <div
          role="status"
          className="rounded-lg border border-border bg-surface p-8 text-center font-mono-tabular text-xs uppercase tracking-wider text-ink-muted"
        >
          LOADING CRATES...
        </div>
      ) : error ? (
        <div
          role="alert"
          className="flex flex-col items-center gap-3 rounded-lg border border-status-danger/40 bg-status-danger-soft p-6 text-center"
        >
          <p className="text-sm text-ink">{error}</p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void loadCrates()}
          >
            Retry
          </Button>
        </div>
      ) : crates.length === 0 ? (
        <div className="rounded-lg border border-border bg-surface p-6 space-y-3">
          <h2 className="text-base font-semibold text-ink">No crates yet</h2>
          <p className="text-sm text-ink-muted">
            Host a new crate from the catalog or join an existing one by its 6-character code.
          </p>
          <div className="flex flex-wrap items-center gap-2">
            <Button asChild size="sm">
              <Link to="/host">Host a crate</Link>
            </Button>
            <Button asChild variant="outline" size="sm">
              <Link to="/join">Join by code</Link>
            </Button>
          </div>
        </div>
      ) : (
        <div className="grid gap-4 lg:grid-cols-2">
          {crates.map((crate) => {
            const stateMeta = describeCrateState(crate.state);
            const remaining = computeRemainingSeconds(
              crate.expires_at,
              clockOffsetMs,
            );
            const slots = Array.from(
              { length: crate.authorized_seats },
              (_, idx) => ({
                index: idx + 1,
                state: crate.state === "COMPLETED" ? ("captured" as const) : ("authorized" as const),
                label: "SEAT",
              }),
            );

            return (
              <section
                key={crate.id}
                aria-labelledby={`crate-${crate.code}`}
                className="flex flex-col justify-between gap-4 rounded-lg border border-border bg-surface p-4"
              >
                <div className="space-y-3">
                  <div className="flex items-start justify-between gap-3">
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="font-mono-tabular text-xs font-semibold tracking-widest text-accent">
                          {crate.code}
                        </span>
                        <Badge variant={stateMeta.badgeVariant}>
                          {stateMeta.label}
                        </Badge>
                      </div>
                      <h2
                        id={`crate-${crate.code}`}
                        className="mt-1 truncate text-base font-semibold text-ink"
                      >
                        {crate.product_name}
                      </h2>
                    </div>

                    <div className="text-right">
                      <div className="font-mono-tabular text-lg font-semibold text-ink">
                        {formatMinorMoney(
                          crate.current_unit_price.amount,
                          crate.current_unit_price.currency,
                        )}
                      </div>
                      <div className="font-mono-tabular text-[11px] text-ink-muted">
                        max{" "}
                        {formatMinorMoney(
                          crate.promised_max_unit_price.amount,
                          crate.promised_max_unit_price.currency,
                        )}
                      </div>
                    </div>
                  </div>

                  <CrateSlotGrid
                    maxSeats={crate.max_seats}
                    minSeats={crate.min_seats}
                    slots={slots}
                    compact
                  />
                </div>

                <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border pt-3">
                  <div className="flex items-center gap-4 font-mono-tabular text-xs text-ink-muted">
                    <span>
                      {crate.authorized_seats}/{crate.max_seats} seats (min{" "}
                      {crate.min_seats})
                    </span>
                    <span>
                      {crate.state === "OPEN"
                        ? `T-${formatCountdown(remaining)}`
                        : stateMeta.label}
                    </span>
                  </div>
                  <Button asChild variant="outline" size="sm">
                    <Link to={`/c/${crate.code}`}>Inspect crate</Link>
                  </Button>
                </div>
              </section>
            );
          })}
        </div>
      )}
    </div>
  );
}
