import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { Search } from "lucide-react";
import { useSearchParams } from "react-router-dom";
import { apiClient, toApiError } from "@/api/client";
import type { components } from "@/api/schema";
import {
  ProductCard,
  type ProductSummary,
} from "@/components/catalog/product-card";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

type PageInfo = components["schemas"]["PageInfo"];

const CATEGORIES = ["all", "cli-tools", "observability", "devtools", "assets"] as const;
const SEARCH_DEBOUNCE_MS = 200;

function isAbortError(err: unknown): boolean {
  return (
    err instanceof DOMException && err.name === "AbortError"
  ) || (err instanceof Error && err.name === "AbortError");
}

export function CatalogPage() {
  const [searchParams, setSearchParams] = useSearchParams();

  const urlQuery = searchParams.get("q") ?? "";
  const urlCategory = searchParams.get("category") ?? "all";
  const urlVendorId = searchParams.get("vendor_id") ?? "";

  const [searchInput, setSearchInput] = useState(urlQuery);
  const [items, setItems] = useState<ProductSummary[]>([]);
  const [pageInfo, setPageInfo] = useState<PageInfo>({
    next_cursor: null,
    has_more: false,
  });
  const [loading, setLoading] = useState(true);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const abortControllerRef = useRef<AbortController | null>(null);
  const requestSeqRef = useRef(0);

  useEffect(() => {
    setSearchInput(urlQuery);
  }, [urlQuery]);

  const updateParams = useCallback(
    (patch: { q?: string; category?: string; vendor_id?: string }) => {
      setSearchParams(
        (prev) => {
          const next = new URLSearchParams(prev);
          if (patch.q !== undefined) {
            const trimmed = patch.q.trim();
            if (trimmed) {
              next.set("q", trimmed);
            } else {
              next.delete("q");
            }
          }
          if (patch.category !== undefined) {
            if (patch.category && patch.category !== "all") {
              next.set("category", patch.category);
            } else {
              next.delete("category");
            }
          }
          if (patch.vendor_id !== undefined) {
            if (patch.vendor_id) {
              next.set("vendor_id", patch.vendor_id);
            } else {
              next.delete("vendor_id");
            }
          }
          return next;
        },
        { replace: true },
      );
    },
    [setSearchParams],
  );

  useEffect(() => {
    const trimmed = searchInput.trim();
    if (trimmed === urlQuery) {
      return;
    }
    const timer = window.setTimeout(() => {
      updateParams({ q: trimmed });
    }, SEARCH_DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [searchInput, urlQuery, updateParams]);

  const loadPage = useCallback(
    async (opts: {
      cursor?: string;
      append: boolean;
      cat: string;
      q: string;
      vendorId: string;
    }) => {
      if (!opts.append) {
        abortControllerRef.current?.abort();
      }
      const controller = new AbortController();
      abortControllerRef.current = controller;
      const requestId = ++requestSeqRef.current;

      if (opts.append) {
        setLoadingMore(true);
      } else {
        setLoading(true);
      }
      setError(null);

      try {
        if (opts.q) {
          const { data, error: apiErr, response } = await apiClient.GET("/search", {
            signal: controller.signal,
            params: {
              query: {
                q: opts.q,
                ...(opts.cat !== "all" ? { category: opts.cat } : {}),
                ...(opts.cursor ? { cursor: opts.cursor } : {}),
                limit: 6,
              },
            },
          });
          if (requestId !== requestSeqRef.current || controller.signal.aborted) {
            return;
          }
          if (apiErr || !data) {
            throw toApiError(apiErr, response);
          }
          const filteredByVendor = opts.vendorId
            ? data.items.filter((item) => item.vendor_id === opts.vendorId)
            : data.items;
          setItems((prev) =>
            opts.append ? [...prev, ...filteredByVendor] : filteredByVendor,
          );
          setPageInfo(data.page);
        } else {
          const { data, error: apiErr, response } = await apiClient.GET(
            "/catalog/products",
            {
              signal: controller.signal,
              params: {
                query: {
                  ...(opts.cat !== "all" ? { category: opts.cat } : {}),
                  ...(opts.vendorId ? { vendor_id: opts.vendorId } : {}),
                  ...(opts.cursor ? { cursor: opts.cursor } : {}),
                  limit: 6,
                },
              },
            },
          );
          if (requestId !== requestSeqRef.current || controller.signal.aborted) {
            return;
          }
          if (apiErr || !data) {
            throw toApiError(apiErr, response);
          }
          setItems((prev) => (opts.append ? [...prev, ...data.items] : data.items));
          setPageInfo(data.page);
        }
      } catch (err) {
        if (
          isAbortError(err) ||
          controller.signal.aborted ||
          requestId !== requestSeqRef.current
        ) {
          return;
        }
        setError(
          err instanceof Error ? err.message : "Failed to load catalog products.",
        );
      } finally {
        if (requestId === requestSeqRef.current) {
          setLoading(false);
          setLoadingMore(false);
        }
      }
    },
    [],
  );

  useEffect(() => {
    void loadPage({
      append: false,
      cat: urlCategory,
      q: urlQuery,
      vendorId: urlVendorId,
    });
    return () => {
      abortControllerRef.current?.abort();
    };
  }, [urlCategory, urlQuery, urlVendorId, loadPage]);

  function handleSearchSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    updateParams({ q: searchInput.trim() });
  }

  return (
    <div className="space-y-6">
      <div className="flex flex-col gap-4 border-b border-border pb-4 md:flex-row md:items-end md:justify-between">
        <div>
          <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            AUTHORIZED VOLUME SEATS // CATALOG
          </p>
          <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
            Product catalog
          </h1>
        </div>

        <form
          onSubmit={handleSearchSubmit}
          className="flex w-full items-center gap-2 md:w-80"
        >
          <div className="relative flex-1">
            <Search
              aria-hidden="true"
              className="pointer-events-none absolute top-2.5 left-2.5 size-4 text-ink-subtle"
            />
            <Input
              type="search"
              aria-label="Search products"
              value={searchInput}
              onChange={(e) => setSearchInput(e.target.value)}
              placeholder="Search tools or categories..."
              className="pl-8"
            />
          </div>
          <Button type="submit" variant="secondary" size="sm">
            Search
          </Button>
        </form>
      </div>

      <div
        role="group"
        aria-label="Filter by category"
        className="flex flex-wrap items-center gap-1.5"
      >
        {CATEGORIES.map((cat) => {
          const active = urlCategory === cat;
          return (
            <Button
              key={cat}
              type="button"
              size="sm"
              variant={active ? "default" : "outline"}
              aria-pressed={active}
              onClick={() => updateParams({ category: cat })}
              className="font-mono-tabular text-xs uppercase"
            >
              {cat}
            </Button>
          );
        })}
      </div>

      {loading ? (
        <div
          role="status"
          className="rounded-lg border border-border bg-surface p-8 text-center font-mono-tabular text-xs uppercase tracking-wider text-ink-muted"
        >
          LOADING CATALOG...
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
            onClick={() =>
              void loadPage({
                append: false,
                cat: urlCategory,
                q: urlQuery,
                vendorId: urlVendorId,
              })
            }
          >
            Retry
          </Button>
        </div>
      ) : items.length === 0 ? (
        <div className="rounded-lg border border-border bg-surface p-8 text-center">
          <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            NO MATCHING PRODUCTS
          </p>
          <p className="mt-1 text-sm text-ink-muted">
            Try clearing your search or switching category filters.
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
                    void loadPage({
                      cursor: pageInfo.next_cursor,
                      append: true,
                      cat: urlCategory,
                      q: urlQuery,
                      vendorId: urlVendorId,
                    });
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
