import { useEffect } from "react";
import { AlertTriangle } from "lucide-react";
import { Button } from "@/components/ui/button";

interface StaleConflictDialogProps {
  open: boolean;
  loadedVersion: number;
  message: string;
  reloading: boolean;
  onKeepEditsAndReload: () => void;
  onDiscardAndReload: () => void;
  onCancel: () => void;
}

export function StaleConflictDialog({
  open,
  loadedVersion,
  message,
  reloading,
  onKeepEditsAndReload,
  onDiscardAndReload,
  onCancel,
}: StaleConflictDialogProps) {
  useEffect(() => {
    if (!open) {
      return;
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onCancel();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, onCancel]);

  if (!open) {
    return null;
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-bg/80 p-4">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="stale-conflict-title"
        className="w-full max-w-md space-y-4 rounded-lg border border-border-strong bg-surface p-5"
      >
        <div className="flex items-start gap-2.5">
          <AlertTriangle
            className="mt-0.5 size-5 shrink-0 text-status-warn"
            aria-hidden="true"
          />
          <div className="space-y-1">
            <h2
              id="stale-conflict-title"
              className="text-base font-semibold text-ink"
            >
              Stale version conflict (loaded v{loadedVersion})
            </h2>
            <p className="text-xs text-ink-muted">{message}</p>
            <p className="text-xs text-ink-muted">
              You can refresh the version stamp while keeping your unsaved edits,
              or discard your changes and load the server copy.
            </p>
          </div>
        </div>

        <div className="flex flex-col gap-2 border-t border-border pt-3">
          <Button
            type="button"
            disabled={reloading}
            onClick={onKeepEditsAndReload}
          >
            {reloading
              ? "Reloading version..."
              : "Keep my edits & reload latest version"}
          </Button>
          <Button
            type="button"
            variant="outline"
            disabled={reloading}
            onClick={onDiscardAndReload}
          >
            Discard edits & load server version
          </Button>
          <Button
            type="button"
            variant="ghost"
            disabled={reloading}
            onClick={onCancel}
          >
            Close
          </Button>
        </div>
      </div>
    </div>
  );
}
