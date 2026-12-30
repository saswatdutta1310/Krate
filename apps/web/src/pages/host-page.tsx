import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { ApiError, apiClient, toApiError } from "@/api/client";
import type { components } from "@/api/schema";
import { PriceLadder } from "@/components/catalog/price-ladder";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { formatMinorMoney } from "@/lib/format";
import { createIdempotencyKey } from "@/lib/idempotency";
import { resolveTierForSeats } from "@/lib/pricing";

type ProductSummary = components["schemas"]["ProductSummary"];
type ProductDetail = components["schemas"]["ProductDetail"];

export function HostPage() {
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const initialProductId = searchParams.get("productId") ?? "";

  const [products, setProducts] = useState<ProductSummary[]>([]);
  const [selectedProductId, setSelectedProductId] = useState(initialProductId);
  const [selectedProduct, setSelectedProduct] = useState<ProductDetail | null>(null);
  const [loadingProducts, setLoadingProducts] = useState(true);
  const [loadingDetail, setLoadingDetail] = useState(false);

  const [minSeatsInput, setMinSeatsInput] = useState("5");
  const [maxSeatsInput, setMaxSeatsInput] = useState("15");
  const [durationHoursInput, setDurationHoursInput] = useState("24");

  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  const idempotencyKeyRef = useRef<string>(createIdempotencyKey());
  const lastPayloadHashRef = useRef<string>("");

  const loadProducts = useCallback(async () => {
    setLoadingProducts(true);
    setError(null);
    try {
      const { data, error: apiErr, response } = await apiClient.GET(
        "/catalog/products",
        {
          params: { query: { limit: 50 } },
        },
      );
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      setProducts(data.items);
      if (!selectedProductId && data.items[0]) {
        setSelectedProductId(data.items[0].id);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load products.");
    } finally {
      setLoadingProducts(false);
    }
  }, [selectedProductId]);

  useEffect(() => {
    void loadProducts();
  }, [loadProducts]);

  useEffect(() => {
    if (!selectedProductId) {
      setSelectedProduct(null);
      return;
    }
    let cancelled = false;
    setLoadingDetail(true);
    apiClient
      .GET("/catalog/products/{productId}", {
        params: { path: { productId: selectedProductId } },
      })
      .then(({ data, error: apiErr, response }) => {
        if (cancelled) {
          return;
        }
        if (apiErr || !data) {
          throw toApiError(apiErr, response);
        }
        setSelectedProduct(data);
        const tiers = data.active_price_version?.tiers ?? [];
        const sorted = [...tiers].sort((a, b) => a.min_qty - b.min_qty);
        const firstMinQty = sorted[0]?.min_qty ?? 1;
        setMinSeatsInput((prev) => {
          const parsed = Number.parseInt(prev, 10);
          if (Number.isInteger(parsed) && parsed >= firstMinQty) {
            return prev;
          }
          return String(Math.min(25, Math.max(firstMinQty, 5)));
        });
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          setError(
            err instanceof Error ? err.message : "Failed to load product details.",
          );
        }
      })
      .finally(() => {
        if (!cancelled) {
          setLoadingDetail(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [selectedProductId]);

  const minSeats = Number.parseInt(minSeatsInput, 10);
  const maxSeats = Number.parseInt(maxSeatsInput, 10);
  const durationHours = Number.parseInt(durationHoursInput, 10);

  const activeTiers = useMemo(
    () => selectedProduct?.active_price_version?.tiers ?? [],
    [selectedProduct],
  );
  const lowestTierMinQty = useMemo(() => {
    if (activeTiers.length === 0) {
      return 1;
    }
    return Math.min(...activeTiers.map((t) => t.min_qty));
  }, [activeTiers]);

  const promisedMaxTier = useMemo(() => {
    if (!Number.isInteger(minSeats) || minSeats < 1) {
      return null;
    }
    return resolveTierForSeats(activeTiers, minSeats);
  }, [activeTiers, minSeats]);

  function validateForm(): Record<string, string> {
    const next: Record<string, string> = {};
    if (!selectedProductId) {
      next.product_id = "Select a published product.";
    }
    if (!Number.isInteger(minSeats) || minSeats < 1 || minSeats > 25) {
      next.min_seats = "Minimum seats must be between 1 and 25.";
    } else if (minSeats < lowestTierMinQty) {
      next.min_seats = `Minimum seats must be at least ${lowestTierMinQty} (the first price tier).`;
    }
    if (!Number.isInteger(maxSeats) || maxSeats < 1 || maxSeats > 25) {
      next.max_seats = "Maximum seats must be between 1 and 25.";
    } else if (Number.isInteger(minSeats) && maxSeats < minSeats) {
      next.max_seats = "Maximum seats must be at least minimum seats.";
    }
    if (
      !Number.isInteger(durationHours) ||
      durationHours < 1 ||
      durationHours > 48
    ) {
      next.duration_hours = "Duration must be between 1 and 48 hours.";
    }
    return next;
  }

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const validation = validateForm();
    setFieldErrors(validation);
    if (Object.keys(validation).length > 0) {
      return;
    }

    const payload = {
      product_id: selectedProductId,
      min_seats: minSeats,
      max_seats: maxSeats,
      duration_hours: durationHours,
    };
    const payloadHash = JSON.stringify(payload);
    if (lastPayloadHashRef.current !== payloadHash) {
      idempotencyKeyRef.current = createIdempotencyKey();
      lastPayloadHashRef.current = payloadHash;
    }

    setSubmitting(true);
    setError(null);

    try {
      const { data, error: apiErr, response } = await apiClient.POST("/crates", {
        params: {
          header: {
            "Idempotency-Key": idempotencyKeyRef.current,
          },
        },
        body: payload,
      });
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      void navigate(`/c/${data.code}`);
    } catch (err) {
      if (err instanceof ApiError) {
        setFieldErrors(err.fieldErrors);
        setError(err.detail);
      } else {
        setError(err instanceof Error ? err.message : "Failed to create crate.");
      }
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <div className="space-y-6">
      <div className="flex flex-col gap-3 border-b border-border pb-4 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            HOST WORKBENCH
          </p>
          <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
            Host a crate
          </h1>
        </div>
        <Button asChild variant="outline" size="sm">
          <Link to="/catalog">Browse catalog</Link>
        </Button>
      </div>

      {loadingProducts ? (
        <div
          role="status"
          className="rounded-lg border border-border bg-surface p-6 text-center font-mono-tabular text-xs uppercase tracking-wider text-ink-muted"
        >
          LOADING PUBLISHED PRODUCTS...
        </div>
      ) : (
        <div className="grid gap-6 lg:grid-cols-3">
          <form
            onSubmit={(e) => void handleSubmit(e)}
            className="space-y-4 rounded-lg border border-border bg-surface p-4 lg:col-span-2"
            noValidate
          >
            <div className="space-y-1.5">
              <Label htmlFor="host-product">Product</Label>
              <select
                id="host-product"
                name="product_id"
                value={selectedProductId}
                onChange={(e) => setSelectedProductId(e.target.value)}
                aria-invalid={Boolean(fieldErrors.product_id)}
                className="flex h-9 w-full rounded-md border border-border-strong bg-sunken px-3 py-1.5 text-sm text-ink"
              >
                <option value="">Select a product</option>
                {products.map((product) => (
                  <option key={product.id} value={product.id}>
                    {product.name} — {product.vendor_name}
                  </option>
                ))}
              </select>
              {fieldErrors.product_id && (
                <p className="text-xs text-status-danger">{fieldErrors.product_id}</p>
              )}
            </div>

            <div className="grid gap-4 sm:grid-cols-3">
              <div className="space-y-1.5">
                <Label htmlFor="host-min-seats">Min seats (1–25)</Label>
                <Input
                  id="host-min-seats"
                  name="min_seats"
                  type="number"
                  min={1}
                  max={25}
                  value={minSeatsInput}
                  onChange={(e) => setMinSeatsInput(e.target.value)}
                  aria-invalid={Boolean(fieldErrors.min_seats)}
                />
                {fieldErrors.min_seats && (
                  <p className="text-xs text-status-danger">{fieldErrors.min_seats}</p>
                )}
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="host-max-seats">Max seats (1–25)</Label>
                <Input
                  id="host-max-seats"
                  name="max_seats"
                  type="number"
                  min={1}
                  max={25}
                  value={maxSeatsInput}
                  onChange={(e) => setMaxSeatsInput(e.target.value)}
                  aria-invalid={Boolean(fieldErrors.max_seats)}
                />
                {fieldErrors.max_seats && (
                  <p className="text-xs text-status-danger">{fieldErrors.max_seats}</p>
                )}
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="host-duration">Duration (hours, 1–48)</Label>
                <Input
                  id="host-duration"
                  name="duration_hours"
                  type="number"
                  min={1}
                  max={48}
                  value={durationHoursInput}
                  onChange={(e) => setDurationHoursInput(e.target.value)}
                  aria-invalid={Boolean(fieldErrors.duration_hours)}
                />
                {fieldErrors.duration_hours && (
                  <p className="text-xs text-status-danger">
                    {fieldErrors.duration_hours}
                  </p>
                )}
              </div>
            </div>

            {promisedMaxTier && (
              <div className="rounded-md border border-border bg-sunken p-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
                    GUARANTEED MAXIMUM AT {minSeats} SEATS
                  </span>
                  <span className="font-mono-tabular text-sm font-semibold text-ink">
                    {formatMinorMoney(
                      promisedMaxTier.unit_price.amount,
                      promisedMaxTier.unit_price.currency,
                    )}{" "}
                    / seat
                  </span>
                </div>
                <p className="mt-1 text-xs text-ink-muted">
                  Members authorize this ceiling when joining and settle at the final unlocked tier.
                </p>
              </div>
            )}

            {error && (
              <div
                role="alert"
                className="rounded-md border border-status-danger/40 bg-status-danger-soft px-3 py-2 text-xs text-ink"
              >
                {error}
              </div>
            )}

            <div className="flex items-center justify-between gap-3 border-t border-border pt-3">
              <p className="text-xs text-ink-muted">
                Pins the product&apos;s active price version and generates a 6-character invite code.
              </p>
              <Button type="submit" disabled={submitting || loadingDetail}>
                {submitting ? "Creating crate..." : "Create crate"}
              </Button>
            </div>
          </form>

          <aside className="space-y-4">
            {selectedProduct ? (
              <div className="space-y-3">
                <div className="flex items-center justify-between rounded-lg border border-border bg-surface px-4 py-3">
                  <div>
                    <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
                      INVENTORY
                    </p>
                    <p className="text-sm font-medium text-ink">
                      {selectedProduct.available_keys} keys available
                    </p>
                  </div>
                  <Badge variant={selectedProduct.available_keys > 0 ? "ok" : "warn"}>
                    v{selectedProduct.version}
                  </Badge>
                </div>
                <PriceLadder priceVersion={selectedProduct.active_price_version} />
              </div>
            ) : (
              <div className="rounded-lg border border-border bg-surface p-4 text-xs text-ink-muted">
                Select a product to inspect its pinned price ladder.
              </div>
            )}
          </aside>
        </div>
      )}
    </div>
  );
}
