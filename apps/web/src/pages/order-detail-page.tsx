import { useCallback, useEffect, useState } from "react";
import { Link, useParams } from "react-router-dom";
import { RefreshCw } from "lucide-react";
import { apiClient, toApiError } from "@/api/client";
import type { components } from "@/api/schema";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { formatMinorMoney } from "@/lib/format";
import { describePaymentState } from "@/lib/payment";

type OrderSummary = components["schemas"]["OrderSummary"];

export function OrderDetailPage() {
  const { orderId = "" } = useParams();
  const [order, setOrder] = useState<OrderSummary | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [notFound, setNotFound] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadOrder = useCallback(
    async (isRefresh = false) => {
      if (!orderId) {
        setNotFound(true);
        setLoading(false);
        return;
      }
      if (isRefresh) {
        setRefreshing(true);
      } else {
        setLoading(true);
      }
      setNotFound(false);
      setError(null);

      try {
        const { data, error: apiErr, response } = await apiClient.GET(
          "/checkout/orders/{orderId}",
          {
            params: { path: { orderId } },
          },
        );
        if (response.status === 404) {
          setNotFound(true);
          return;
        }
        if (apiErr || !data) {
          throw toApiError(apiErr, response);
        }
        setOrder(data);
      } catch (err) {
        setError(err instanceof Error ? err.message : "Failed to load order.");
      } finally {
        setLoading(false);
        setRefreshing(false);
      }
    },
    [orderId],
  );

  useEffect(() => {
    void loadOrder(false);
  }, [loadOrder]);

  if (loading) {
    return (
      <div
        role="status"
        className="rounded-lg border border-border bg-surface p-8 text-center font-mono-tabular text-xs uppercase tracking-wider text-ink-muted"
      >
        LOADING ORDER STATUS...
      </div>
    );
  }

  if (notFound) {
    return (
      <div className="mx-auto max-w-md space-y-4 rounded-lg border border-border bg-surface p-6">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          404 // ORDER NOT FOUND
        </p>
        <Button asChild variant="outline" size="sm">
          <Link to="/orders">Back to orders</Link>
        </Button>
      </div>
    );
  }

  if (error || !order) {
    return (
      <div
        role="alert"
        className="flex flex-col items-center gap-3 rounded-lg border border-status-danger/40 bg-status-danger-soft p-6 text-center"
      >
        <p className="text-sm text-ink">{error ?? "Failed to load order."}</p>
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => void loadOrder(false)}
        >
          Retry
        </Button>
      </div>
    );
  }

  const info = describePaymentState(order.payment_state);

  return (
    <div className="mx-auto max-w-2xl space-y-6">
      <div className="flex flex-col gap-3 border-b border-border pb-4 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <div className="flex items-center gap-2">
            <span className="font-mono-tabular text-xs text-ink-subtle">
              {order.id}
            </span>
            <Badge variant={info.badgeVariant}>{info.label}</Badge>
          </div>
          <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
            {order.product_name}
          </h1>
        </div>

        <div className="flex items-center gap-2">
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={refreshing}
            onClick={() => void loadOrder(true)}
          >
            <RefreshCw className="size-3.5" aria-hidden="true" />
            <span>{refreshing ? "Refreshing..." : "Refresh status"}</span>
          </Button>
          <Button asChild variant="outline" size="sm">
            <Link to="/orders">All orders</Link>
          </Button>
        </div>
      </div>

      <section
        role="status"
        aria-live="polite"
        className="space-y-4 rounded-lg border border-border bg-surface p-5"
      >
        <div className="space-y-1">
          <h2 className="text-base font-semibold text-ink">{info.headline}</h2>
          <p className="text-sm text-ink-muted">{info.description}</p>
        </div>

        <dl className="grid gap-3 border-t border-border pt-4 font-mono-tabular text-xs sm:grid-cols-2">
          <div className="slot-well rounded-md border border-border p-3">
            <dt className="text-ink-subtle">AUTHORIZED HOLD</dt>
            <dd className="mt-1 text-base font-semibold text-ink">
              {formatMinorMoney(
                order.authorized_amount.amount,
                order.authorized_amount.currency,
              )}
            </dd>
          </div>

          <div className="slot-well rounded-md border border-border p-3">
            <dt className="text-ink-subtle">FINAL CAPTURE</dt>
            <dd className="mt-1 text-base font-semibold text-ink">
              {order.final_amount
                ? formatMinorMoney(
                    order.final_amount.amount,
                    order.final_amount.currency,
                  )
                : "Pending settlement"}
            </dd>
          </div>
        </dl>

        {order.payment_state === "CAPTURED" && (
          <div className="flex justify-end border-t border-border pt-3">
            <Button asChild size="sm">
              <Link to="/licenses">View issued license key</Link>
            </Button>
          </div>
        )}
      </section>
    </div>
  );
}
