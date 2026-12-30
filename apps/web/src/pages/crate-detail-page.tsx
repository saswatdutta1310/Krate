import { Link, useParams } from "react-router-dom";
import { CrateSlotGrid, type CrateSlot } from "@/components/crate/crate-slot-grid";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { formatMinorMoney } from "@/lib/format";

const SAMPLE_SLOTS: CrateSlot[] = [
  { index: 1, state: "authorized", label: "HOST" },
  { index: 2, state: "authorized", label: "U-041" },
  { index: 3, state: "authorized", label: "U-118" },
  { index: 4, state: "authorized", label: "U-204" },
  { index: 5, state: "authorized", label: "U-319" },
  { index: 6, state: "authorizing", label: "HOLD" },
];

export function CrateDetailPage() {
  const { code = "K7M9P2" } = useParams();
  const normalizedCode = code.toUpperCase();

  return (
    <div className="space-y-6">
      <div className="flex flex-col gap-3 border-b border-border pb-4 sm:flex-row sm:items-center sm:justify-between">
        <div>
          <div className="flex items-center gap-2">
            <span className="font-mono-tabular text-sm font-semibold tracking-widest text-accent">
              {normalizedCode}
            </span>
            <Badge variant="accent">OPEN</Badge>
          </div>
          <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
            Crate manifest
          </h1>
        </div>
        <Button asChild variant="outline" size="sm">
          <Link to="/">Back to crates</Link>
        </Button>
      </div>

      <div className="grid gap-6 lg:grid-cols-3">
        <div className="space-y-3 lg:col-span-2">
          <div className="flex items-center justify-between">
            <h2 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
              SLOT BAY (MIN 5 / MAX 15)
            </h2>
            <span className="font-mono-tabular text-xs text-ink-muted">
              5 AUTHORIZED · 1 HOLD
            </span>
          </div>
          <CrateSlotGrid maxSeats={15} minSeats={5} slots={SAMPLE_SLOTS} />
        </div>

        <aside className="space-y-4 rounded-lg border border-border bg-surface p-4">
          <h2 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            PRICE LADDER
          </h2>
          <dl className="space-y-2 font-mono-tabular text-sm">
            <div className="flex items-center justify-between border-b border-border pb-2">
              <dt className="text-ink-muted">5+ seats (current)</dt>
              <dd className="font-semibold text-ink">{formatMinorMoney(4200, "USD")}</dd>
            </div>
            <div className="flex items-center justify-between border-b border-border pb-2">
              <dt className="text-ink-muted">10+ seats</dt>
              <dd className="text-ink">{formatMinorMoney(3500, "USD")}</dd>
            </div>
            <div className="flex items-center justify-between">
              <dt className="text-ink-muted">15 seats</dt>
              <dd className="text-ink">{formatMinorMoney(2900, "USD")}</dd>
            </div>
          </dl>
          <p className="text-xs text-ink-muted">
            Joining authorizes the minimum-seat price. Capture settles at the final tier.
          </p>
        </aside>
      </div>
    </div>
  );
}
