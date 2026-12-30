import { useCallback, useEffect, useState } from "react";
import { Link, useParams } from "react-router-dom";
import { apiClient, toApiError } from "@/api/client";
import type { components } from "@/api/schema";
import {
  ProductCard,
  type ProductSummary,
} from "@/components/catalog/product-card";
import { Button } from "@/components/ui/button";

type PageInfo = components["schemas"]["PageInfo"];

export function VendorStorefrontPage() {
  const { vendorId = "" } = useParams();
  const [items, setItems] = useState<ProductSummary[]>([]);
  const [pageInfo, setPageInfo] = useState<PageInfo>({
    next_cursor: null,
    has_more: false,
  });
  const [loading, setLoading] = useState(true);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadStorefront = useCallback(
    async (cursor?: string, append = false) => {
      if (!vendorId) {
        setLoading(false);
        return;
      }
      if (append) {
        setLoadingMore(true);
      } else {
        setLoading(true);
      }
      setError(null);

      try {
        const { data, error: apiErr, response } = await apiClient.GET(
          "/catalog/products",
          {
            params: {
              query: {
                vendor_id: vendorId,
                ...(cursor ? { cursor } : {}),
                limit: 12,
              },
            },
          },
        );
        if (apiErr || !data) {
          throw toApiError(apiErr, response);
        }
        setItems((prev) => (append ? [...prev, ...data.items] : data.items));
        setPageInfo(data.page);
      } catch (err) {
        setError(
          err instanceof Error ? err.message : "Failed to load vendor storefront.",
        );
      } finally {
        setLoading(false);
        setLoadingMore(false);
      }
    },
    [vendorId],
  );

  useEffect(() => {
    void loadStorefront();
  }, [loadStorefront]);

  const vendorName = items[0]?.vendor_name ?? "Vendor storefront";

  return (
    <div className="space-y-6">
      <div className="flex flex-col gap-3 border-b border-border pb-4 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            STOREFRONT // {vendorId}
          </p>
          <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
            {vendorName}
          </h1>
        </div>
        <Button asChild variant="outline" size="sm">
          <Link to="/catalog">All products</Link>
        </Button>
      </div>

      {loading ? (
        <div
          role="status"
          className="rounded-lg border border-border bg-surface p-8 text-center font-mono-tabular text-xs uppercase tracking-wider text-ink-muted"
        >
          LOADING STOREFRONT...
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
            onClick={() => void loadStorefront()}
          >
            Retry
          </Button>
        </div>
      ) : items.length === 0 ? (
        <div className="rounded-lg border border-border bg-surface p-8 text-center">
          <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            NO PUBLISHED PRODUCTS
          </p>
          <p className="mt-1 text-sm text-ink-muted">
            This vendor has no published products in the catalog yet.
          </p>
        </div>
      ) : (
        <>
          <div className="grid gap-4 md:grid-cols-2">
            {items.map((product) => (
              <ProductCard key={product.id} product={product} />
            ))}
          </div>

          {pageInfo.has_more && pageInfo.next_cursor && (
            <div className="flex justify-center pt-2">
              <Button
                type="button"
                variant="outline"
                disabled={loadingMore}
                onClick={() => {
                  if (pageInfo.next_cursor) {
                    void loadStorefront(pageInfo.next_cursor, true);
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
