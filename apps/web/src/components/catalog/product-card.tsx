import { Link } from "react-router-dom";
import type { components } from "@/api/schema";
import { Badge } from "@/components/ui/badge";
import { formatMinorMoney } from "@/lib/format";

export type ProductSummary = components["schemas"]["ProductSummary"];

interface ProductCardProps {
  product: ProductSummary;
}

export function ProductCard({ product }: ProductCardProps) {
  const tiers = [...(product.active_price_version?.tiers ?? [])].sort(
    (a, b) => a.min_qty - b.min_qty,
  );
  const entryTier = tiers[0] ?? null;
  const floorTier = tiers[tiers.length - 1] ?? null;

  return (
    <article className="flex flex-col justify-between gap-4 rounded-lg border border-border bg-surface p-4 transition-colors duration-150 hover:border-border-strong">
      <div className="space-y-3">
        <div className="flex items-start justify-between gap-3">
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <Badge variant="neutral">{product.category}</Badge>
              <Link
                to={`/vendors/${product.vendor_id}`}
                className="font-mono-tabular text-xs text-ink-muted hover:text-accent hover:underline"
              >
                {product.vendor_name}
              </Link>
            </div>
            <h2 className="mt-1.5 truncate text-base font-semibold text-ink">
              <Link
                to={`/products/${product.id}`}
                className="hover:text-accent"
              >
                {product.name}
              </Link>
            </h2>
            <p className="mt-1 line-clamp-2 text-xs text-ink-muted">
              {product.summary}
            </p>
          </div>

          {entryTier && (
            <div className="shrink-0 text-right">
              <div className="font-mono-tabular text-base font-semibold text-ink">
                {formatMinorMoney(
                  entryTier.unit_price.amount,
                  entryTier.unit_price.currency,
                )}
              </div>
              {floorTier && floorTier.id !== entryTier.id && (
                <div className="font-mono-tabular text-[11px] text-accent">
                  down to{" "}
                  {formatMinorMoney(
                    floorTier.unit_price.amount,
                    floorTier.unit_price.currency,
                  )}
                </div>
              )}
            </div>
          )}
        </div>

        {tiers.length > 0 && (
          <div className="grid grid-cols-3 gap-1.5 rounded-md border border-border bg-sunken p-1.5">
            {tiers.slice(0, 3).map((tier) => (
              <div
                key={tier.id}
                className="slot-module rounded-sm border border-border px-2 py-1 font-mono-tabular"
              >
                <div className="text-[10px] text-ink-subtle">
                  {tier.min_qty}+ SEATS
                </div>
                <div className="text-xs font-semibold text-ink">
                  {formatMinorMoney(
                    tier.unit_price.amount,
                    tier.unit_price.currency,
                  )}
                </div>
              </div>
            ))}
          </div>
        )}
      </div>

      <div className="flex items-center justify-between border-t border-border pt-3">
        <span className="font-mono-tabular text-[11px] text-ink-subtle">
          {product.slug} · v{product.version}
        </span>
        <Link
          to={`/products/${product.id}`}
          className="font-mono-tabular text-xs font-medium text-accent hover:underline"
        >
          View ladder →
        </Link>
      </div>
    </article>
  );
}
