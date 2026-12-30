import { cva, type VariantProps } from "class-variance-authority";
import type { HTMLAttributes } from "react";
import { cn } from "@/lib/utils";

const badgeVariants = cva(
  "inline-flex items-center gap-1.5 rounded-sm border px-2 py-0.5 font-mono-tabular text-[11px] font-medium uppercase tracking-wider",
  {
    variants: {
      variant: {
        neutral: "bg-sunken text-ink-muted border-border",
        accent: "bg-accent-soft text-accent border-accent/30",
        ok: "bg-status-ok-soft text-status-ok border-status-ok/30",
        warn: "bg-status-warn-soft text-status-warn border-status-warn/30",
        danger: "bg-status-danger-soft text-status-danger border-status-danger/30",
      },
    },
    defaultVariants: {
      variant: "neutral",
    },
  },
);

export interface BadgeProps
  extends HTMLAttributes<HTMLSpanElement>,
    VariantProps<typeof badgeVariants> {}

export function Badge({ className, variant, ...props }: BadgeProps) {
  return (
    <span className={cn(badgeVariants({ variant, className }))} {...props} />
  );
}
