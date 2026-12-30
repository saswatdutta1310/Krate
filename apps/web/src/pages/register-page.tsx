import { useEffect, useState, type FormEvent } from "react";
import { Link, useNavigate } from "react-router-dom";
import { ApiError } from "@/api/client";
import { AuthStatusBanner } from "@/components/auth/auth-status-banner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { useAuth } from "@/lib/auth-context";

export function RegisterPage() {
  const { register } = useAuth();
  const navigate = useNavigate();

  const [displayName, setDisplayName] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [rateLimitSeconds, setRateLimitSeconds] = useState<number | null>(null);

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
    const trimmedName = displayName.trim();
    const trimmedEmail = email.trim();

    if (!trimmedName) {
      nextErrors.display_name = "Display name is required.";
    } else if (trimmedName.length > 80) {
      nextErrors.display_name = "Display name must be 80 characters or fewer.";
    }

    if (!trimmedEmail) {
      nextErrors.email = "Email is required.";
    }

    if (password.length < 12) {
      nextErrors.password = "Password must be at least 12 characters.";
    } else if (password.length > 128) {
      nextErrors.password = "Password must be 128 characters or fewer.";
    }

    if (Object.keys(nextErrors).length > 0) {
      setFieldErrors(nextErrors);
      setErrorMessage(null);
      return;
    }

    setSubmitting(true);
    setFieldErrors({});
    setErrorMessage(null);

    try {
      await register({
        display_name: trimmedName,
        email: trimmedEmail,
        password,
      });
      void navigate("/", { replace: true });
    } catch (err) {
      if (err instanceof ApiError) {
        if (err.status === 429) {
          setRateLimitSeconds(err.retryAfterSeconds ?? 30);
        } else {
          setFieldErrors(err.fieldErrors);
          setErrorMessage(err.detail);
        }
      } else {
        setErrorMessage("Unable to create account. Please try again.");
      }
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <div className="mx-auto max-w-md space-y-6">
      <div className="border-b border-border pb-4">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          ACCESS CONTROL // REGISTER
        </p>
        <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
          Create account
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
          rateLimitSeconds={rateLimitSeconds}
          errorMessage={errorMessage}
        />

        <div className="space-y-1.5">
          <Label htmlFor="register-display-name">Display name</Label>
          <Input
            id="register-display-name"
            name="display_name"
            type="text"
            autoComplete="name"
            maxLength={80}
            value={displayName}
            onChange={(e) => setDisplayName(e.target.value)}
            aria-invalid={Boolean(fieldErrors.display_name)}
            aria-describedby={
              fieldErrors.display_name ? "register-display-name-error" : undefined
            }
            placeholder="Maya Lin"
          />
          {fieldErrors.display_name && (
            <p
              id="register-display-name-error"
              className="text-xs text-status-danger"
            >
              {fieldErrors.display_name}
            </p>
          )}
        </div>

        <div className="space-y-1.5">
          <Label htmlFor="register-email">Email</Label>
          <Input
            id="register-email"
            name="email"
            type="email"
            autoComplete="email"
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            aria-invalid={Boolean(fieldErrors.email)}
            aria-describedby={
              fieldErrors.email ? "register-email-error" : undefined
            }
            placeholder="maya@example.com"
          />
          {fieldErrors.email && (
            <p id="register-email-error" className="text-xs text-status-danger">
              {fieldErrors.email}
            </p>
          )}
        </div>

        <div className="space-y-1.5">
          <div className="flex items-center justify-between gap-2">
            <Label htmlFor="register-password">Password</Label>
            <span className="font-mono-tabular text-[11px] text-ink-subtle">
              12–128 CHARS
            </span>
          </div>
          <Input
            id="register-password"
            name="password"
            type="password"
            autoComplete="new-password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            aria-invalid={Boolean(fieldErrors.password)}
            aria-describedby={
              fieldErrors.password ? "register-password-error" : undefined
            }
          />
          {fieldErrors.password && (
            <p id="register-password-error" className="text-xs text-status-danger">
              {fieldErrors.password}
            </p>
          )}
        </div>

        <Button
          type="submit"
          className="w-full"
          disabled={submitting || (rateLimitSeconds !== null && rateLimitSeconds > 0)}
        >
          {submitting ? "Creating account..." : "Create account"}
        </Button>

        <p className="border-t border-border pt-3 text-center text-xs text-ink-muted">
          Already have an account?{" "}
          <Link to="/login" className="font-medium text-accent hover:underline">
            Sign in
          </Link>
        </p>
      </form>
    </div>
  );
}
