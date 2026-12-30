import { useCallback, useEffect, useState, type FormEvent } from "react";
import { apiClient, toApiError } from "@/api/client";
import type { components } from "@/api/schema";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";

type InventorySummary = components["schemas"]["InventorySummary"];
type InventoryLedgerEntry = components["schemas"]["InventoryLedgerEntry"];
type ProductDetail = components["schemas"]["ProductDetail"];

interface InventoryPanelProps {
  product: ProductDetail;
  onPublished: (updated: ProductDetail) => void;
}

export function InventoryPanel({ product, onPublished }: InventoryPanelProps) {
  const [summary, setSummary] = useState<InventorySummary | null>(null);
  const [ledger, setLedger] = useState<InventoryLedgerEntry[]>([]);
  const [rawKeys, setRawKeys] = useState("");
  const [uploading, setUploading] = useState(false);
  const [publishing, setPublishing] = useState(false);
  const [statusMessage, setStatusMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const loadInventory = useCallback(async () => {
    try {
      const [invRes, ledgerRes] = await Promise.all([
        apiClient.GET("/vendor/products/{productId}/inventory", {
          params: { path: { productId: product.id } },
        }),
        apiClient.GET("/vendor/products/{productId}/inventory/ledger", {
          params: { path: { productId: product.id }, query: { limit: 10 } },
        }),
      ]);
      if (invRes.data) {
        setSummary(invRes.data);
      }
      if (ledgerRes.data) {
        setLedger(ledgerRes.data.items);
      }
    } catch {
      // Non-fatal; summary falls back to product.available_keys.
    }
  }, [product.id]);

  useEffect(() => {
    void loadInventory();
  }, [loadInventory]);

  async function handleUploadKeys(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const keys = rawKeys
      .split(/[\r\n,]+/)
      .map((k) => k.trim())
      .filter((k) => k.length > 0);

    if (keys.length === 0) {
      setError("Paste at least one license key.");
      return;
    }
    if (keys.length > 500) {
      setError("Upload at most 500 keys per batch.");
      return;
    }

    setUploading(true);
    setError(null);
    setStatusMessage(null);

    try {
      const idempotencyKey =
        typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
          ? crypto.randomUUID()
          : `keys-${Date.now()}`;

      const { data, error: apiErr, response } = await apiClient.POST(
        "/vendor/products/{productId}/keys",
        {
          params: {
            path: { productId: product.id },
            header: { "Idempotency-Key": idempotencyKey },
          },
          body: { keys },
        },
      );
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      setRawKeys("");
      setStatusMessage(
        `Added ${data.added_count} keys (${data.available_keys} available).`,
      );
      await loadInventory();
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Failed to upload license keys.",
      );
    } finally {
      setUploading(false);
    }
  }

  async function handlePublish() {
    setPublishing(true);
    setError(null);
    setStatusMessage(null);

    try {
      const { data, error: apiErr, response } = await apiClient.POST(
        "/vendor/products/{productId}/publish",
        {
          params: { path: { productId: product.id } },
        },
      );
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      onPublished(data);
      setStatusMessage(`Published ${data.name} (v${data.version}).`);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to publish product.");
    } finally {
      setPublishing(false);
    }
  }

  const availableCount = summary?.available_keys ?? product.available_keys;

  return (
    <section className="space-y-4 rounded-lg border border-border bg-surface p-4">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border pb-3">
        <div>
          <h3 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            PUBLISHING & KEY INVENTORY
          </h3>
          <p className="mt-0.5 text-xs text-ink-muted">
            Publishing freezes the active price version and exposes the product in the catalog.
          </p>
        </div>
        <Button
          type="button"
          size="sm"
          disabled={publishing || product.state === "published"}
          onClick={() => void handlePublish()}
        >
          {product.state === "published"
            ? "Published"
            : publishing
              ? "Publishing..."
              : "Publish product"}
        </Button>
      </div>

      {error && (
        <p role="alert" className="text-xs text-status-danger">
          {error}
        </p>
      )}
      {statusMessage && (
        <p role="status" className="font-mono-tabular text-xs text-status-ok">
          {statusMessage}
        </p>
      )}

      <div className="grid grid-cols-3 gap-2 font-mono-tabular">
        <div className="slot-well rounded-md border border-border p-3">
          <div className="text-[11px] text-ink-subtle">AVAILABLE</div>
          <div className="mt-1 text-lg font-semibold text-ink">
            {availableCount}
          </div>
        </div>
        <div className="slot-well rounded-md border border-border p-3">
          <div className="text-[11px] text-ink-subtle">RESERVED</div>
          <div className="mt-1 text-lg font-semibold text-ink">
            {summary?.reserved_keys ?? 0}
          </div>
        </div>
        <div className="slot-well rounded-md border border-border p-3">
          <div className="text-[11px] text-ink-subtle">ISSUED</div>
          <div className="mt-1 text-lg font-semibold text-ink">
            {summary?.issued_keys ?? 0}
          </div>
        </div>
      </div>

      <form
        onSubmit={(e) => {
          void handleUploadKeys(e);
        }}
        className="space-y-3"
      >
        <div className="space-y-1.5">
          <Label htmlFor="license-keys-input">
            Upload license keys (one per line)
          </Label>
          <textarea
            id="license-keys-input"
            rows={4}
            value={rawKeys}
            onChange={(e) => setRawKeys(e.target.value)}
            placeholder={"FORGE-9X2K-7M4P-1Q8R\nFORGE-3L6N-8V2W-5Z9T"}
            className="w-full rounded-md border border-border-strong bg-sunken px-3 py-2 font-mono-tabular text-xs text-ink placeholder:text-ink-subtle"
          />
        </div>
        <div className="flex justify-end">
          <Button type="submit" variant="secondary" size="sm" disabled={uploading}>
            {uploading ? "Uploading keys..." : "Upload keys"}
          </Button>
        </div>
      </form>

      {ledger.length > 0 && (
        <div className="space-y-2 border-t border-border pt-3">
          <h4 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            INVENTORY LEDGER
          </h4>
          <ul className="space-y-1 font-mono-tabular text-xs">
            {ledger.slice(0, 5).map((entry) => (
              <li
                key={entry.id}
                className="flex items-center justify-between gap-2 rounded-sm border border-border bg-sunken px-2.5 py-1.5"
              >
                <div className="flex items-center gap-2">
                  <Badge variant={entry.delta >= 0 ? "ok" : "neutral"}>
                    {entry.delta >= 0 ? `+${entry.delta}` : entry.delta}
                  </Badge>
                  <span className="text-ink">{entry.reason}</span>
                </div>
                <span className="text-ink-subtle">
                  {entry.created_at.slice(0, 10)}
                </span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}
