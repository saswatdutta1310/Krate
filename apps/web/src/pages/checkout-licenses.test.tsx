import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { http, HttpResponse } from "msw";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";
import { ProtectedRoute } from "@/components/auth/protected-route";
import { AppShell } from "@/components/layout/app-shell";
import { AuthProvider } from "@/lib/auth";
import { ThemeProvider } from "@/lib/theme";
import { MOCK_ORDERS } from "@/mocks/handlers";
import { server } from "@/mocks/server";
import { LicensesPage } from "@/pages/licenses-page";
import { LoginPage } from "@/pages/login-page";
import { OrderDetailPage } from "@/pages/order-detail-page";
import { SoloCheckoutPage } from "@/pages/solo-checkout-page";
import { VerifyLicensePage } from "@/pages/verify-license-page";

function renderApp(initialEntries: string[]) {
  return render(
    <ThemeProvider>
      <AuthProvider>
        <MemoryRouter initialEntries={initialEntries}>
          <Routes>
            <Route element={<AppShell />}>
              <Route path="login" element={<LoginPage />} />
              <Route path="verify" element={<VerifyLicensePage />} />
              <Route path="verify/:licenseId" element={<VerifyLicensePage />} />
              <Route element={<ProtectedRoute />}>
                <Route
                  path="checkout/:productId"
                  element={<SoloCheckoutPage />}
                />
                <Route path="orders/:orderId" element={<OrderDetailPage />} />
                <Route path="licenses" element={<LicensesPage />} />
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

describe("solo checkout retries, order states, and licenses", () => {
  it("reuses the same Idempotency-Key on retry and shows pending state honestly", async () => {
    const user = userEvent.setup();
    const joinKeys: string[] = [];
    let crateCreates = 0;

    server.use(
      http.post("/api/v1/crates", () => {
        crateCreates += 1;
        return HttpResponse.json(
          {
            id: "crt_solo_retry_1",
            code: "7K4M9P",
            product_id: "prd_01JX8100000000000000000001",
            product_name: "Forge Profiler Pro",
            price_version_id: "pvr_01JX8100000000000000000010",
            host_id: "usr_01JX8A2B3C4D5E6F7G8H9J0K",
            min_seats: 1,
            max_seats: 1,
            authorized_seats: 0,
            current_unit_price: { amount: 4900, currency: "USD" },
            promised_max_unit_price: { amount: 4900, currency: "USD" },
            state: "OPEN",
            version: 1,
            expires_at: "2026-12-31T08:50:00Z",
            created_at: "2026-12-30T08:50:00Z",
            tiers: [],
            seats: [],
          },
          { status: 201 },
        );
      }),
      http.post("/api/v1/crates/:crateId/join", ({ request }) => {
        const key = request.headers.get("Idempotency-Key") ?? "";
        joinKeys.push(key);
        if (joinKeys.length === 1) {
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
        return HttpResponse.json(
          {
            crate: {
              id: "crt_solo_retry_1",
              code: "7K4M9P",
              product_id: "prd_01JX8100000000000000000001",
              product_name: "Forge Profiler Pro",
              price_version_id: "pvr_01JX8100000000000000000010",
              host_id: "usr_01JX8A2B3C4D5E6F7G8H9J0K",
              min_seats: 1,
              max_seats: 1,
              authorized_seats: 1,
              current_unit_price: { amount: 4900, currency: "USD" },
              promised_max_unit_price: { amount: 4900, currency: "USD" },
              state: "CAPTURING",
              version: 2,
              expires_at: "2026-12-31T08:50:00Z",
              created_at: "2026-12-30T08:50:00Z",
            },
            seat: {
              id: "set_retry_1",
              crate_id: "crt_solo_retry_1",
              user_id: "usr_01JX8A2B3C4D5E6F7G8H9J0K",
              payment_id: "pay_retry_1",
              payment_state: "AUTHORIZING",
              authorized_amount: { amount: 4900, currency: "USD" },
              captured_amount: null,
              joined_at: "2026-12-30T08:52:00Z",
            },
            order_id: "ord_retry_1",
            payment_id: "pay_retry_1",
          },
          { status: 201 },
        );
      }),
    );

    renderApp(["/checkout/prd_01JX8100000000000000000001"]);
    await signIn(user);

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: /authorize & buy/i }),
      ).toBeEnabled();
    });

    await user.click(screen.getByRole("button", { name: /authorize & buy/i }));

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: /retry purchase/i }),
      ).toBeInTheDocument();
    });

    await user.click(screen.getByRole("button", { name: /retry purchase/i }));

    await waitFor(() => {
      expect(screen.getByText(/authorizing payment/i)).toBeInTheDocument();
    });

    expect(crateCreates).toBe(1);
    expect(joinKeys).toHaveLength(2);
    expect(joinKeys[0]).toBe(joinKeys[1]);
    expect(screen.queryByText(/payment captured/i)).not.toBeInTheDocument();
    expect(screen.queryByRole("link", { name: /^my licenses$/i })).not.toBeInTheDocument();
  });

  it("renders UNKNOWN payment outcome honestly on order detail", async () => {
    const user = userEvent.setup();

    server.use(
      http.get("/api/v1/checkout/orders/:orderId", ({ params }) => {
        return HttpResponse.json({
          ...MOCK_ORDERS[0],
          id: String(params.orderId),
          final_amount: null,
          payment_state: "UNKNOWN",
        });
      }),
    );

    renderApp(["/orders/ord_unknown_1"]);
    await signIn(user);

    await waitFor(() => {
      expect(
        screen.getByText(/outcome unknown — reconciling/i),
      ).toBeInTheDocument();
    });
    expect(screen.getByText(/pending settlement/i)).toBeInTheDocument();
    expect(
      screen.queryByRole("link", { name: /view issued license key/i }),
    ).not.toBeInTheDocument();
  });

  it("masks license keys by default, reveals, copies, and verifies", async () => {
    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    renderApp(["/licenses"]);
    await signIn(user);

    await waitFor(() => {
      expect(screen.getByText("FORGE-••••-••••-1Q8R")).toBeInTheDocument();
    });
    expect(
      screen.queryByText("FORGE-9X2K-7M4P-1Q8R"),
    ).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /reveal/i }));
    expect(screen.getByText("FORGE-9X2K-7M4P-1Q8R")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /copy/i }));
    expect(writeText).toHaveBeenCalledWith("FORGE-9X2K-7M4P-1Q8R");

    await user.click(screen.getByRole("link", { name: /verify →/i }));
    await waitFor(() => {
      expect(screen.getByText(/valid issued license/i)).toBeInTheDocument();
    });
  });
});
