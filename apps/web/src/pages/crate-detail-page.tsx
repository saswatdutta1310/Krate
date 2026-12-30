import { useCallback, useEffect, useRef, useState } from "react";
import { Link, useLocation, useParams } from "react-router-dom";
import { Check, Copy, Share2 } from "lucide-react";
import { apiClient, toApiError } from "@/api/client";
import { CrateJoinPanel } from "@/components/crate/crate-join-panel";
import { CrateSlotGrid } from "@/components/crate/crate-slot-grid";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useAuth } from "@/lib/auth-context";
import {
  buildCrateSlots,
  computeRemainingSeconds,
  describeCrateState,
  normalizeCrateCode,
  parseServerClockOffsetMs,
  type CrateDetail,
  type CratePreview,
} from "@/lib/crate";
import {
  useCrateLiveUpdates,
  type CrateEventPayload,
} from "@/lib/crate-stream";
import { formatCountdown, formatMinorMoney } from "@/lib/format";

export function CrateDetailPage() {
  const { code = "" } = useParams();
  const normalizedCode = normalizeCrateCode(code);
  const location = useLocation();
  const { status: authStatus, user } = useAuth();

  const [preview, setPreview] = useState<CratePreview | null>(null);
  const [detail, setDetail] = useState<CrateDetail | null>(null);
  const [loading, setLoading] = useState(true);
  const [notFound, setNotFound] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [serverOffsetMs, setServerOffsetMs] = useState(0);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [copiedLink, setCopiedLink] = useState(false);
  const [liveAnnouncement, setLiveAnnouncement] = useState("");

  const prevPriceRef = useRef<number | null>(null);
  const prevStateRef = useRef<string | null>(null);

  const loadCrate = useCallback(
    async (options?: { silent?: boolean }) => {
      if (!normalizedCode) {
        setNotFound(true);
        setLoading(false);
        return;
      }
      const silent = options?.silent ?? false;
      if (!silent) {
        setLoading(true);
      }
      setNotFound(false);
      if (!silent) {
        setError(null);
      }

      try {
        const previewRes = await apiClient.GET("/crates/code/{code}", {
          params: { path: { code: normalizedCode } },
        });
        if (previewRes.response.status === 404) {
          setNotFound(true);
          setPreview(null);
          setDetail(null);
          return;
        }
        if (previewRes.error || !previewRes.data) {
          throw toApiError(previewRes.error, previewRes.response);
        }

        setServerOffsetMs(parseServerClockOffsetMs(previewRes.response));
        setPreview(previewRes.data);

        if (authStatus === "authenticated") {
          const detailRes = await apiClient.GET("/crates/{crateId}", {
            params: { path: { crateId: previewRes.data.id } },
          });
          if (detailRes.data) {
            setServerOffsetMs(parseServerClockOffsetMs(detailRes.response));
            setDetail(detailRes.data);
          } else {
            setDetail(null);
          }
        } else {
          setDetail(null);
        }
      } catch (err) {
        if (!silent) {
          setError(err instanceof Error ? err.message : "Failed to load crate.");
        }
      } finally {
        if (!silent) {
          setLoading(false);
        }
      }
    },
    [authStatus, normalizedCode],
  );

  useEffect(() => {
    void loadCrate();
  }, [loadCrate]);

  const activeCrate = detail ?? preview;
  const activeStateMeta = activeCrate
    ? describeCrateState(activeCrate.state)
    : null;

  const handleLiveEvent = useCallback((payload: CrateEventPayload) => {
    setPreview((prev) =>
      prev && prev.id === payload.crate_id && payload.version > prev.version
        ? {
            ...prev,
            version: payload.version,
            state: payload.state,
            authorized_seats: payload.authorized_seats,
            current_unit_price: payload.current_unit_price,
          }
        : prev,
    );
    setDetail((prev) =>
      prev && prev.id === payload.crate_id && payload.version > prev.version
        ? {
            ...prev,
            version: payload.version,
            state: payload.state,
            authorized_seats: payload.authorized_seats,
            current_unit_price: payload.current_unit_price,
          }
        : prev,
    );
  }, []);

  const handleResync = useCallback(async () => {
    await loadCrate({ silent: true });
  }, [loadCrate]);

  const streamStatus = useCrateLiveUpdates({
    crateId: activeCrate?.id ?? null,
    version: activeCrate?.version ?? null,
    isTerminal: activeStateMeta?.isTerminal ?? false,
    enabled: authStatus === "authenticated" && Boolean(activeCrate),
    onEvent: handleLiveEvent,
    onResync: handleResync,
  });

  useEffect(() => {
    if (!activeCrate) {
      return;
    }
    const nextAmount = activeCrate.current_unit_price.amount;
    const nextState = activeCrate.state;
    const messages: string[] = [];

    if (prevPriceRef.current !== null && prevPriceRef.current !== nextAmount) {
      const formatted = formatMinorMoney(
        nextAmount,
        activeCrate.current_unit_price.currency,
      );
      messages.push(
        `Live price updated to ${formatted} per seat for ${activeCrate.authorized_seats} authorized seats.`,
      );
    }
    if (prevStateRef.current !== null && prevStateRef.current !== nextState) {
      messages.push(`Crate status changed to ${nextState}.`);
    }

    prevPriceRef.current = nextAmount;
    prevStateRef.current = nextState;

    if (messages.length > 0) {
      setLiveAnnouncement(messages.join(" "));
    }
  }, [activeCrate]);

  useEffect(() => {
    if (!activeCrate || activeCrate.state !== "OPEN") {
      return;
    }
    const timer = window.setInterval(() => {
      setNowMs(Date.now());
    }, 1000);
    return () => {
      window.clearInterval(timer);
    };
  }, [activeCrate]);

  async function handleCopyLink() {
    const shareUrl = `${window.location.origin}/c/${normalizedCode}`;
    try {
      await navigator.clipboard.writeText(shareUrl);
      setCopiedLink(true);
      window.setTimeout(() => setCopiedLink(false), 2000);
    } catch {
      setCopiedLink(false);
    }
  }

  async function handleShareLink() {
    const shareUrl = `${window.location.origin}/c/${normalizedCode}`;
    if (typeof navigator.share === "function") {
      try {
        await navigator.share({
          title: activeCrate
            ? `Join ${activeCrate.product_name} crate (${normalizedCode})`
            : `Join crate ${normalizedCode}`,
          url: shareUrl,
        });
        return;
      } catch {
        // Fall back to copying when share is cancelled or unavailable.
      }
    }
    await handleCopyLink();
  }

  if (loading) {
    return (
      <div
        role="status"
        className="rounded-lg border border-border bg-surface p-8 text-center font-mono-tabular text-xs uppercase tracking-wider text-ink-muted"
      >
        LOADING CRATE {normalizedCode}...
      </div>
    );
  }

  if (notFound) {
    return (
      <div className="mx-auto max-w-md space-y-4 rounded-lg border border-border bg-surface p-6">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          404 // CRATE NOT FOUND
        </p>
        <h1 className="text-lg font-semibold text-ink">
          No crate found for code {normalizedCode || "—"}.
        </h1>
        <p className="text-sm text-ink-muted">
          Check the 6-character Crockford base32 code or ask the host for a fresh invite link.
        </p>
        <div className="flex items-center gap-2">
          <Button asChild variant="outline" size="sm">
            <Link to="/join">Try another code</Link>
          </Button>
          <Button asChild size="sm">
            <Link to="/catalog">Browse catalog</Link>
          </Button>
        </div>
      </div>
    );
  }

  if (error || !activeCrate) {
    return (
      <div
        role="alert"
        className="flex flex-col items-center gap-3 rounded-lg border border-status-danger/40 bg-status-danger-soft p-6 text-center"
      >
        <p className="text-sm text-ink">{error ?? "Failed to load crate."}</p>
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => void loadCrate()}
        >
          Retry
        </Button>
      </div>
    );
  }

  const stateMeta = describeCrateState(activeCrate.state);
  const remainingSeconds = computeRemainingSeconds(
    activeCrate.expires_at,
    serverOffsetMs,
    nowMs,
  );
  const slots = buildCrateSlots(activeCrate, user?.id);

  return (
    <div className="space-y-6">
      <div className="flex flex-col gap-3 border-b border-border pb-4 sm:flex-row sm:items-start sm:justify-between">
        <div>
          <div className="flex flex-wrap items-center gap-2">
            <span className="font-mono-tabular text-sm font-semibold tracking-widest text-accent">
              {activeCrate.code}
            </span>
            <Badge variant={stateMeta.badgeVariant}>{stateMeta.label}</Badge>
            <span className="font-mono-tabular text-xs text-ink-subtle">
              v{activeCrate.version}
            </span>
            {streamStatus === "live" && (
              <Badge variant="ok">LIVE</Badge>
            )}
            {streamStatus === "reconnecting" && (
              <Badge variant="warn">RECONNECTING</Badge>
            )}
          </div>
          <div className="sr-only" aria-live="polite" aria-atomic="true">
            {liveAnnouncement}
          </div>
          <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
            {activeCrate.product_name}
          </h1>
          {preview?.vendor_name && (
            <p className="mt-0.5 text-xs text-ink-muted">
              by {preview.vendor_name}
            </p>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div
            aria-label="Time remaining"
            className="rounded-md border border-border bg-surface px-2.5 py-1.5 font-mono-tabular text-xs text-ink"
          >
            {activeCrate.state === "OPEN"
              ? `T-${formatCountdown(remainingSeconds)}`
              : stateMeta.label}
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void handleCopyLink()}
          >
            {copiedLink ? <Check /> : <Copy />}
            {copiedLink ? "Copied link" : "Copy link"}
          </Button>
          <Button
            type="button"
            variant="secondary"
            size="sm"
            onClick={() => void handleShareLink()}
          >
            <Share2 />
            Share
          </Button>
        </div>
      </div>

      <div className="grid gap-6 lg:grid-cols-3">
        <div className="space-y-4 lg:col-span-2">
          <div className="flex items-center justify-between">
            <h2 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
              SLOT BAY (MIN {activeCrate.min_seats} / MAX {activeCrate.max_seats})
            </h2>
            <span className="font-mono-tabular text-xs text-ink-muted">
              {activeCrate.authorized_seats} AUTHORIZED
            </span>
          </div>
          <CrateSlotGrid
            maxSeats={activeCrate.max_seats}
            minSeats={activeCrate.min_seats}
            slots={slots}
          />
          {authStatus === "authenticated" && user ? (
            <CrateJoinPanel
              crate={activeCrate}
              currentUserId={user.id}
              onUpdated={handleResync}
            />
          ) : (
            activeCrate.state === "OPEN" && (
              <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-surface p-4">
                <p className="text-sm text-ink-muted">
                  Sign in to claim a seat and authorize your hold.
                </p>
                <Button asChild size="sm">
                  <Link to="/login" state={{ from: location }}>
                    Sign in to join
                  </Link>
                </Button>
              </div>
            )
          )}
        </div>

        <aside className="space-y-4 rounded-lg border border-border bg-surface p-4">
          <h2 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
            LIVE PRICE
          </h2>
          <div className="font-mono-tabular text-2xl font-semibold text-ink">
            {formatMinorMoney(
              activeCrate.current_unit_price.amount,
              activeCrate.current_unit_price.currency,
            )}
            <span className="ml-1 text-xs font-normal text-ink-muted">
              / seat
            </span>
          </div>
          <p className="text-xs text-ink-muted">
            Guaranteed maximum:{" "}
            <span className="font-mono-tabular font-medium text-ink">
              {formatMinorMoney(
                activeCrate.promised_max_unit_price.amount,
                activeCrate.promised_max_unit_price.currency,
              )}
            </span>
          </p>
        </aside>
      </div>
    </div>
  );
}
