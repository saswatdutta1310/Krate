import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { Link, useParams } from "react-router-dom";
import { ApiError, apiClient, toApiError } from "@/api/client";
import type { components } from "@/api/schema";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { formatMinorMoney } from "@/lib/format";
import { describePaymentState, type PaymentState } from "@/lib/payment";
import { resolveTierForSeats } from "@/lib/pricing";

type ProductDetail = components["schemas"]["ProductDetail"];

interface PurchaseAttempt {
  crateIdempotencyKey: string;
  joinIdempotencyKey: string;
  createdCrateId: string | null;
}

interface CheckoutOutcome {
  orderId: string;
  paymentId: string;
  paymentState: PaymentState;
}

function createIdempotencyKey(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `idem-${Date.now()}-${Math.random().toString(16).slice(2)}`;
}

function newPurchaseAttempt(): PurchaseAttempt {
  return {
    crateIdempotencyKey: createIdempotencyKey(),
    joinIdempotencyKey: createIdempotencyKey(),
    createdCrateId: null,
  };
}

export function SoloCheckoutPage() {
  const { productId = "" } = useParams();
  const [product, setProduct] = useState<ProductDetail | null>(null);
  const [loading, setLoading] = useState(true);
  const [paymentToken, setPaymentToken] = useState("pm_tok_visa_4242");
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [canRetrySameAttempt, setCanRetrySameAttempt] = useState(false);
  const [outcome, setOutcome] = useState<CheckoutOutcome | null>(null);

  const attemptRef = useRef<PurchaseAttempt>(newPurchaseAttempt());

  const loadProduct = useCallback(async () => {
    if (!productId) {
      setLoading(false);
      return;
    }
    setLoading(true);
    setError(null);
    try {
      const { data, error: apiErr, response } = await apiClient.GET(
        "/catalog/products/{productId}",
        {
          params: { path: { productId } },
        },
      );
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      setProduct(data);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load product.");
    } finally {
      setLoading(false);
    }
  }, [productId]);

  useEffect(() => {
    void loadProduct();
  }, [loadProduct]);

  async function executeAttempt() {
    if (!product) {
      return;
    }
    const trimmedToken = paymentToken.trim();
    if (!trimmedToken) {
      setError("Payment method token is required.");
      return;
    }

    setSubmitting(true);
    setError(null);
    setCanRetrySameAttempt(false);

    try {
      let crateId = attemptRef.current.createdCrateId;
      if (!crateId) {
        const crateRes = await apiClient.POST("/crates", {
          params: {
            header: {
              "Idempotency-Key": attemptRef.current.crateIdempotencyKey,
            },
          },
          body: {
            product_id: product.id,
            min_seats: 1,
            max_seats: 1,
            duration_hours: 1,
          },
        });
        if (crateRes.error || !crateRes.data) {
          throw toApiError(crateRes.error, crateRes.response);
        }
        crateId = crateRes.data.id;
        attemptRef.current.createdCrateId = crateId;
      }

      const joinRes = await apiClient.POST("/crates/{crateId}/join", {
        params: {
          path: { crateId },
          header: {
            "Idempotency-Key": attemptRef.current.joinIdempotencyKey,
          },
        },
        body: {
          payment_method_token: trimmedToken,
        },
      });
      if (joinRes.error || !joinRes.data) {
        throw toApiError(joinRes.error, joinRes.response);
      }

      setOutcome({
        orderId: joinRes.data.order_id,
        paymentId: joinRes.data.payment_id,
        paymentState: joinRes.data.seat.payment_state,
      });
    } catch (err) {
      setCanRetrySameAttempt(true);
      if (err instanceof ApiError) {
        setError(err.detail);
      } else {
        setError(
          "Network or timeout error. Retry safely with the same Idempotency-Key.",
        );
      }
    } finally {
      setSubmitting(false);
    }
  }

  function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    void executeAttempt();
  }

  function handleStartFreshAttempt() {
    attemptRef.current = newPurchaseAttempt();
    setOutcome(null);
    setError(null);
    setCanRetrySameAttempt(false);
  }

  if (loading) {
    return (
      <div
        role="status"
        className="rounded-lg border border-border bg-surface p-8 text-center font-mono-tabular text-xs uppercase tracking-wider text-ink-muted"
      >
        LOADING CHECKOUT...
      </div>
    );
  }

  if (!product) {
    return (
      <div className="mx-auto max-w-md space-y-4 rounded-lg border border-border bg-surface p-6">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          CHECKOUT UNAVAILABLE
        </p>
        <p className="text-sm text-ink-muted">
          {error ?? "Product not found."}
        </p>
        <Button asChild variant="outline" size="sm">
          <Link to="/catalog">Back to catalog</Link>
        </Button>
      </div>
    );
  }

  const soloTier = resolveTierForSeats(
    product.active_price_version?.tiers ?? [],
    1,
  );
  const outcomeInfo = outcome
    ? describePaymentState(outcome.paymentState)
    : null;

  return (
    <div className="mx-auto max-w-lg space-y-6">
      <div className="border-b border-border pb-4">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          SOLO CHECKOUT // 1 SEAT CRATE
        </p>
        <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
          {product.name}
        </h1>
      </div>

      <div className="rounded-lg border border-border bg-surface p-4 space-y-3">
        <div className="flex items-center justify-between">
          <span className="font-mono-tabular text-xs text-ink-muted">
            SOLO UNIT PRICE
          </span>
          <span className="font-mono-tabular text-lg font-semibold text-ink">
            {soloTier
              ? formatMinorMoney(
                  soloTier.unit_price.amount,
                  soloTier.unit_price.currency,
                )
              : "Requires multi-seat crate"}
          </span>
        </div>
        <div className="flex items-center justify-between border-t border-border pt-2 font-mono-tabular text-[11px] text-ink-subtle">
          <span>IDEMPOTENCY KEY</span>
          <span className="truncate max-w-56">
            {attemptRef.current.joinIdempotencyKey}
          </span>
        </div>
      </div>

      {outcome && outcomeInfo ? (
        <section
          role="status"
          aria-live="polite"
          className="space-y-4 rounded-lg border border-border bg-surface p-5"
        >
          <div className="flex items-center justify-between gap-2">
            <h2 className="text-base font-semibold text-ink">
              {outcomeInfo.headline}
            </h2>
            <Badge variant={outcomeInfo.badgeVariant}>
              {outcomeInfo.label}
            </Badge>
          </div>
          <p className="text-xs text-ink-muted">{outcomeInfo.description}</p>
          <dl className="space-y-1.5 border-t border-border pt-3 font-mono-tabular text-xs">
            <div className="flex justify-between gap-2">
              <dt className="text-ink-subtle">ORDER ID</dt>
              <dd className="text-ink">{outcome.orderId}</dd>
            </div>
            <div className="flex justify-between gap-2">
              <dt className="text-ink-subtle">PAYMENT ID</dt>
              <dd className="text-ink">{outcome.paymentId}</dd>
            </div>
          </dl>
          <div className="flex flex-wrap gap-2 pt-1">
            <Button asChild size="sm">
              <Link to={`/orders/${outcome.orderId}`}>View order status</Link>
            </Button>
            {outcome.paymentState === "CAPTURED" && (
              <Button asChild variant="secondary" size="sm">
                <Link to="/licenses">My licenses</Link>
              </Button>
            )}
          </div>
        </section>
      ) : (
        <form
          onSubmit={handleSubmit}
          className="space-y-4 rounded-lg border border-border bg-surface p-5"
        >
          {error && (
            <div
              role="alert"
              className="space-y-2 rounded-md border border-status-warn/40 bg-status-warn-soft p-3 text-xs text-ink"
            >
              <p>{error}</p>
              {canRetrySameAttempt && (
                <p className="font-mono-tabular text-[11px] text-ink-muted">
                  Retrying reuses the same Idempotency-Key so you will not be double-charged.
                </p>
              )}
            </div>
          )}

          <div className="space-y-1.5">
            <Label htmlFor="payment-method-token">Payment method token</Label>
            <Input
              id="payment-method-token"
              value={paymentToken}
              onChange={(e) => setPaymentToken(e.target.value)}
              className="font-mono-tabular"
            />
          </div>

          <div className="flex flex-col gap-2">
            <Button
              type="submit"
              disabled={submitting || !soloTier}
              className="w-full"
            >
              {submitting
                ? "Authorizing..."
                : canRetrySameAttempt
                  ? "Retry purchase"
                  : "Authorize & buy"}
            </Button>
            {canRetrySameAttempt && (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={handleStartFreshAttempt}
              >
                Start new purchase attempt
              </Button>
            )}
          </div>
        </form>
      )}
    </div>
  );
}
