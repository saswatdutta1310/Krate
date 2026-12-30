import { Link } from "react-router-dom";
import { Button } from "@/components/ui/button";

export function NotFoundPage() {
  return (
    <div className="mx-auto max-w-md space-y-4 rounded-lg border border-border bg-surface p-6">
      <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
        404 // ROUTE NOT FOUND
      </p>
      <h1 className="text-lg font-semibold text-ink">
        This slot is empty.
      </h1>
      <Button asChild variant="outline" size="sm">
        <Link to="/">Return to crates</Link>
      </Button>
    </div>
  );
}
