import { useCallback, useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { apiClient, toApiError } from "@/api/client";
import type { components } from "@/api/schema";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { formatMinorMoney } from "@/lib/format";
import { describePaymentState } from "@/lib/payment";

type OrderSummary = components["schemas"]["OrderSummary"];
type PageInfo = components["schemas"]["PageInfo"];

export function OrdersPage() {
  const [orders, setOrders] = useState<OrderSummary[]>([]);
  const [pageInfo, setPageInfo] = useState<PageInfo>({
    next_cursor: null,
    has_more: false,
  });
  const [loading, setLoading] = useState(true);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadOrders = useCallback(async (cursor?: string, append = false) => {
    if (append) {
      setLoadingMore(true);
    } else {
      setLoading(true);
    }
    setError(null);

    try {
      const { data, error: apiErr, response } = await apiClient.GET(
        "/checkout/orders",
        {
          params: {
            query: {
              ...(cursor ? { cursor } : {}),
              limit: 20,
            },
          },
        },
      );
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      setOrders((prev) => (append ? [...prev, ...data.items] : data.items));
      setPageInfo(data.page);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load orders.");
    } finally {
      setLoading(false);
      setLoadingMore(false);
    }
  }, []);

  useEffect(() => {
    void loadOrders();
  }, [loadOrders]);

  return (
    <div className="space-y-6">
      <div className="flex flex-col gap-3 border-b border-border pb-4 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            CHECKOUT LEDGER // ORDERS
          </p>
          <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
            Orders
          </h1>
        </div>
        <Button asChild variant="outline" size="sm">
          <Link to="/licenses">My licenses</Link>
        </Button>
      </div>

      {loading ? (
        <div
          role="status"
          className="rounded-lg border border-border bg-surface p-8 text-center font-mono-tabular text-xs uppercase tracking-wider text-ink-muted"
        >
          LOADING ORDERS...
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
            onClick={() => void loadOrders()}
          >
            Retry
          </Button>
        </div>
      ) : orders.length === 0 ? (
        <div className="rounded-lg border border-border bg-surface p-8 text-center">
          <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            NO ORDERS YET
          </p>
          <p className="mt-1 text-sm text-ink-muted">
            Join a crate or purchase a solo seat from the catalog.
          </p>
        </div>
      ) : (
        <>
          <div className="space-y-3">
            {orders.map((order) => {
              const info = describePaymentState(order.payment_state);
              const displayAmount = order.final_amount ?? order.authorized_amount;

              return (
                <article
                  key={order.id}
                  className="flex flex-col justify-between gap-3 rounded-lg border border-border bg-surface p-4 sm:flex-row sm:items-center"
                >
                  <div className="space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-mono-tabular text-xs text-ink-subtle">
                        {order.id}
                      </span>
                      <Badge variant={info.badgeVariant}>{info.label}</Badge>
                    </div>
                    <h2 className="text-base font-semibold text-ink">
                      {order.product_name}
                    </h2>
                    <p className="text-xs text-ink-muted">{info.headline}</p>
                  </div>

                  <div className="flex items-center justify-between gap-4 sm:justify-end">
                    <div className="text-right font-mono-tabular">
                      <div className="text-sm font-semibold text-ink">
                        {formatMinorMoney(
                          displayAmount.amount,
                          displayAmount.currency,
                        )}
                      </div>
                      <div className="text-[11px] text-ink-muted">
                        {order.final_amount ? "FINAL" : "AUTHORIZED HOLD"}
                      </div>
                    </div>
                    <Button asChild variant="outline" size="sm">
                      <Link to={`/orders/${order.id}`}>Inspect</Link>
                    </Button>
                  </div>
                </article>
              );
            })}
          </div>

          {pageInfo.has_more && pageInfo.next_cursor && (
            <div className="flex justify-center pt-2">
              <Button
                type="button"
                variant="outline"
                disabled={loadingMore}
                onClick={() => {
                  if (pageInfo.next_cursor) {
                    void loadOrders(pageInfo.next_cursor, true);
                  }
                }}
              >
                {loadingMore ? "Loading more..." : "Load more"}
              </Button>
            </div>
          )}
        </>
      )}
    </div>
  );
}
