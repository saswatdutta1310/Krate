import { Link } from "react-router-dom";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  findMyLatestSeat,
  type CrateDetail,
  type CratePreview,
} from "@/lib/crate";
import { formatMinorMoney } from "@/lib/format";
import { describePaymentState } from "@/lib/payment";

interface CrateOutcomeBannerProps {
  crate: CratePreview | CrateDetail;
  currentUserId?: string | null;
}

export function CrateOutcomeBanner({
  crate,
  currentUserId,
}: CrateOutcomeBannerProps) {
  if (crate.state === "OPEN") {
    return null;
  }

  const mySeat = findMyLatestSeat(crate, currentUserId);
  const myPayment = mySeat ? describePaymentState(mySeat.payment_state) : null;
  const finalPriceFormatted = formatMinorMoney(
    crate.current_unit_price.amount,
    crate.current_unit_price.currency,
  );

  let title = "";
  let description = "";
  let containerClass = "border-border bg-surface";
  let badgeVariant: "ok" | "warn" | "danger" | "neutral" | "accent" = "neutral";

  switch (crate.state) {
    case "LOCKED":
      title = "Crate locked — preparing capture";
      description = `${crate.authorized_seats} seats locked at ${finalPriceFormatted}/seat. Final settlement will begin shortly.`;
      containerClass = "border-status-ok/40 bg-status-ok-soft";
      badgeVariant = "ok";
      break;
    case "CAPTURING":
      title = "Settlement in progress";
      description = `Capturing final tier price of ${finalPriceFormatted}/seat. Individual license keys issue once captures resolve.`;
      containerClass = "border-status-warn/40 bg-status-warn-soft";
      badgeVariant = "warn";
      break;
    case "UNWINDING":
      title = "Unwinding settlement";
      description =
        "Minimum captured seats were not met. Captured payments are being refunded and remaining holds voided.";
      containerClass = "border-status-warn/40 bg-status-warn-soft";
      badgeVariant = "warn";
      break;
    case "COMPLETED":
      title = "Crate completed";
      description = `Final price settled at ${finalPriceFormatted}/seat across ${crate.authorized_seats} seats. Individual license keys have been issued.`;
      containerClass = "border-status-ok/40 bg-status-ok-soft";
      badgeVariant = "ok";
      break;
    case "EXPIRED":
      title = "Crate expired";
      description = `The deadline passed with ${crate.authorized_seats} of ${crate.min_seats} required seats. All payment holds have been voided and no one was charged.`;
      containerClass = "border-border-strong bg-sunken";
      badgeVariant = "neutral";
      break;
    case "CANCELLED":
      title = "Crate cancelled by host";
      description =
        "The host cancelled this crate before lock. All payment holds have been voided and no one was charged.";
      containerClass = "border-border-strong bg-sunken";
      badgeVariant = "neutral";
      break;
    case "FAILED":
      title = "Crate settlement failed";
      description =
        "Fewer than the minimum required seats could be captured. Any captured payments are refunded and remaining holds voided.";
      containerClass = "border-status-danger/40 bg-status-danger-soft";
      badgeVariant = "danger";
      break;
  }

  return (
    <section
      aria-label="Crate settlement outcome"
      className={`space-y-3 rounded-lg border p-4 ${containerClass}`}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Badge variant={badgeVariant}>{crate.state}</Badge>
          <h2 className="text-base font-semibold text-ink">{title}</h2>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {crate.state === "COMPLETED" && (
            <Button asChild size="sm">
              <Link to="/licenses">View my license keys</Link>
            </Button>
          )}
          {currentUserId && (
            <Button asChild variant="outline" size="sm">
              <Link to="/orders">View orders</Link>
            </Button>
          )}
        </div>
      </div>

      <p className="text-sm text-ink-muted">{description}</p>

      {mySeat && myPayment && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border bg-surface/90 px-3 py-2 text-xs">
          <div className="flex items-center gap-2">
            <Badge variant={myPayment.badgeVariant}>{myPayment.label}</Badge>
            <span className="font-medium text-ink">{myPayment.headline}</span>
          </div>
          <span className="font-mono-tabular text-ink-muted">
            {mySeat.captured_amount
              ? `Captured ${formatMinorMoney(mySeat.captured_amount.amount, mySeat.captured_amount.currency)}`
              : `Authorized ${formatMinorMoney(mySeat.authorized_amount.amount, mySeat.authorized_amount.currency)}`}
          </span>
        </div>
      )}
    </section>
  );
}
