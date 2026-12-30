import { useCallback, useEffect, useState, type FormEvent } from "react";
import { ShieldCheck } from "lucide-react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { apiClient, toApiError } from "@/api/client";
import type { components } from "@/api/schema";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { maskLicenseKey } from "@/lib/payment";

type LicenseKeySummary = components["schemas"]["LicenseKeySummary"];

export function VerifyLicensePage() {
  const { licenseId: paramId } = useParams();
  const navigate = useNavigate();
  const [inputId, setInputId] = useState(paramId ?? "");
  const [checking, setChecking] = useState(false);
  const [result, setResult] = useState<LicenseKeySummary | null>(null);
  const [statusKind, setStatusKind] = useState<
    "idle" | "valid" | "not_found" | "unauthorized" | "error"
  >("idle");
  const [message, setMessage] = useState<string | null>(null);

  const verifyId = useCallback(async (id: string) => {
    const trimmed = id.trim();
    if (!trimmed) {
      return;
    }
    setChecking(true);
    setResult(null);
    setMessage(null);

    try {
      const { data, error, response } = await apiClient.GET(
        "/licenses/{licenseId}",
        {
          params: { path: { licenseId: trimmed } },
        },
      );
      if (response.status === 404) {
        setStatusKind("not_found");
        setMessage("No issued license matched that ID.");
        return;
      }
      if (response.status === 401) {
        setStatusKind("unauthorized");
        setMessage("Sign in to verify private license ownership.");
        return;
      }
      if (error || !data) {
        throw toApiError(error, response);
      }
      setResult(data);
      setStatusKind("valid");
    } catch (err) {
      setStatusKind("error");
      setMessage(err instanceof Error ? err.message : "Verification failed.");
    } finally {
      setChecking(false);
    }
  }, []);

  useEffect(() => {
    if (paramId) {
      setInputId(paramId);
      void verifyId(paramId);
    }
  }, [paramId, verifyId]);

  function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const cleaned = inputId.trim();
    if (!cleaned) {
      return;
    }
    if (cleaned !== paramId) {
      void navigate(`/verify/${cleaned}`);
    } else {
      void verifyId(cleaned);
    }
  }

  return (
    <div className="mx-auto max-w-lg space-y-6">
      <div className="border-b border-border pb-4">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          LICENSE VERIFICATION // PUBLIC CHECK
        </p>
        <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
          Verify a license
        </h1>
      </div>

      <form
        onSubmit={handleSubmit}
        className="space-y-4 rounded-lg border border-border bg-surface p-5"
      >
        <div className="space-y-1.5">
          <Label htmlFor="verify-license-id">License ID</Label>
          <Input
            id="verify-license-id"
            value={inputId}
            onChange={(e) => setInputId(e.target.value)}
            placeholder="key_01JX8800000000000000000001"
            className="font-mono-tabular"
          />
        </div>
        <Button type="submit" className="w-full" disabled={checking}>
          {checking ? "Verifying..." : "Verify license"}
        </Button>
      </form>

      {statusKind === "valid" && result && (
        <section
          role="status"
          className="space-y-3 rounded-lg border border-status-ok/40 bg-status-ok-soft p-5"
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <ShieldCheck className="size-4 text-status-ok" aria-hidden="true" />
              <h2 className="text-sm font-semibold text-ink">
                Valid issued license
              </h2>
            </div>
            <Badge variant="ok">VERIFIED</Badge>
          </div>
          <dl className="space-y-1.5 font-mono-tabular text-xs">
            <div className="flex justify-between gap-2">
              <dt className="text-ink-muted">PRODUCT</dt>
              <dd className="text-ink">{result.product_name}</dd>
            </div>
            <div className="flex justify-between gap-2">
              <dt className="text-ink-muted">MASKED KEY</dt>
              <dd className="text-ink">{maskLicenseKey(result.key_value)}</dd>
            </div>
            <div className="flex justify-between gap-2">
              <dt className="text-ink-muted">ISSUED AT</dt>
              <dd className="text-ink">{result.issued_at.slice(0, 10)}</dd>
            </div>
          </dl>
        </section>
      )}

      {(statusKind === "not_found" ||
        statusKind === "unauthorized" ||
        statusKind === "error") && (
        <section
          role="alert"
          className="space-y-3 rounded-lg border border-status-warn/40 bg-status-warn-soft p-4"
        >
          <div className="flex items-center justify-between gap-2">
            <Badge variant="warn">
              {statusKind === "not_found"
                ? "NOT FOUND"
                : statusKind === "unauthorized"
                  ? "AUTH REQUIRED"
                  : "ERROR"}
            </Badge>
          </div>
          <p className="text-xs text-ink">{message}</p>
          {statusKind === "unauthorized" && (
            <Button asChild variant="outline" size="sm">
              <Link to="/login">Sign in</Link>
            </Button>
          )}
        </section>
      )}
    </div>
  );
}
