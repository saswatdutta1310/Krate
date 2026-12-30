import { useCallback, useEffect, useState } from "react";
import { Check, Copy, Eye, EyeOff } from "lucide-react";
import { Link } from "react-router-dom";
import { apiClient, toApiError } from "@/api/client";
import type { components } from "@/api/schema";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { maskLicenseKey } from "@/lib/payment";

type LicenseKeySummary = components["schemas"]["LicenseKeySummary"];
type PageInfo = components["schemas"]["PageInfo"];

export function LicensesPage() {
  const [licenses, setLicenses] = useState<LicenseKeySummary[]>([]);
  const [pageInfo, setPageInfo] = useState<PageInfo>({
    next_cursor: null,
    has_more: false,
  });
  const [revealedIds, setRevealedIds] = useState<Set<string>>(() => new Set());
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadLicenses = useCallback(async (cursor?: string, append = false) => {
    if (append) {
      setLoadingMore(true);
    } else {
      setLoading(true);
    }
    setError(null);

    try {
      const { data, error: apiErr, response } = await apiClient.GET(
        "/licenses",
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
      setLicenses((prev) => (append ? [...prev, ...data.items] : data.items));
      setPageInfo(data.page);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load licenses.");
    } finally {
      setLoading(false);
      setLoadingMore(false);
    }
  }, []);

  useEffect(() => {
    void loadLicenses();
  }, [loadLicenses]);

  function toggleReveal(id: string) {
    setRevealedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }
      return next;
    });
  }

  async function handleCopy(license: LicenseKeySummary) {
    try {
      if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
        await navigator.clipboard.writeText(license.key_value);
      }
      setCopiedId(license.id);
      window.setTimeout(() => {
        setCopiedId((current) => (current === license.id ? null : current));
      }, 2000);
    } catch {
      setError("Unable to copy license key to clipboard.");
    }
  }

  return (
    <div className="space-y-6">
      <div className="flex flex-col gap-3 border-b border-border pb-4 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            ISSUED KEYS // MY LICENSES
          </p>
          <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
            My licenses
          </h1>
        </div>
        <Button asChild variant="outline" size="sm">
          <Link to="/verify">Public verify</Link>
        </Button>
      </div>

      {loading ? (
        <div
          role="status"
          className="rounded-lg border border-border bg-surface p-8 text-center font-mono-tabular text-xs uppercase tracking-wider text-ink-muted"
        >
          LOADING LICENSES...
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
            onClick={() => void loadLicenses()}
          >
            Retry
          </Button>
        </div>
      ) : licenses.length === 0 ? (
        <div className="rounded-lg border border-border bg-surface p-8 text-center">
          <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            NO ISSUED LICENSES
          </p>
          <p className="mt-1 text-sm text-ink-muted">
            License keys are issued only after seat payment capture completes.
          </p>
        </div>
      ) : (
        <>
          <div className="space-y-3">
            {licenses.map((license) => {
              const revealed = revealedIds.has(license.id);
              const copied = copiedId === license.id;

              return (
                <article
                  key={license.id}
                  className="space-y-3 rounded-lg border border-border bg-surface p-4"
                >
                  <div className="flex flex-wrap items-start justify-between gap-2">
                    <div>
                      <div className="flex items-center gap-2">
                        <Badge variant="ok">ISSUED</Badge>
                        <span className="font-mono-tabular text-xs text-ink-subtle">
                          {license.id}
                        </span>
                      </div>
                      <h2 className="mt-1 text-base font-semibold text-ink">
                        {license.product_name}
                      </h2>
                      <p className="font-mono-tabular text-xs text-ink-muted">
                        Order {license.order_id} · Issued{" "}
                        {license.issued_at.slice(0, 10)}
                      </p>
                    </div>

                    <Link
                      to={`/verify/${license.id}`}
                      className="font-mono-tabular text-xs text-accent hover:underline"
                    >
                      Verify →
                    </Link>
                  </div>

                  <div className="flex flex-col gap-2 rounded-md border border-border bg-sunken p-3 sm:flex-row sm:items-center sm:justify-between">
                    <code className="font-mono-tabular text-sm font-semibold tracking-wider text-ink">
                      {revealed
                        ? license.key_value
                        : maskLicenseKey(license.key_value)}
                    </code>

                    <div className="flex items-center gap-2">
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        aria-pressed={revealed}
                        onClick={() => toggleReveal(license.id)}
                      >
                        {revealed ? (
                          <>
                            <EyeOff className="size-3.5" aria-hidden="true" />
                            <span>Hide</span>
                          </>
                        ) : (
                          <>
                            <Eye className="size-3.5" aria-hidden="true" />
                            <span>Reveal</span>
                          </>
                        )}
                      </Button>

                      <Button
                        type="button"
                        variant="secondary"
                        size="sm"
                        onClick={() => void handleCopy(license)}
                      >
                        {copied ? (
                          <>
                            <Check className="size-3.5" aria-hidden="true" />
                            <span>Copied</span>
                          </>
                        ) : (
                          <>
                            <Copy className="size-3.5" aria-hidden="true" />
                            <span>Copy</span>
                          </>
                        )}
                      </Button>
                    </div>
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
                    void loadLicenses(pageInfo.next_cursor, true);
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
