import { useCallback, useEffect, useState, type FormEvent } from "react";
import { Search } from "lucide-react";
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

export function CatalogPage() {
  const [items, setItems] = useState<ProductSummary[]>([]);
  const [pageInfo, setPageInfo] = useState<PageInfo>({
    next_cursor: null,
    has_more: false,
  });
  const [category, setCategory] = useState<string>("all");
  const [searchInput, setSearchInput] = useState("");
  const [activeQuery, setActiveQuery] = useState("");
  const [loading, setLoading] = useState(true);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadPage = useCallback(
    async (opts: { cursor?: string; append: boolean; cat: string; q: string }) => {
      if (opts.append) {
        setLoadingMore(true);
      } else {
        setLoading(true);
      }
      setError(null);

      try {
        if (opts.q) {
          const { data, error: apiErr, response } = await apiClient.GET("/search", {
            params: {
              query: {
                q: opts.q,
                ...(opts.cat !== "all" ? { category: opts.cat } : {}),
                ...(opts.cursor ? { cursor: opts.cursor } : {}),
                limit: 6,
              },
            },
          });
          if (apiErr || !data) {
            throw toApiError(apiErr, response);
          }
          setItems((prev) => (opts.append ? [...prev, ...data.items] : data.items));
          setPageInfo(data.page);
        } else {
          const { data, error: apiErr, response } = await apiClient.GET(
            "/catalog/products",
            {
              params: {
                query: {
                  ...(opts.cat !== "all" ? { category: opts.cat } : {}),
                  ...(opts.cursor ? { cursor: opts.cursor } : {}),
                  limit: 6,
                },
              },
            },
          );
          if (apiErr || !data) {
            throw toApiError(apiErr, response);
          }
          setItems((prev) => (opts.append ? [...prev, ...data.items] : data.items));
          setPageInfo(data.page);
        }
      } catch (err) {
        setError(
          err instanceof Error ? err.message : "Failed to load catalog products.",
        );
      } finally {
        setLoading(false);
        setLoadingMore(false);
      }
    },
    [],
  );

  useEffect(() => {
    void loadPage({ append: false, cat: category, q: activeQuery });
  }, [category, activeQuery, loadPage]);

  function handleSearchSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setActiveQuery(searchInput.trim());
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
          const active = category === cat;
          return (
            <Button
              key={cat}
              type="button"
              size="sm"
              variant={active ? "default" : "outline"}
              aria-pressed={active}
              onClick={() => setCategory(cat)}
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
              void loadPage({ append: false, cat: category, q: activeQuery })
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
                      cat: category,
                      q: activeQuery,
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
