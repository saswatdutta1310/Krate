import { AlertTriangle, Clock, ShieldAlert } from "lucide-react";

interface AuthStatusBannerProps {
  expired?: boolean;
  rateLimitSeconds?: number | null;
  errorMessage?: string | null;
}

export function AuthStatusBanner({
  expired = false,
  rateLimitSeconds = null,
  errorMessage = null,
}: AuthStatusBannerProps) {
  if (rateLimitSeconds !== null && rateLimitSeconds > 0) {
    return (
      <div
        role="alert"
        className="flex items-start gap-2.5 rounded-md border border-status-warn/40 bg-status-warn-soft px-3 py-2.5 text-sm text-ink"
      >
        <Clock className="mt-0.5 size-4 shrink-0 text-status-warn" aria-hidden="true" />
        <div className="space-y-0.5">
          <p className="font-mono-tabular text-xs font-semibold uppercase tracking-wider text-status-warn">
            RATE LIMITED · RETRY IN {rateLimitSeconds}S
          </p>
          <p className="text-xs text-ink-muted">
            Too many authentication attempts. Wait before submitting again.
          </p>
        </div>
      </div>
    );
  }

  if (expired && !errorMessage) {
    return (
      <div
        role="status"
        className="flex items-start gap-2.5 rounded-md border border-status-warn/40 bg-status-warn-soft px-3 py-2.5 text-sm text-ink"
      >
        <ShieldAlert
          className="mt-0.5 size-4 shrink-0 text-status-warn"
          aria-hidden="true"
        />
        <div className="space-y-0.5">
          <p className="font-mono-tabular text-xs font-semibold uppercase tracking-wider text-status-warn">
            SESSION EXPIRED
          </p>
          <p className="text-xs text-ink-muted">
            Your session expired or was revoked. Sign in again to continue.
          </p>
        </div>
      </div>
    );
  }

  if (errorMessage) {
    return (
      <div
        role="alert"
        className="flex items-start gap-2.5 rounded-md border border-status-danger/40 bg-status-danger-soft px-3 py-2.5 text-sm text-ink"
      >
        <AlertTriangle
          className="mt-0.5 size-4 shrink-0 text-status-danger"
          aria-hidden="true"
        />
        <p className="text-xs text-ink">{errorMessage}</p>
      </div>
    );
  }

  return null;
}
