import { Link } from "react-router-dom";
import { CrateSlotGrid, type CrateSlot } from "@/components/crate/crate-slot-grid";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { formatCountdown, formatMinorMoney } from "@/lib/format";

interface PreviewCrate {
  code: string;
  productName: string;
  vendorName: string;
  status: "OPEN" | "LOCKED";
  minSeats: number;
  maxSeats: number;
  authorizedSeats: number;
  currentTierMinor: number;
  floorTierMinor: number;
  currency: string;
  secondsRemaining: number;
  slots: CrateSlot[];
}

const PREVIEW_CRATES: PreviewCrate[] = [
  {
    code: "K7M9P2",
    productName: "ForgeTrace Pro Seat",
    vendorName: "Northwind DevTools",
    status: "OPEN",
    minSeats: 5,
    maxSeats: 15,
    authorizedSeats: 7,
    currentTierMinor: 4200,
    floorTierMinor: 2900,
    currency: "USD",
    secondsRemaining: 14 * 3600 + 22 * 60 + 18,
    slots: [
      { index: 1, state: "authorized", label: "HOST" },
      { index: 2, state: "authorized", label: "SEAT" },
      { index: 3, state: "authorized", label: "SEAT" },
      { index: 4, state: "authorized", label: "SEAT" },
      { index: 5, state: "authorized", label: "SEAT" },
      { index: 6, state: "authorized", label: "SEAT" },
      { index: 7, state: "authorized", label: "SEAT" },
      { index: 8, state: "authorizing", label: "HOLD" },
    ],
  },
  {
    code: "4R8T2W",
    productName: "VectorGrid Asset Pack",
    vendorName: "Foundry Type & Grid",
    status: "OPEN",
    minSeats: 4,
    maxSeats: 10,
    authorizedSeats: 3,
    currentTierMinor: 6800,
    floorTierMinor: 4900,
    currency: "USD",
    secondsRemaining: 3 * 3600 + 48 * 60 + 9,
    slots: [
      { index: 1, state: "authorized", label: "HOST" },
      { index: 2, state: "authorized", label: "SEAT" },
      { index: 3, state: "authorized", label: "SEAT" },
    ],
  },
];

export function CratesPage() {
  return (
    <div className="space-y-6">
      <div className="flex flex-col gap-3 border-b border-border pb-4 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            PACKING BAY // ACTIVE CRATES
          </p>
          <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
            Open crates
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

      <div className="grid gap-4 lg:grid-cols-2">
        {PREVIEW_CRATES.map((crate) => (
          <section
            key={crate.code}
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
                    <Badge variant={crate.status === "OPEN" ? "accent" : "ok"}>
                      {crate.status}
                    </Badge>
                  </div>
                  <h2
                    id={`crate-${crate.code}`}
                    className="mt-1 truncate text-base font-semibold text-ink"
                  >
                    {crate.productName}
                  </h2>
                  <p className="text-xs text-ink-muted">{crate.vendorName}</p>
                </div>

                <div className="text-right">
                  <div className="font-mono-tabular text-lg font-semibold text-ink">
                    {formatMinorMoney(crate.currentTierMinor, crate.currency)}
                  </div>
                  <div className="font-mono-tabular text-[11px] text-ink-muted">
                    floor {formatMinorMoney(crate.floorTierMinor, crate.currency)}
                  </div>
                </div>
              </div>

              <CrateSlotGrid
                maxSeats={crate.maxSeats}
                minSeats={crate.minSeats}
                slots={crate.slots}
                compact
              />
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border pt-3">
              <div className="flex items-center gap-4 font-mono-tabular text-xs text-ink-muted">
                <span>
                  {crate.authorizedSeats}/{crate.maxSeats} seats (min {crate.minSeats})
                </span>
                <span>T-{formatCountdown(crate.secondsRemaining)}</span>
              </div>
              <Button asChild variant="outline" size="sm">
                <Link to={`/c/${crate.code}`}>Inspect crate</Link>
              </Button>
            </div>
          </section>
        ))}
      </div>
    </div>
  );
}
