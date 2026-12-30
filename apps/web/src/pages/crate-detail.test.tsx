import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { http, HttpResponse } from "msw";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";
import { ProtectedRoute } from "@/components/auth/protected-route";
import { AppShell } from "@/components/layout/app-shell";
import { AuthProvider } from "@/lib/auth";
import { ThemeProvider } from "@/lib/theme";
import { MOCK_PRODUCTS } from "@/mocks/handlers";
import { server } from "@/mocks/server";
import { CrateDetailPage } from "@/pages/crate-detail-page";
import { HostPage } from "@/pages/host-page";
import { LoginPage } from "@/pages/login-page";

function renderApp(initialEntries: string[]) {
  return render(
    <ThemeProvider>
      <AuthProvider>
        <MemoryRouter initialEntries={initialEntries}>
          <Routes>
            <Route element={<AppShell />}>
              <Route path="login" element={<LoginPage />} />
              <Route path="c/:code" element={<CrateDetailPage />} />
              <Route element={<ProtectedRoute />}>
                <Route path="host" element={<HostPage />} />
              </Route>
            </Route>
          </Routes>
        </MemoryRouter>
      </AuthProvider>
    </ThemeProvider>,
  );
}

async function signIn(user: ReturnType<typeof userEvent.setup>) {
  await waitFor(() => {
    expect(
      screen.getByRole("heading", { name: /sign in to stackcrate/i }),
    ).toBeInTheDocument();
  });
  await user.type(screen.getByLabelText(/email/i), "maya@example.com");
  await user.type(
    screen.getByLabelText(/password/i),
    "correct-horse-battery-staple",
  );
  await user.click(screen.getByRole("button", { name: /^sign in$/i }));
}

function makeCrateDetail(overrides?: Record<string, unknown>) {
  const tiers = MOCK_PRODUCTS[0]?.active_price_version?.tiers ?? [];
  return {
    id: "crt_test_1",
    code: "9X4M2K",
    product_id: "prd_01JX8100000000000000000001",
    product_name: "Forge Profiler Pro",
    price_version_id: "pvr_01JX8100000000000000000010",
    host_id: "usr_host_other",
    min_seats: 5,
    max_seats: 15,
    authorized_seats: 8,
    current_unit_price: { amount: 3900, currency: "USD" },
    promised_max_unit_price: { amount: 3900, currency: "USD" },
    state: "OPEN",
    version: 4,
    expires_at: new Date(Date.now() + 2 * 3600 * 1000).toISOString(),
    created_at: new Date(Date.now() - 3600 * 1000).toISOString(),
    tiers,
    seats: Array.from({ length: 8 }, (_, idx) => ({
      id: `set_${idx + 1}`,
      crate_id: "crt_test_1",
      user_id: idx === 0 ? "usr_host_other" : `usr_peer_${idx + 1}`,
      payment_id: `pay_${idx + 1}`,
      payment_state: "AUTHORIZED",
      authorized_amount: { amount: 3900, currency: "USD" },
      captured_amount: null,
      joined_at: new Date(Date.now() - (10 - idx) * 60_000).toISOString(),
    })),
    ...overrides,
  };
}

function makeCratePreview(detail: ReturnType<typeof makeCrateDetail>) {
  return {
    id: detail.id,
    code: detail.code,
    product_id: detail.product_id,
    product_name: detail.product_name,
    vendor_name: "ForgeWorks",
    min_seats: detail.min_seats,
    max_seats: detail.max_seats,
    authorized_seats: detail.authorized_seats,
    current_unit_price: detail.current_unit_price,
    promised_max_unit_price: detail.promised_max_unit_price,
    state: detail.state,
    version: detail.version,
    expires_at: detail.expires_at,
    tiers: detail.tiers,
  };
}

describe("crate detail, live updates, reconnect, and seat conflicts", () => {
  it("creates a crate on /host and renders invite preview with ceiling, next tier, what-if preview, and copy link", async () => {
    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });

    renderApp(["/host?productId=prd_01JX8100000000000000000001"]);
    await signIn(user);

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: /create crate/i }),
      ).toBeInTheDocument();
    });

    await user.click(screen.getByRole("button", { name: /create crate/i }));

    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: /forge profiler pro/i }),
      ).toBeInTheDocument();
    });

    expect(screen.getByText(/guaranteed maximum:/i)).toBeInTheDocument();
    expect(screen.getByText("PREVIEW ONLY")).toBeInTheDocument();

    const slider = screen.getByLabelText(/simulate \d+ seats/i);
    fireEvent.change(slider, { target: { value: "10" } });
    expect(screen.getByText(/simulate 10 seats/i)).toBeInTheDocument();
    expect(screen.getByText(/\$29\.00\/seat/i)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /copy link/i }));
    expect(writeText).toHaveBeenCalledWith(
      expect.stringMatching(/\/c\/7K4M9P$/),
    );
  });

  it("handles seat conflict resync and Idempotency-Key reuse across login redirect", async () => {
    const user = userEvent.setup();
    let crateState = makeCrateDetail({ authorized_seats: 8 });
    const joinKeys: string[] = [];
    let joinCalls = 0;

    server.use(
      http.get("/api/v1/crates/code/:code", () =>
        HttpResponse.json(makeCratePreview(crateState), {
          status: 200,
          headers: { Date: new Date().toUTCString() },
        }),
      ),
      http.get("/api/v1/crates/:crateId", () =>
        HttpResponse.json(crateState, {
          status: 200,
          headers: { Date: new Date().toUTCString() },
        }),
      ),
      http.post("/api/v1/crates/:crateId/join", ({ request }) => {
        joinCalls += 1;
        joinKeys.push(request.headers.get("Idempotency-Key") ?? "");
        if (joinCalls === 1) {
          return HttpResponse.json(
            {
              type: "https://stackcrate.dev/problems/conflict",
              title: "Conflict",
              status: 409,
              detail: "A request with this Idempotency-Key is still running.",
              code: "IDEMPOTENCY_IN_FLIGHT",
            },
            { status: 409 },
          );
        }
        crateState = makeCrateDetail({
          authorized_seats: 15,
          state: "LOCKED",
          version: 9,
          current_unit_price: { amount: 2900, currency: "USD" },
        });
        return HttpResponse.json(
          {
            type: "https://stackcrate.dev/problems/crate-full",
            title: "Conflict",
            status: 409,
            detail: "All seats in this crate are already filled.",
            code: "CRATE_FULL",
          },
          { status: 409 },
        );
      }),
    );

    renderApp(["/c/9X4M2K"]);

    await waitFor(() => {
      expect(screen.getByText(/2 more people saves \$10\.00\/seat/i)).toBeInTheDocument();
    });

    await user.click(screen.getByRole("link", { name: /sign in to join/i }));
    await signIn(user);

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: /join crate & authorize hold/i }),
      ).toBeInTheDocument();
    });

    await user.click(
      screen.getByRole("button", { name: /join crate & authorize hold/i }),
    );
    await waitFor(() => {
      expect(screen.getByRole("button", { name: /retry join/i })).toBeInTheDocument();
    });

    await user.click(screen.getByRole("button", { name: /retry join/i }));

    await waitFor(() => {
      expect(screen.getByText(/crate locked — preparing capture/i)).toBeInTheDocument();
    });

    expect(joinKeys).toHaveLength(2);
    expect(joinKeys[0]).toBeTruthy();
    expect(joinKeys[0]).toBe(joinKeys[1]);
    expect(screen.getByText("15 AUTHORIZED")).toBeInTheDocument();
  });

  it("announces SSE price roll-down to screen readers, resyncs on version gap, and reconnects with Last-Event-ID", async () => {
    const user = userEvent.setup();
    let crateState = makeCrateDetail({ authorized_seats: 8, version: 4 });
    let sseConnections = 0;
    const lastEventIds: Array<string | null> = [];
    let detailFetches = 0;

    server.use(
      http.get("/api/v1/crates/code/:code", () =>
        HttpResponse.json(makeCratePreview(crateState), {
          status: 200,
          headers: { Date: new Date().toUTCString() },
        }),
      ),
      http.get("/api/v1/crates/:crateId", () => {
        detailFetches += 1;
        return HttpResponse.json(crateState, {
          status: 200,
          headers: { Date: new Date().toUTCString() },
        });
      }),
      http.get("/api/v1/events/crates/:crateId", ({ request }) => {
        sseConnections += 1;
        lastEventIds.push(request.headers.get("Last-Event-ID"));

        if (sseConnections === 1) {
          // Send v5 (rolls price down to $29.00) and then v7 (version gap!) and close stream to trigger reconnect
          const encoder = new TextEncoder();
          const stream = new ReadableStream<Uint8Array>({
            start(controller) {
              controller.enqueue(
                encoder.encode(
                  `id: 5\nevent: crate.updated\ndata: ${JSON.stringify({
                    crate_id: "crt_test_1",
                    version: 5,
                    state: "OPEN",
                    authorized_seats: 10,
                    current_unit_price: { amount: 2900, currency: "USD" },
                    event_type: "crate.updated",
                  })}\n\n`,
                ),
              );
              crateState = makeCrateDetail({
                authorized_seats: 12,
                version: 7,
                current_unit_price: { amount: 2900, currency: "USD" },
              });
              controller.enqueue(
                encoder.encode(
                  `id: 7\nevent: crate.updated\ndata: ${JSON.stringify({
                    crate_id: "crt_test_1",
                    version: 7,
                    state: "OPEN",
                    authorized_seats: 12,
                    current_unit_price: { amount: 2900, currency: "USD" },
                    event_type: "crate.updated",
                  })}\n\n`,
                ),
              );
              controller.close();
            },
          });
          return new HttpResponse(stream, {
            status: 200,
            headers: { "Content-Type": "text/event-stream" },
          });
        }

        const stream = new ReadableStream<Uint8Array>({
          start(controller) {
            controller.enqueue(new TextEncoder().encode(": reconnected\n\n"));
            request.signal.addEventListener(
              "abort",
              () => {
                try {
                  controller.close();
                } catch {
                  // Already closed.
                }
              },
              { once: true },
            );
          },
        });
        return new HttpResponse(stream, {
          status: 200,
          headers: { "Content-Type": "text/event-stream" },
        });
      }),
    );

    renderApp(["/c/9X4M2K"]);
    await waitFor(() => {
      expect(screen.getByRole("link", { name: /sign in to join/i })).toBeInTheDocument();
    });
    await user.click(screen.getByRole("link", { name: /sign in to join/i }));
    await signIn(user);

    // Screen reader live region should announce the price drop to $29.00
    await waitFor(() => {
      expect(
        screen.getByText(/live price updated to \$29\.00 per seat/i),
      ).toBeInTheDocument();
    });

    // Version gap (5 -> 7) + reconnect should trigger resync detail fetches and reconnect with Last-Event-ID: 7
    await waitFor(
      () => {
        expect(sseConnections).toBeGreaterThanOrEqual(2);
      },
      { timeout: 3000 },
    );
    expect(lastEventIds[1]).toBe("7");
    expect(detailFetches).toBeGreaterThanOrEqual(2);
    expect(screen.getByText("12 AUTHORIZED")).toBeInTheDocument();
  });

  it.each([
    { state: "COMPLETED", heading: /crate completed/i, extra: /view my license keys/i },
    { state: "EXPIRED", heading: /crate expired/i, extra: /no one was charged/i },
    { state: "CANCELLED", heading: /crate cancelled by host/i, extra: /no one was charged/i },
    { state: "FAILED", heading: /crate settlement failed/i, extra: /refunded/i },
  ] as const)(
    "renders clear outcome banner for $state",
    async ({ state, heading, extra }) => {
      const crateState = makeCrateDetail({ state, authorized_seats: 5 });
      server.use(
        http.get("/api/v1/crates/code/:code", () =>
          HttpResponse.json(makeCratePreview(crateState), { status: 200 }),
        ),
      );

      renderApp(["/c/9X4M2K"]);

      await waitFor(() => {
        expect(screen.getByRole("heading", { name: heading })).toBeInTheDocument();
      });
      expect(screen.getByText(extra)).toBeInTheDocument();
    },
  );
});
