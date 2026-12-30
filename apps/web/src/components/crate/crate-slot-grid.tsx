import { cn } from "@/lib/utils";

export type SlotState = "empty" | "authorizing" | "authorized" | "captured";

export interface CrateSlot {
  index: number;
  state: SlotState;
  label?: string;
}

interface CrateSlotGridProps {
  maxSeats: number;
  minSeats: number;
  slots: CrateSlot[];
  compact?: boolean;
  className?: string;
}

export function CrateSlotGrid({
  maxSeats,
  minSeats,
  slots,
  compact = false,
  className,
}: CrateSlotGridProps) {
  const clampedMax = Math.max(1, Math.min(25, maxSeats));
  const items = Array.from({ length: clampedMax }, (_, idx) => {
    const slotNumber = idx + 1;
    const match = slots.find((s) => s.index === slotNumber);
    return {
      index: slotNumber,
      state: match?.state ?? "empty",
      label: match?.label,
      isMinBoundary: slotNumber === minSeats,
    };
  });

  return (
    <div
      role="group"
      aria-label={`Crate slot grid: ${slots.filter((s) => s.state === "authorized" || s.state === "captured").length} of ${clampedMax} seats packed`}
      className={cn(
        "grid gap-1.5 rounded-md border border-border bg-sunken p-2",
        compact ? "grid-cols-5" : "grid-cols-5 sm:grid-cols-5",
        className,
      )}
    >
      {items.map((item) => {
        const isFilled = item.state === "authorized" || item.state === "captured";
        const isPending = item.state === "authorizing";

        return (
          <div
            key={item.index}
            title={
              item.label
                ? `Slot ${String(item.index).padStart(2, "0")} — ${item.label} (${item.state})`
                : `Slot ${String(item.index).padStart(2, "0")} — ${item.state}`
            }
            className={cn(
              "relative flex flex-col justify-between rounded-sm border px-1.5 py-1 transition-colors duration-150",
              compact ? "h-8" : "h-11",
              isFilled && "slot-module border-border-strong",
              isPending && "slot-module border-status-warn/60",
              !isFilled && !isPending && "slot-well border-border/80",
              item.isMinBoundary && "ring-1 ring-inset ring-accent/50",
            )}
          >
            <div className="flex items-center justify-between gap-1">
              <span className="font-mono-tabular text-[10px] leading-none text-ink-subtle">
                {String(item.index).padStart(2, "0")}
              </span>
              <span
                aria-hidden="true"
                className={cn(
                  "h-1.5 w-1.5 rounded-xs",
                  item.state === "captured" && "bg-status-ok",
                  item.state === "authorized" && "bg-accent",
                  item.state === "authorizing" && "bg-status-warn",
                  item.state === "empty" && "bg-border-strong/50",
                )}
              />
            </div>

            {!compact && (
              <span className="truncate font-mono-tabular text-[10px] leading-none text-ink-muted">
                {item.state === "empty" ? "OPEN" : item.label ?? item.state.toUpperCase()}
              </span>
            )}
          </div>
        );
      })}
    </div>
  );
}
