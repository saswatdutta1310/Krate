import { useCallback, useEffect, useState } from "react";
import { RefreshCw, X } from "lucide-react";
import { useLocation } from "react-router-dom";
import {
  apiClient,
  getIdempotencyRecords,
  subscribeIdempotencyRecords,
  type IdempotencyRecord,
} from "@/api/client";
import type { components } from "@/api/schema";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { BreakItPanel } from "@/components/xray/break-it-panel";
import { useAuth } from "@/lib/auth-context";
import { normalizeCrateCode, type CrateDetail } from "@/lib/crate";
import { useOptionalDemo } from "@/lib/demo-context";
import { formatMinorMoney } from "@/lib/format";
import { describePaymentState } from "@/lib/payment";
import { cn } from "@/lib/utils";

type OrderSummary = components["schemas"]["OrderSummary"];
type InventoryLedgerEntry = components["schemas"]["InventoryLedgerEntry"];

export type XRayTab = "timeline" | "break-it";

interface XRayDrawerProps {
  open: boolean;
  initialTab?: XRayTab;
  onClose: () => void;
}

export function XRayDrawer({
  open,
  initialTab = "timeline",
  onClose,
}: XRayDrawerProps) {
  const { status: authStatus } = useAuth();
  const demo = useOptionalDemo();
  const demoSession = demo?.session ?? null;
  const location = useLocation();

  const [activeTab, setActiveTab] = useState<XRayTab>(initialTab);
  const [crateDetail, setCrateDetail] = useState<CrateDetail | null>(null);
  const [orders, setOrders] = useState<OrderSummary[]>([]);
  const [ledger, setLedger] = useState<InventoryLedgerEntry[]>([]);
  const [ledgerNote, setLedgerNote] = useState<string | null>(null);
  const [idempotency, setIdempotency] = useState<IdempotencyRecord[]>(() => [
    ...getIdempotencyRecords(),
  ]);
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    return subscribeIdempotencyRecords(() => {
      setIdempotency([...getIdempotencyRecords()]);
    });
  }, []);

  const refreshData = useCallback(async () => {
    if (!open) {
      return;
    }
    setLoading(true);
    setLedgerNote(null);

    try {
      const codeMatch = /^\/c\/([^/]+)/i.exec(location.pathname);
      const targetCode = codeMatch?.[1]
        ? normalizeCrateCode(codeMatch[1])
        : demoSession?.seeded_crate_code ?? null;

      let productId = "prd_01JX8100000000000000000001";

      if (targetCode) {
        const previewRes = await apiClient.GET("/crates/code/{code}", {
          params: { path: { code: targetCode } },
        });
        if (previewRes.data) {
          productId = previewRes.data.product_id;
          if (authStatus === "authenticated") {
            const detailRes = await apiClient.GET("/crates/{crateId}", {
              params: { path: { crateId: previewRes.data.id } },
            });
            setCrateDetail(detailRes.data ?? null);
          } else {
            setCrateDetail(null);
          }
        }
      } else {
        setCrateDetail(null);
      }

      if (authStatus === "authenticated") {
        const [ordersRes, ledgerRes] = await Promise.all([
          apiClient.GET("/checkout/orders", {
            params: { query: { limit: 10 } },
          }),
          apiClient.GET("/vendor/products/{productId}/inventory/ledger", {
            params: {
              path: { productId },
              query: { limit: 10 },
            },
          }),
        ]);

        setOrders(ordersRes.data?.items ?? []);

        if (ledgerRes.response.status === 403) {
          setLedger([]);
          setLedgerNote("Switch to Vendor persona to inspect vendor ledger.");
        } else {
          setLedger(ledgerRes.data?.items ?? []);
        }
      } else {
        setOrders([]);
        setLedger([]);
        setLedgerNote("Sign in or pick a persona to inspect holds and ledger.");
      }
    } finally {
      setLoading(false);
    }
  }, [authStatus, demoSession?.seeded_crate_code, location.pathname, open]);

  useEffect(() => {
    if (open) {
      setActiveTab(initialTab);
      void refreshData();
    }
  }, [initialTab, open, refreshData]);

  if (!open) {
    return null;
  }

  return (
    <div
      className="fixed inset-0 z-50 flex justify-end bg-black/40"
      role="presentation"
      onClick={(e) => {
        if (e.target === e.currentTarget) {
          onClose();
        }
      }}
    >
      <aside
        role="dialog"
        aria-modal="true"
        aria-label="X-Ray timeline drawer"
        className="flex h-full w-full max-w-lg flex-col border-l border-border bg-surface shadow-xl"
      >
        <div className="flex items-center justify-between border-b border-border px-4 py-3">
          <div>
            <p className="font-mono-tabular text-[11px] uppercase tracking-wider text-accent">
              SYSTEM X-RAY
            </p>
            <h2 className="text-base font-semibold text-ink">
              Holds, idempotency &amp; ledger
            </h2>
          </div>
          <div className="flex items-center gap-1.5">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={loading}
              onClick={() => void refreshData()}
            >
              <RefreshCw
                className={loading ? "animate-spin" : undefined}
                aria-hidden="true"
              />
              Refresh
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label="Close X-Ray drawer"
              onClick={onClose}
            >
              <X aria-hidden="true" />
            </Button>
          </div>
        </div>

        <div className="flex items-center gap-1 border-b border-border bg-sunken px-4 py-2">
          <button
            type="button"
            onClick={() => setActiveTab("timeline")}
            className={cn(
              "rounded-sm px-2.5 py-1 font-mono-tabular text-xs font-medium cursor-pointer",
              activeTab === "timeline"
                ? "bg-surface text-ink shadow-xs"
                : "text-ink-muted hover:text-ink",
            )}
          >
            Timeline
          </button>
          <button
            type="button"
            onClick={() => setActiveTab("break-it")}
            className={cn(
              "rounded-sm px-2.5 py-1 font-mono-tabular text-xs font-medium cursor-pointer",
              activeTab === "break-it"
                ? "bg-surface text-ink shadow-xs"
                : "text-ink-muted hover:text-ink",
            )}
          >
            Break It
          </button>
        </div>

        <div className="flex-1 space-y-5 overflow-y-auto p-4">
          {activeTab === "break-it" ? (
            <BreakItPanel onScenarioComplete={() => void refreshData()} />
          ) : (
            <>
          <section aria-label="Holds and payment states" className="space-y-2">
            <h3 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
              HOLDS &amp; PAYMENT STATES
            </h3>
            {crateDetail && crateDetail.seats.length > 0 ? (
              <ul className="space-y-2">
                {crateDetail.seats.map((seat) => {
                  const paymentMeta = describePaymentState(seat.payment_state);
                  return (
                    <li
                      key={seat.id}
                      className="flex items-center justify-between gap-2 rounded-md border border-border bg-sunken px-3 py-2 text-xs"
                    >
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <Badge variant={paymentMeta.badgeVariant}>
                            {paymentMeta.label}
                          </Badge>
                          <span className="truncate font-mono-tabular text-ink">
                            {seat.payment_id}
                          </span>
                        </div>
                        <p className="mt-1 truncate font-mono-tabular text-[11px] text-ink-muted">
                          seat {seat.id} · user {seat.user_id}
                        </p>
                      </div>
                      <div className="text-right font-mono-tabular">
                        <div className="font-semibold text-ink">
                          {formatMinorMoney(
                            seat.authorized_amount.amount,
                            seat.authorized_amount.currency,
                          )}
                        </div>
                        {seat.captured_amount && (
                          <div className="text-[11px] text-status-ok">
                            captured{" "}
                            {formatMinorMoney(
                              seat.captured_amount.amount,
                              seat.captured_amount.currency,
                            )}
                          </div>
                        )}
                      </div>
                    </li>
                  );
                })}
              </ul>
            ) : orders.length > 0 ? (
              <ul className="space-y-2">
                {orders.map((order) => {
                  const paymentMeta = describePaymentState(order.payment_state);
                  return (
                    <li
                      key={order.id}
                      className="flex items-center justify-between gap-2 rounded-md border border-border bg-sunken px-3 py-2 text-xs"
                    >
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <Badge variant={paymentMeta.badgeVariant}>
                            {paymentMeta.label}
                          </Badge>
                          <span className="truncate font-medium text-ink">
                            {order.product_name}
                          </span>
                        </div>
                        <p className="mt-1 truncate font-mono-tabular text-[11px] text-ink-muted">
                          order {order.id}
                        </p>
                      </div>
                      <span className="font-mono-tabular font-semibold text-ink">
                        {formatMinorMoney(
                          order.authorized_amount.amount,
                          order.authorized_amount.currency,
                        )}
                      </span>
                    </li>
                  );
                })}
              </ul>
            ) : (
              <p className="rounded-md border border-border bg-sunken px-3 py-2 text-xs text-ink-muted">
                No holds or orders recorded yet for this view.
              </p>
            )}
          </section>

          <section aria-label="Idempotency outcomes" className="space-y-2">
            <h3 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
              IDEMPOTENCY OUTCOMES
            </h3>
            {idempotency.length > 0 ? (
              <ul className="space-y-2">
                {idempotency.map((item) => (
                  <li
                    key={item.id}
                    className="rounded-md border border-border bg-sunken px-3 py-2 font-mono-tabular text-xs"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-semibold text-ink">
                        {item.method} {item.path}
                      </span>
                      <Badge
                        variant={
                          item.status >= 200 && item.status < 300
                            ? "ok"
                            : item.status === 409
                              ? "warn"
                              : "danger"
                        }
                      >
                        {item.status} {item.outcome}
                      </Badge>
                    </div>
                    <p className="mt-1 truncate text-[11px] text-ink-muted">
                      key: {item.idempotencyKey}
                    </p>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="rounded-md border border-border bg-sunken px-3 py-2 text-xs text-ink-muted">
                Run a mutation (create, join, leave, cancel) to see Idempotency-Key outcomes.
              </p>
            )}
          </section>

          <section aria-label="Inventory ledger events" className="space-y-2">
            <h3 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
              INVENTORY LEDGER EVENTS
            </h3>
            {ledgerNote ? (
              <p className="rounded-md border border-border bg-sunken px-3 py-2 text-xs text-ink-muted">
                {ledgerNote}
              </p>
            ) : ledger.length > 0 ? (
              <ul className="space-y-2">
                {ledger.map((entry) => (
                  <li
                    key={entry.id}
                    className="flex items-center justify-between gap-2 rounded-md border border-border bg-sunken px-3 py-2 font-mono-tabular text-xs"
                  >
                    <div className="min-w-0">
                      <div className="font-semibold text-ink">
                        {entry.reason}
                      </div>
                      <p className="truncate text-[11px] text-ink-muted">
                        ref {entry.reference_id}
                      </p>
                    </div>
                    <Badge variant={entry.delta >= 0 ? "ok" : "accent"}>
                      {entry.delta >= 0 ? `+${entry.delta}` : entry.delta}
                    </Badge>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="rounded-md border border-border bg-sunken px-3 py-2 text-xs text-ink-muted">
                No ledger entries for this product yet.
              </p>
            )}
          </section>
            </>
          )}
        </div>
      </aside>
    </div>
  );
}
