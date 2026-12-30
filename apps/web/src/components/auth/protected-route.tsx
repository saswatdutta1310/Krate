import { Navigate, Outlet, useLocation } from "react-router-dom";
import { useAuth } from "@/lib/auth-context";

export function ProtectedRoute() {
  const { status } = useAuth();
  const location = useLocation();

  if (status === "loading") {
    return (
      <div
        role="status"
        aria-live="polite"
        className="mx-auto max-w-md rounded-lg border border-border bg-surface p-6 text-center"
      >
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          VERIFYING SESSION...
        </p>
      </div>
    );
  }

  if (status !== "authenticated") {
    return (
      <Navigate
        to="/login"
        replace
        state={{
          from: location,
          expired: status === "expired",
        }}
      />
    );
  }

  return <Outlet />;
}
