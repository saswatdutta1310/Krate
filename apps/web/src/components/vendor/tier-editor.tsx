import { useMemo, useState, type FormEvent } from "react";
import { Plus, Trash2 } from "lucide-react";
import { apiClient, toApiError } from "@/api/client";
import type { components } from "@/api/schema";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  formatMinorUnitsInput,
  parseMinorUnitsInput,
  validateTierDrafts,
} from "@/lib/pricing";

type PriceVersion = components["schemas"]["PriceVersion"];

export interface EditableTierRow {
  key: string;
  minQty: string;
  unitPrice: string;
}

interface TierEditorProps {
  productId: string;
  activePriceVersion: PriceVersion | null;
  onSaved: (priceVersion: PriceVersion) => void;
}

function toEditableRows(pv: PriceVersion | null): EditableTierRow[] {
  if (!pv || pv.tiers.length === 0) {
    return [
      { key: "row-1", minQty: "1", unitPrice: "49.00" },
      { key: "row-2", minQty: "5", unitPrice: "39.00" },
    ];
  }
  return [...pv.tiers]
    .sort((a, b) => a.min_qty - b.min_qty)
    .map((tier, idx) => ({
      key: `${tier.id}-${idx}`,
      minQty: String(tier.min_qty),
      unitPrice: formatMinorUnitsInput(tier.unit_price.amount),
    }));
}

export function TierEditor({
  productId,
  activePriceVersion,
  onSaved,
}: TierEditorProps) {
  const [rows, setRows] = useState<EditableTierRow[]>(() =>
    toEditableRows(activePriceVersion),
  );
  const [saving, setSaving] = useState(false);
  const [serverError, setServerError] = useState<string | null>(null);
  const [savedBanner, setSavedBanner] = useState<string | null>(null);

  const rowErrors = useMemo(() => {
    const parsed: Array<{ min_qty: number; amount_minor: number }> = [];
    const parseIssues = new Map<
      number,
      { min_qty?: string; unit_price?: string }
    >();

    rows.forEach((row, index) => {
      const qty = Number.parseInt(row.minQty.trim(), 10);
      const isValidQty =
        /^\d+$/.test(row.minQty.trim()) && Number.isInteger(qty) && qty >= 1;
      const minor = parseMinorUnitsInput(row.unitPrice);

      const entry: { min_qty?: string; unit_price?: string } = {};
      if (!isValidQty) {
        entry.min_qty = "Enter a whole number >= 1.";
      }
      if (minor === null || minor <= 0) {
        entry.unit_price = "Enter a valid amount (e.g. 39.00).";
      }
      if (entry.min_qty || entry.unit_price) {
        parseIssues.set(index, entry);
      }

      parsed.push({
        min_qty: isValidQty ? qty : 0,
        amount_minor: minor ?? 0,
      });
    });

    const semanticIssues = validateTierDrafts(parsed);
    for (const issue of semanticIssues) {
      const existing = parseIssues.get(issue.index) ?? {};
      if (issue.field === "min_qty" && !existing.min_qty) {
        existing.min_qty = issue.message;
      }
      if (issue.field === "unit_price" && !existing.unit_price) {
        existing.unit_price = issue.message;
      }
      parseIssues.set(issue.index, existing);
    }

    return {
      byRow: parseIssues,
      hasAnyError: parseIssues.size > 0 || semanticIssues.length > 0,
      generalError:
        semanticIssues.find((i) => i.field === "general")?.message ?? null,
    };
  }, [rows]);

  function addRow() {
    const last = rows[rows.length - 1];
    const nextQty = last ? (Number.parseInt(last.minQty, 10) || 1) + 5 : 1;
    const lastMinor = last ? parseMinorUnitsInput(last.unitPrice) : null;
    const nextPrice =
      lastMinor && lastMinor > 500
        ? formatMinorUnitsInput(lastMinor - 500)
        : "19.00";

    setRows((prev) => [
      ...prev,
      {
        key: `row-${Date.now()}-${prev.length}`,
        minQty: String(nextQty),
        unitPrice: nextPrice,
      },
    ]);
    setSavedBanner(null);
  }

  function removeRow(index: number) {
    setRows((prev) => prev.filter((_, i) => i !== index));
    setSavedBanner(null);
  }

  function updateRow(
    index: number,
    patch: Partial<Pick<EditableTierRow, "minQty" | "unitPrice">>,
  ) {
    setRows((prev) =>
      prev.map((row, i) => (i === index ? { ...row, ...patch } : row)),
    );
    setSavedBanner(null);
  }

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (rowErrors.hasAnyError) {
      return;
    }

    setSaving(true);
    setServerError(null);
    setSavedBanner(null);

    try {
      const tiers = rows.map((row) => ({
        min_qty: Number.parseInt(row.minQty.trim(), 10),
        unit_price: {
          amount: parseMinorUnitsInput(row.unitPrice) ?? 0,
          currency: "USD",
        },
      }));

      const { data, error, response } = await apiClient.POST(
        "/vendor/products/{productId}/price-versions",
        {
          params: { path: { productId } },
          body: { tiers },
        },
      );
      if (error || !data) {
        throw toApiError(error, response);
      }
      onSaved(data);
      setSavedBanner(`Saved draft price version v${data.version}.`);
    } catch (err) {
      setServerError(
        err instanceof Error ? err.message : "Failed to save price tiers.",
      );
    } finally {
      setSaving(false);
    }
  }

  return (
    <form
      noValidate
      onSubmit={(e) => {
        void handleSubmit(e);
      }}
      className="space-y-4 rounded-lg border border-border bg-surface p-4"
    >
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border pb-3">
        <div>
          <h3 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            VOLUME TIER EDITOR (USD)
          </h3>
          <p className="mt-0.5 text-xs text-ink-muted">
            Minimum seats must rise and unit price must fall across tiers.
          </p>
        </div>
        <Button type="button" variant="outline" size="sm" onClick={addRow}>
          <Plus className="size-3.5" aria-hidden="true" />
          Add tier
        </Button>
      </div>

      {rowErrors.generalError && (
        <p role="alert" className="text-xs text-status-danger">
          {rowErrors.generalError}
        </p>
      )}

      {serverError && (
        <p role="alert" className="text-xs text-status-danger">
          {serverError}
        </p>
      )}

      {savedBanner && (
        <p role="status" className="font-mono-tabular text-xs text-status-ok">
          {savedBanner}
        </p>
      )}

      <div className="space-y-3">
        {rows.map((row, index) => {
          const err = rowErrors.byRow.get(index);
          const qtyId = `tier-qty-${index}`;
          const priceId = `tier-price-${index}`;

          return (
            <div
              key={row.key}
              className="grid grid-cols-1 gap-3 rounded-md border border-border bg-sunken p-3 sm:grid-cols-[1fr_1fr_auto] sm:items-start"
            >
              <div className="space-y-1">
                <Label htmlFor={qtyId}>Min seats</Label>
                <Input
                  id={qtyId}
                  inputMode="numeric"
                  value={row.minQty}
                  onChange={(e) => updateRow(index, { minQty: e.target.value })}
                  aria-invalid={Boolean(err?.min_qty)}
                  aria-describedby={err?.min_qty ? `${qtyId}-err` : undefined}
                  className="bg-surface font-mono-tabular"
                />
                {err?.min_qty && (
                  <p id={`${qtyId}-err`} className="text-xs text-status-danger">
                    {err.min_qty}
                  </p>
                )}
              </div>

              <div className="space-y-1">
                <Label htmlFor={priceId}>Unit price (USD)</Label>
                <Input
                  id={priceId}
                  inputMode="decimal"
                  value={row.unitPrice}
                  onChange={(e) =>
                    updateRow(index, { unitPrice: e.target.value })
                  }
                  aria-invalid={Boolean(err?.unit_price)}
                  aria-describedby={
                    err?.unit_price ? `${priceId}-err` : undefined
                  }
                  className="bg-surface font-mono-tabular"
                />
                {err?.unit_price && (
                  <p
                    id={`${priceId}-err`}
                    className="text-xs text-status-danger"
                  >
                    {err.unit_price}
                  </p>
                )}
              </div>

              <div className="pt-5">
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  aria-label={`Remove tier ${index + 1}`}
                  disabled={rows.length <= 1}
                  onClick={() => removeRow(index)}
                >
                  <Trash2 className="size-4" aria-hidden="true" />
                </Button>
              </div>
            </div>
          );
        })}
      </div>

      <div className="flex justify-end">
        <Button
          type="submit"
          size="sm"
          disabled={saving || rowErrors.hasAnyError}
        >
          {saving ? "Saving tiers..." : "Save draft price version"}
        </Button>
      </div>
    </form>
  );
}
