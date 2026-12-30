import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { Search, X } from "lucide-react";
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
const VENDOR_FACETS = [
  { id: "", label: "All vendors" },
  { id: "vnd_01JX7Z1A2B3C4D5E6F7G8H9J", label: "ForgeWorks" },
  { id: "vnd_01JX7Z999999999999999999", label: "GridFoundry" },
] as const;

const SEARCH_DEBOUNCE_MS = 200;

function isAbortError(err: unknown): boolean {
  return (
    (err instanceof DOMException && err.name === "AbortError") ||
    (err instanceof Error && err.name === "AbortError")
  );
}

function isEditableElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  const tag = target.tagName;
  return (
    tag === "INPUT" ||
    tag === "TEXTAREA" ||
    tag === "SELECT" ||
    target.isContentEditable
  );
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

  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const abortControllerRef = useRef<AbortController | null>(null);
  const requestSeqRef = useRef(0);

  useEffect(() => {
    setSearchInput(urlQuery);
  }, [urlQuery]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.key === "/" &&
        !event.ctrlKey &&
        !event.metaKey &&
        !event.altKey &&
        !isEditableElement(event.target)
      ) {
        event.preventDefault();
        searchInputRef.current?.focus();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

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

  const resetAllFilters = useCallback(() => {
    setSearchInput("");
    setSearchParams(new URLSearchParams(), { replace: true });
  }, [setSearchParams]);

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

  const hasActiveFilters =
    Boolean(urlQuery) || urlCategory !== "all" || Boolean(urlVendorId);

  const activeVendorLabel =
    VENDOR_FACETS.find((v) => v.id === urlVendorId)?.label ?? urlVendorId;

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
          className="flex w-full items-center gap-2 md:w-96"
        >
          <div className="relative flex-1">
            <Search
              aria-hidden="true"
              className="pointer-events-none absolute top-2.5 left-2.5 size-4 text-ink-subtle"
            />
            <Input
              ref={searchInputRef}
              type="search"
              aria-label="Search products"
              aria-keyshortcuts="/"
              value={searchInput}
              onChange={(e) => setSearchInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  if (searchInput) {
                    setSearchInput("");
                    updateParams({ q: "" });
                  } else {
                    e.currentTarget.blur();
                  }
                }
              }}
              placeholder="Search tools or categories..."
              className="pr-8 pl-8"
            />
            <kbd
              aria-hidden="true"
              className="pointer-events-none absolute top-2 right-2 rounded-xs border border-border bg-surface px-1.5 py-0.5 font-mono-tabular text-[10px] leading-none text-ink-subtle"
            >
              /
            </kbd>
          </div>
          <Button type="submit" variant="secondary" size="sm">
            Search
          </Button>
        </form>
      </div>

      <div className="space-y-2.5">
        <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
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

          <div
            role="group"
            aria-label="Filter by vendor"
            className="flex flex-wrap items-center gap-1.5"
          >
            {VENDOR_FACETS.map((vendor) => {
              const active = urlVendorId === vendor.id;
              return (
                <Button
                  key={vendor.id || "all-vendors"}
                  type="button"
                  size="sm"
                  variant={active ? "secondary" : "ghost"}
                  aria-pressed={active}
                  onClick={() => updateParams({ vendor_id: vendor.id })}
                  className="font-mono-tabular text-xs"
                >
                  {vendor.label}
                </Button>
              );
            })}
          </div>
        </div>

        {hasActiveFilters && (
          <div className="flex flex-wrap items-center gap-2 pt-1">
            <span className="font-mono-tabular text-[11px] uppercase tracking-wider text-ink-subtle">
              ACTIVE FILTERS:
            </span>
            {urlQuery && (
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => {
                  setSearchInput("");
                  updateParams({ q: "" });
                }}
                className="h-7 gap-1 px-2 font-mono-tabular text-xs"
              >
                <span>q: {urlQuery}</span>
                <X className="size-3" aria-hidden="true" />
              </Button>
            )}
            {urlCategory !== "all" && (
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => updateParams({ category: "all" })}
                className="h-7 gap-1 px-2 font-mono-tabular text-xs"
              >
                <span>category: {urlCategory}</span>
                <X className="size-3" aria-hidden="true" />
              </Button>
            )}
            {urlVendorId && (
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => updateParams({ vendor_id: "" })}
                className="h-7 gap-1 px-2 font-mono-tabular text-xs"
              >
                <span>vendor: {activeVendorLabel}</span>
                <X className="size-3" aria-hidden="true" />
              </Button>
            )}
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={resetAllFilters}
              className="h-7 px-2 font-mono-tabular text-xs text-accent"
            >
              Reset all filters
            </Button>
          </div>
        )}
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
        <div className="space-y-4 rounded-lg border border-border bg-surface p-8 text-center">
          <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            NO MATCHING PRODUCTS
          </p>
          <p className="text-sm text-ink-muted">
            {hasActiveFilters
              ? "No published products match your active search and facet filters."
              : "No published products are currently listed in the catalog."}
          </p>
          {hasActiveFilters && (
            <div className="flex flex-wrap justify-center gap-2 pt-1">
              {urlQuery && (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => {
                    setSearchInput("");
                    updateParams({ q: "" });
                  }}
                >
                  Clear search &ldquo;{urlQuery}&rdquo;
                </Button>
              )}
              {urlCategory !== "all" && (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => updateParams({ category: "all" })}
                >
                  Remove category: {urlCategory}
                </Button>
              )}
              {urlVendorId && (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => updateParams({ vendor_id: "" })}
                >
                  Remove vendor filter
                </Button>
              )}
              <Button type="button" size="sm" onClick={resetAllFilters}>
                Reset all filters
              </Button>
            </div>
          )}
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
