import { useCallback, useEffect, useState } from "react";
import { Link, useParams } from "react-router-dom";
import { apiClient, toApiError } from "@/api/client";
import type { components } from "@/api/schema";
import { PriceLadder } from "@/components/catalog/price-ladder";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";

type ProductDetail = components["schemas"]["ProductDetail"];

export function ProductPage() {
  const { productId = "" } = useParams();
  const [product, setProduct] = useState<ProductDetail | null>(null);
  const [loading, setLoading] = useState(true);
  const [notFound, setNotFound] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadProduct = useCallback(async () => {
    if (!productId) {
      setNotFound(true);
      setLoading(false);
      return;
    }
    setLoading(true);
    setNotFound(false);
    setError(null);

    try {
      const { data, error: apiErr, response } = await apiClient.GET(
        "/catalog/products/{productId}",
        {
          params: { path: { productId } },
        },
      );
      if (response.status === 404) {
        setNotFound(true);
        return;
      }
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

  if (loading) {
    return (
      <div
        role="status"
        className="rounded-lg border border-border bg-surface p-8 text-center font-mono-tabular text-xs uppercase tracking-wider text-ink-muted"
      >
        LOADING PRODUCT MANIFEST...
      </div>
    );
  }

  if (notFound) {
    return (
      <div className="mx-auto max-w-md space-y-4 rounded-lg border border-border bg-surface p-6">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          404 // PRODUCT NOT FOUND
        </p>
        <h1 className="text-lg font-semibold text-ink">
          This product is unavailable or unpublished.
        </h1>
        <Button asChild variant="outline" size="sm">
          <Link to="/catalog">Back to catalog</Link>
        </Button>
      </div>
    );
  }

  if (error || !product) {
    return (
      <div
        role="alert"
        className="flex flex-col items-center gap-3 rounded-lg border border-status-danger/40 bg-status-danger-soft p-6 text-center"
      >
        <p className="text-sm text-ink">{error ?? "Failed to load product."}</p>
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => void loadProduct()}
        >
          Retry
        </Button>
      </div>
    );
  }

  return (
    <div className="space-y-6">
      <div className="flex flex-col gap-3 border-b border-border pb-4 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <div className="flex flex-wrap items-center gap-2">
            <Badge variant="neutral">{product.category}</Badge>
            <Badge variant={product.available_keys > 0 ? "ok" : "warn"}>
              {product.available_keys} KEYS IN STOCK
            </Badge>
            <span className="font-mono-tabular text-xs text-ink-subtle">
              v{product.version}
            </span>
          </div>
          <h1 className="mt-1.5 text-2xl font-semibold tracking-tight text-ink">
            {product.name}
          </h1>
          <p className="mt-1 text-sm text-ink-muted">
            by{" "}
            <Link
              to={`/vendors/${product.vendor_id}`}
              className="font-medium text-accent hover:underline"
            >
              {product.vendor_name}
            </Link>
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <Button asChild variant="outline" size="sm">
            <Link to="/catalog">Catalog</Link>
          </Button>
          <Button asChild variant="secondary" size="sm">
            <Link to={`/host?productId=${product.id}`}>Host a crate</Link>
          </Button>
          <Button asChild variant="secondary" size="sm">
            <Link to="/join">Join a crate</Link>
          </Button>
          <Button asChild size="sm">
            <Link to={`/checkout/${product.id}`}>Buy solo</Link>
          </Button>
        </div>
      </div>

      <div className="grid gap-6 lg:grid-cols-3">
        <div className="space-y-4 lg:col-span-2">
          <PriceLadder priceVersion={product.active_price_version} />
        </div>

        <aside className="space-y-4 rounded-lg border border-border bg-surface p-4">
          <h2 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            SPECIFICATION
          </h2>
          <p className="text-sm text-ink">{product.summary}</p>
          <p className="text-xs leading-relaxed text-ink-muted">
            {product.description}
          </p>
          <dl className="space-y-2 border-t border-border pt-3 font-mono-tabular text-xs">
            <div className="flex justify-between gap-2">
              <dt className="text-ink-subtle">SLUG</dt>
              <dd className="text-ink">{product.slug}</dd>
            </div>
            <div className="flex justify-between gap-2">
              <dt className="text-ink-subtle">INVENTORY</dt>
              <dd className="text-ink">{product.available_keys} keys</dd>
            </div>
            <div className="flex justify-between gap-2">
              <dt className="text-ink-subtle">LICENSE</dt>
              <dd className="text-ink">1 key / seat</dd>
            </div>
          </dl>
        </aside>
      </div>
    </div>
  );
}
