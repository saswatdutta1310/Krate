import { Badge } from "@/components/ui/badge";

export function HostPage() {
  return (
    <div className="space-y-6">
      <div className="border-b border-border pb-4">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          HOST WORKBENCH
        </p>
        <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
          Host a crate
        </h1>
      </div>

      <div className="rounded-lg border border-border bg-surface p-4 space-y-2">
        <div className="flex items-center gap-2">
          <Badge variant="neutral">API READY IN STEP 4</Badge>
        </div>
        <p className="text-sm text-ink-muted">
          Product versions, tier schedules, and crate creation connect to the OpenAPI client next.
        </p>
      </div>
    </div>
  );
}
