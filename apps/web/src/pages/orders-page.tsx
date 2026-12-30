import { Badge } from "@/components/ui/badge";
import { formatMinorMoney } from "@/lib/format";

export function OrdersPage() {
  return (
    <div className="space-y-6">
      <div className="border-b border-border pb-4">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          SEATS & LICENSE KEYS
        </p>
        <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
          Orders
        </h1>
      </div>

      <div className="rounded-lg border border-border bg-surface p-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <div className="flex items-center gap-2">
              <span className="font-mono-tabular text-xs font-semibold tracking-widest text-accent">
                K7M9P2
              </span>
              <Badge variant="ok">AUTHORIZED</Badge>
            </div>
            <p className="mt-1 text-sm font-medium text-ink">
              ForgeTrace Pro Seat — Slot 02
            </p>
          </div>
          <div className="text-right font-mono-tabular">
            <div className="text-sm font-semibold text-ink">
              {formatMinorMoney(4200, "USD")}
            </div>
            <div className="text-[11px] text-ink-muted">HOLD AT MIN TIER</div>
          </div>
        </div>
      </div>
    </div>
  );
}
