import { useRef, useState, type FormEvent } from "react";
import { ApiError, apiClient, toApiError } from "@/api/client";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  findMyActiveSeat,
  type CrateDetail,
  type CratePreview,
} from "@/lib/crate";
import { formatMinorMoney } from "@/lib/format";
import { createIdempotencyKey } from "@/lib/idempotency";

interface CrateJoinPanelProps {
  crate: CratePreview | CrateDetail;
  currentUserId: string;
  onUpdated: () => Promise<void>;
}

export function CrateJoinPanel({
  crate,
  currentUserId,
  onUpdated,
}: CrateJoinPanelProps) {
  const [paymentToken, setPaymentToken] = useState("pm_tok_visa_4242");
  const [submitting, setSubmitting] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [confirmCancel, setConfirmCancel] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [canRetryJoin, setCanRetryJoin] = useState(false);

  const joinIdempotencyKeyRef = useRef<string>(createIdempotencyKey());
  const leaveIdempotencyKeyRef = useRef<string>(createIdempotencyKey());
  const cancelIdempotencyKeyRef = useRef<string>(createIdempotencyKey());

  const mySeat = findMyActiveSeat(crate, currentUserId);
  const isHost = "host_id" in crate && crate.host_id === currentUserId;
  const isFull = crate.authorized_seats >= crate.max_seats;

  if (crate.state !== "OPEN") {
    return null;
  }

  async function handleJoin(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const trimmed = paymentToken.trim();
    if (!trimmed) {
      setError("Payment method token is required.");
      return;
    }

    setSubmitting(true);
    setError(null);
    setCanRetryJoin(false);

    try {
      const { data, error: apiErr, response } = await apiClient.POST(
        "/crates/{crateId}/join",
        {
          params: {
            path: { crateId: crate.id },
            header: { "Idempotency-Key": joinIdempotencyKeyRef.current },
          },
          body: { payment_method_token: trimmed },
        },
      );
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      joinIdempotencyKeyRef.current = createIdempotencyKey();
      await onUpdated();
    } catch (err) {
      if (err instanceof ApiError) {
        if (err.code === "IDEMPOTENCY_IN_FLIGHT") {
          setCanRetryJoin(true);
        } else if (err.status === 409) {
          // Seat conflict or crate state changed; resync immediately so UI reflects reality.
          joinIdempotencyKeyRef.current = createIdempotencyKey();
          await onUpdated();
        }
        setError(err.detail);
      } else {
        setCanRetryJoin(true);
        setError(err instanceof Error ? err.message : "Failed to join crate.");
      }
    } finally {
      setSubmitting(false);
    }
  }

  async function handleLeave() {
    setLeaving(true);
    setError(null);
    try {
      const { data, error: apiErr, response } = await apiClient.DELETE(
        "/crates/{crateId}/seats/me",
        {
          params: {
            path: { crateId: crate.id },
            header: { "Idempotency-Key": leaveIdempotencyKeyRef.current },
          },
        },
      );
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      leaveIdempotencyKeyRef.current = createIdempotencyKey();
      await onUpdated();
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) {
        leaveIdempotencyKeyRef.current = createIdempotencyKey();
        await onUpdated();
      }
      setError(
        err instanceof Error ? err.message : "Failed to leave crate.",
      );
    } finally {
      setLeaving(false);
    }
  }

  async function handleCancelCrate() {
    setCancelling(true);
    setError(null);
    try {
      const { data, error: apiErr, response } = await apiClient.POST(
        "/crates/{crateId}/cancel",
        {
          params: {
            path: { crateId: crate.id },
            header: { "Idempotency-Key": cancelIdempotencyKeyRef.current },
          },
        },
      );
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      cancelIdempotencyKeyRef.current = createIdempotencyKey();
      setConfirmCancel(false);
      await onUpdated();
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) {
        await onUpdated();
      }
      setError(
        err instanceof Error ? err.message : "Failed to cancel crate.",
      );
    } finally {
      setCancelling(false);
    }
  }

  return (
    <div className="space-y-4 rounded-lg border border-border bg-surface p-4">
      {mySeat ? (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
                YOUR SEAT
              </p>
              <p className="text-sm font-medium text-ink">
                Hold authorized for{" "}
                <span className="font-mono-tabular">
                  {formatMinorMoney(
                    mySeat.authorized_amount.amount,
                    mySeat.authorized_amount.currency,
                  )}
                </span>
              </p>
            </div>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={leaving}
              onClick={() => void handleLeave()}
            >
              {leaving ? "Voiding hold..." : "Leave crate & void hold"}
            </Button>
          </div>
        </div>
      ) : (
        <form onSubmit={(e) => void handleJoin(e)} className="space-y-3" noValidate>
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <h2 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
              CLAIM A SEAT
            </h2>
            <span className="font-mono-tabular text-xs text-ink-muted">
              Hold ceiling:{" "}
              <strong className="text-ink">
                {formatMinorMoney(
                  crate.promised_max_unit_price.amount,
                  crate.promised_max_unit_price.currency,
                )}
              </strong>
            </span>
          </div>

          <div className="grid gap-3 sm:grid-cols-[1fr_auto] sm:items-end">
            <div className="space-y-1.5">
              <Label htmlFor="crate-payment-token">Payment method token</Label>
              <Input
                id="crate-payment-token"
                name="payment_method_token"
                value={paymentToken}
                onChange={(e) => setPaymentToken(e.target.value)}
                placeholder="pm_tok_visa_4242"
                disabled={submitting || isFull}
              />
            </div>
            <Button type="submit" disabled={submitting || isFull}>
              {isFull
                ? "Crate full"
                : submitting
                  ? "Authorizing..."
                  : canRetryJoin
                    ? "Retry join"
                    : "Join crate & authorize hold"}
            </Button>
          </div>
        </form>
      )}

      {error && (
        <div
          role="alert"
          className="rounded-md border border-status-danger/40 bg-status-danger-soft px-3 py-2 text-xs text-ink"
        >
          {error}
        </div>
      )}

      {isHost && (
        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border pt-3">
          <span className="text-xs text-ink-muted">
            Host controls: cancelling voids all active holds.
          </span>
          {confirmCancel ? (
            <div className="flex items-center gap-2">
              <Button
                type="button"
                variant="destructive"
                size="sm"
                disabled={cancelling}
                onClick={() => void handleCancelCrate()}
              >
                {cancelling ? "Cancelling..." : "Confirm cancel crate"}
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={cancelling}
                onClick={() => setConfirmCancel(false)}
              >
                Keep open
              </Button>
            </div>
          ) : (
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => setConfirmCancel(true)}
            >
              Cancel crate
            </Button>
          )}
        </div>
      )}
    </div>
  );
}
