import { useEffect, useState, type FormEvent } from "react";
import { Link, useLocation, useNavigate } from "react-router-dom";
import { ApiError } from "@/api/client";
import { AuthStatusBanner } from "@/components/auth/auth-status-banner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { useAuth } from "@/lib/auth-context";

interface LoginLocationState {
  from?: { pathname?: string; search?: string };
  expired?: boolean;
}

export function LoginPage() {
  const { login, status, clearExpiredNotice } = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const state = (location.state as LoginLocationState | null) ?? null;

  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [rateLimitSeconds, setRateLimitSeconds] = useState<number | null>(null);

  const isExpired = status === "expired" || Boolean(state?.expired);

  useEffect(() => {
    if (rateLimitSeconds === null || rateLimitSeconds <= 0) {
      return;
    }
    const timer = window.setInterval(() => {
      setRateLimitSeconds((prev) => {
        if (prev === null || prev <= 1) {
          return null;
        }
        return prev - 1;
      });
    }, 1000);
    return () => window.clearInterval(timer);
  }, [rateLimitSeconds]);

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const nextErrors: Record<string, string> = {};
    const trimmedEmail = email.trim();

    if (!trimmedEmail) {
      nextErrors.email = "Email is required.";
    }
    if (!password) {
      nextErrors.password = "Password is required.";
    }

    if (Object.keys(nextErrors).length > 0) {
      setFieldErrors(nextErrors);
      setErrorMessage(null);
      return;
    }

    setSubmitting(true);
    setFieldErrors({});
    setErrorMessage(null);
    clearExpiredNotice();

    try {
      await login({ email: trimmedEmail, password });
      const target = state?.from?.pathname
        ? `${state.from.pathname}${state.from.search ?? ""}`
        : "/";
      void navigate(target, { replace: true });
    } catch (err) {
      if (err instanceof ApiError) {
        if (err.status === 429) {
          setRateLimitSeconds(err.retryAfterSeconds ?? 30);
        } else {
          setFieldErrors(err.fieldErrors);
          setErrorMessage(err.detail);
        }
      } else {
        setErrorMessage("Unable to sign in. Please try again.");
      }
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <div className="mx-auto max-w-md space-y-6">
      <div className="border-b border-border pb-4">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          ACCESS CONTROL // SIGN IN
        </p>
        <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
          Sign in to StackCrate
        </h1>
      </div>

      <form
        noValidate
        onSubmit={(e) => {
          void handleSubmit(e);
        }}
        className="space-y-4 rounded-lg border border-border bg-surface p-5"
      >
        <AuthStatusBanner
          expired={isExpired}
          rateLimitSeconds={rateLimitSeconds}
          errorMessage={errorMessage}
        />

        <div className="space-y-1.5">
          <Label htmlFor="login-email">Email</Label>
          <Input
            id="login-email"
            name="email"
            type="email"
            autoComplete="email"
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            aria-invalid={Boolean(fieldErrors.email)}
            aria-describedby={fieldErrors.email ? "login-email-error" : undefined}
            placeholder="maya@example.com"
          />
          {fieldErrors.email && (
            <p id="login-email-error" className="text-xs text-status-danger">
              {fieldErrors.email}
            </p>
          )}
        </div>

        <div className="space-y-1.5">
          <Label htmlFor="login-password">Password</Label>
          <Input
            id="login-password"
            name="password"
            type="password"
            autoComplete="current-password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            aria-invalid={Boolean(fieldErrors.password)}
            aria-describedby={
              fieldErrors.password ? "login-password-error" : undefined
            }
          />
          {fieldErrors.password && (
            <p id="login-password-error" className="text-xs text-status-danger">
              {fieldErrors.password}
            </p>
          )}
        </div>

        <Button
          type="submit"
          className="w-full"
          disabled={submitting || (rateLimitSeconds !== null && rateLimitSeconds > 0)}
        >
          {submitting ? "Signing in..." : "Sign in"}
        </Button>

        <p className="border-t border-border pt-3 text-center text-xs text-ink-muted">
          No account yet?{" "}
          <Link to="/register" className="font-medium text-accent hover:underline">
            Create account
          </Link>
        </p>
      </form>
    </div>
  );
}
