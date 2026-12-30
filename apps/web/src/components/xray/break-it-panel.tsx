import { useState } from "react";
import { AlertTriangle, CheckCircle2, Play } from "lucide-react";
import { ApiError, apiClient, toApiError } from "@/api/client";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useAuth } from "@/lib/auth-context";
import { createIdempotencyKey } from "@/lib/idempotency";

interface ScenarioResult {
  passedExpectation: boolean;
  statusLabel: string;
  summary: string;
}

type ScenarioId =
  | "idempotency-replay"
  | "idempotency-mismatch"
  | "seat-conflict"
  | "stale-version";

interface BreakItPanelProps {
  onScenarioComplete?: () => void;
}

export function BreakItPanel({ onScenarioComplete }: BreakItPanelProps) {
  const { status: authStatus } = useAuth();
  const [runningId, setRunningId] = useState<ScenarioId | null>(null);
  const [results, setResults] = useState<Partial<Record<ScenarioId, ScenarioResult>>>({});

  async function runScenario(id: ScenarioId) {
    setRunningId(id);
    try {
      if (id === "idempotency-replay") {
        const key = createIdempotencyKey();
        const body = {
          product_id: "prd_01JX8100000000000000000001",
          min_seats: 1,
          max_seats: 2,
          duration_hours: 1,
        };
        const first = await apiClient.POST("/crates", {
          params: { header: { "Idempotency-Key": key } },
          body,
        });
        const second = await apiClient.POST("/crates", {
          params: { header: { "Idempotency-Key": key } },
          body,
        });

        const sameId =
          Boolean(first.data?.id) && first.data?.id === second.data?.id;
        setResults((prev) => ({
          ...prev,
          [id]: {
            passedExpectation: sameId,
            statusLabel: `${first.response.status} -> ${second.response.status}`,
            summary: sameId
              ? `Replayed same crate ${first.data?.id} without creating a duplicate.`
              : `Received ${first.response.status} then ${second.response.status}.`,
          },
        }));
      } else if (id === "idempotency-mismatch") {
        const key = createIdempotencyKey();
        await apiClient.POST("/crates", {
          params: { header: { "Idempotency-Key": key } },
          body: {
            product_id: "prd_01JX8100000000000000000001",
            min_seats: 1,
            max_seats: 2,
            duration_hours: 1,
          },
        });
        const second = await apiClient.POST("/crates", {
          params: { header: { "Idempotency-Key": key } },
          body: {
            product_id: "prd_01JX8100000000000000000001",
            min_seats: 1,
            max_seats: 4,
            duration_hours: 1,
          },
        });
        const err = second.error ? toApiError(second.error, second.response) : null;
        const rejected422 = second.response.status === 422;
        setResults((prev) => ({
          ...prev,
          [id]: {
            passedExpectation: rejected422,
            statusLabel: `HTTP ${second.response.status}${err ? ` ${err.code}` : ""}`,
            summary:
              err?.detail ??
              "Server rejected reused Idempotency-Key with mismatched body.",
          },
        }));
      } else if (id === "seat-conflict") {
        const created = await apiClient.POST("/crates", {
          params: { header: { "Idempotency-Key": createIdempotencyKey() } },
          body: {
            product_id: "prd_01JX8100000000000000000001",
            min_seats: 1,
            max_seats: 1,
            duration_hours: 1,
          },
        });
        if (!created.data) {
          throw toApiError(created.error, created.response);
        }
        await apiClient.POST("/crates/{crateId}/join", {
          params: {
            path: { crateId: created.data.id },
            header: { "Idempotency-Key": createIdempotencyKey() },
          },
          body: { payment_method_token: "pm_tok_visa_4242" },
        });
        const conflict = await apiClient.POST("/crates/{crateId}/join", {
          params: {
            path: { crateId: created.data.id },
            header: { "Idempotency-Key": createIdempotencyKey() },
          },
          body: { payment_method_token: "pm_tok_visa_4242" },
        });
        const err = conflict.error
          ? toApiError(conflict.error, conflict.response)
          : null;
        const is409 = conflict.response.status === 409;
        setResults((prev) => ({
          ...prev,
          [id]: {
            passedExpectation: is409,
            statusLabel: `HTTP ${conflict.response.status}${err ? ` ${err.code}` : ""}`,
            summary:
              err?.detail ??
              "Second join on full crate was blocked with 409 Conflict.",
          },
        }));
      } else if (id === "stale-version") {
        const res = await apiClient.PATCH("/vendor/products/{productId}", {
          params: {
            path: { productId: "prd_01JX8100000000000000000001" },
          },
          headers: { "If-Match": "v0" },
          body: {
            summary: "Stale write test",
          },
        });
        const err = res.error ? toApiError(res.error, res.response) : null;
        const is409 = res.response.status === 409;
        setResults((prev) => ({
          ...prev,
          [id]: {
            passedExpectation: is409,
            statusLabel: `HTTP ${res.response.status}${err ? ` ${err.code}` : ""}`,
            summary:
              err?.detail ??
              "Outdated product version was rejected with 409 Conflict.",
          },
        }));
      }
      onScenarioComplete?.();
    } catch (err) {
      const apiErr = err instanceof ApiError ? err : null;
      setResults((prev) => ({
        ...prev,
        [id]: {
          passedExpectation: false,
          statusLabel: apiErr ? `HTTP ${apiErr.status}` : "ERROR",
          summary: err instanceof Error ? err.message : "Scenario failed.",
        },
      }));
    } finally {
      setRunningId(null);
    }
  }

  const scenarios: Array<{
    id: ScenarioId;
    title: string;
    expectation: string;
    buttonLabel: string;
  }> = [
    {
      id: "idempotency-replay",
      title: "Duplicate Idempotency-Key replay",
      expectation:
        "Should happen: Sending the exact same request and Idempotency-Key twice returns the original resource without creating a duplicate.",
      buttonLabel: "Run replay",
    },
    {
      id: "idempotency-mismatch",
      title: "Idempotency-Key body mismatch",
      expectation:
        "Should happen: Reusing an Idempotency-Key with a different payload is rejected with 422 Unprocessable Entity.",
      buttonLabel: "Run mismatch",
    },
    {
      id: "seat-conflict",
      title: "Join full / closed crate",
      expectation:
        "Should happen: Attempting to claim a seat after the crate is full/locked returns 409 Conflict with no extra hold.",
      buttonLabel: "Run conflict",
    },
    {
      id: "stale-version",
      title: "Stale optimistic lock version",
      expectation:
        "Should happen: Updating a product with an outdated version returns 409 Conflict instead of overwriting newer edits.",
      buttonLabel: "Run stale write",
    },
  ];

  return (
    <section aria-label="Break It failure lab" className="space-y-3">
      {authStatus !== "authenticated" && (
        <div className="rounded-md border border-status-warn/40 bg-status-warn-soft px-3 py-2 text-xs text-ink">
          Select a persona (Buyer, Teammate, or Vendor) above to run authenticated failure scenarios.
        </div>
      )}

      {scenarios.map((scenario) => {
        const result = results[scenario.id];
        const isRunning = runningId === scenario.id;

        return (
          <div
            key={scenario.id}
            className="space-y-2 rounded-md border border-border bg-sunken p-3"
          >
            <div className="flex items-start justify-between gap-2">
              <div className="space-y-1">
                <h3 className="text-xs font-semibold text-ink">
                  {scenario.title}
                </h3>
                <p className="text-[11px] leading-relaxed text-ink-muted">
                  {scenario.expectation}
                </p>
              </div>
              <Button
                type="button"
                size="sm"
                variant="outline"
                disabled={authStatus !== "authenticated" || runningId !== null}
                onClick={() => void runScenario(scenario.id)}
              >
                <Play className="size-3" aria-hidden="true" />
                {isRunning ? "Running..." : scenario.buttonLabel}
              </Button>
            </div>

            {result && (
              <div
                role="status"
                className={`rounded-sm border px-2.5 py-2 text-xs ${
                  result.passedExpectation
                    ? "border-status-ok/40 bg-status-ok-soft"
                    : "border-status-danger/40 bg-status-danger-soft"
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-1.5 font-mono-tabular font-semibold text-ink">
                    {result.passedExpectation ? (
                      <CheckCircle2 className="size-3.5 text-status-ok" aria-hidden="true" />
                    ) : (
                      <AlertTriangle className="size-3.5 text-status-danger" aria-hidden="true" />
                    )}
                    What happened
                  </span>
                  <Badge variant={result.passedExpectation ? "ok" : "danger"}>
                    {result.statusLabel}
                  </Badge>
                </div>
                <p className="mt-1 text-[11px] text-ink-muted">
                  {result.summary}
                </p>
              </div>
            )}
          </div>
        );
      })}
    </section>
  );
}
