import { useEffect, useRef, useState } from "react";
import { authorizedFetch } from "@/api/client";
import type { components } from "@/api/schema";

export type CrateEventPayload = components["schemas"]["CrateEventPayload"];

export type CrateStreamStatus = "idle" | "connecting" | "live" | "reconnecting";

export interface ParsedSseEvent {
  id: string | null;
  event: string;
  data: string;
}

export function parseSseBuffer(buffer: string): {
  events: ParsedSseEvent[];
  rest: string;
} {
  const normalized = buffer.replaceAll("\r\n", "\n");
  const blocks = normalized.split("\n\n");
  const rest = blocks.pop() ?? "";
  const events: ParsedSseEvent[] = [];

  for (const block of blocks) {
    if (!block.trim()) {
      continue;
    }
    let id: string | null = null;
    let event = "message";
    const dataLines: string[] = [];

    for (const line of block.split("\n")) {
      if (line.startsWith(":")) {
        continue;
      }
      const colonIdx = line.indexOf(":");
      const field = colonIdx === -1 ? line : line.slice(0, colonIdx);
      let value = colonIdx === -1 ? "" : line.slice(colonIdx + 1);
      if (value.startsWith(" ")) {
        value = value.slice(1);
      }

      if (field === "id") {
        id = value;
      } else if (field === "event") {
        event = value;
      } else if (field === "data") {
        dataLines.push(value);
      }
    }

    if (dataLines.length > 0) {
      events.push({ id, event, data: dataLines.join("\n") });
    }
  }

  return { events, rest };
}

interface UseCrateLiveUpdatesOptions {
  crateId: string | null;
  version: number | null;
  isTerminal: boolean;
  enabled: boolean;
  onEvent: (payload: CrateEventPayload) => void;
  onResync: () => Promise<void>;
}

export function useCrateLiveUpdates({
  crateId,
  version,
  isTerminal,
  enabled,
  onEvent,
  onResync,
}: UseCrateLiveUpdatesOptions): CrateStreamStatus {
  const [status, setStatus] = useState<CrateStreamStatus>("idle");
  const lastVersionRef = useRef<number>(version ?? 0);
  const onEventRef = useRef(onEvent);
  const onResyncRef = useRef(onResync);

  onEventRef.current = onEvent;
  onResyncRef.current = onResync;

  useEffect(() => {
    if (typeof version === "number" && version > lastVersionRef.current) {
      lastVersionRef.current = version;
    }
  }, [version]);

  useEffect(() => {
    if (!enabled || !crateId || isTerminal) {
      setStatus("idle");
      return;
    }

    let cancelled = false;
    let activeController: AbortController | null = null;
    let reconnectTimer: number | null = null;
    let attempt = 0;

    function handlePayload(payload: CrateEventPayload) {
      const prevVersion = lastVersionRef.current;
      if (payload.version <= prevVersion) {
        return;
      }
      lastVersionRef.current = payload.version;
      onEventRef.current(payload);

      if (prevVersion > 0 && payload.version > prevVersion + 1) {
        void onResyncRef.current();
      }
    }

    async function connect(isReconnect: boolean) {
      if (cancelled) {
        return;
      }
      setStatus(isReconnect ? "reconnecting" : "connecting");

      if (isReconnect) {
        await onResyncRef.current();
        if (cancelled) {
          return;
        }
      }

      const controller = new AbortController();
      activeController = controller;

      const headers: Record<string, string> = {
        Accept: "text/event-stream",
      };
      if (lastVersionRef.current > 0) {
        headers["Last-Event-ID"] = String(lastVersionRef.current);
      }

      try {
        const response = await authorizedFetch(`/events/crates/${crateId}`, {
          method: "GET",
          headers,
          signal: controller.signal,
        });

        if (!response.ok) {
          throw new Error(`SSE HTTP ${response.status}`);
        }

        if (cancelled) {
          return;
        }
        attempt = 0;
        setStatus("live");

        if (response.body && typeof response.body.getReader === "function") {
          const reader = response.body.getReader();
          const decoder = new TextDecoder();
          let buffer = "";

          while (!cancelled) {
            const { done, value } = await reader.read();
            if (done) {
              break;
            }
            buffer += decoder.decode(value, { stream: true });
            const parsed = parseSseBuffer(buffer);
            buffer = parsed.rest;
            for (const evt of parsed.events) {
              try {
                const payload = JSON.parse(evt.data) as CrateEventPayload;
                handlePayload(payload);
              } catch {
                // Ignore malformed keepalive or non-JSON frames.
              }
            }
          }
        } else {
          const text = await response.text();
          const parsed = parseSseBuffer(`${text}\n\n`);
          for (const evt of parsed.events) {
            try {
              const payload = JSON.parse(evt.data) as CrateEventPayload;
              handlePayload(payload);
            } catch {
              // Ignore malformed frames.
            }
          }
        }
      } catch (err) {
        if (
          cancelled ||
          (err instanceof Error && err.name === "AbortError")
        ) {
          return;
        }
      }

      if (cancelled) {
        return;
      }

      setStatus("reconnecting");
      const delayMs = Math.min(10_000, 500 * 2 ** attempt);
      attempt += 1;
      reconnectTimer = window.setTimeout(() => {
        void connect(true);
      }, delayMs);
    }

    void connect(false);

    return () => {
      cancelled = true;
      if (reconnectTimer !== null) {
        window.clearTimeout(reconnectTimer);
      }
      if (activeController) {
        activeController.abort();
      }
    };
  }, [crateId, enabled, isTerminal]);

  return status;
}
