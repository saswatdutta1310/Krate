import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { http, HttpResponse } from "msw";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { describe, expect, it } from "vitest";
import { ProtectedRoute } from "@/components/auth/protected-route";
import { AppShell } from "@/components/layout/app-shell";
import { AuthProvider } from "@/lib/auth";
import { ThemeProvider } from "@/lib/theme";
import { MOCK_PRODUCTS } from "@/mocks/handlers";
import { server } from "@/mocks/server";
import { CatalogPage } from "@/pages/catalog-page";
import { LoginPage } from "@/pages/login-page";
import { ProductPage } from "@/pages/product-page";
import { VendorConsolePage } from "@/pages/vendor-console-page";
import { VendorStorefrontPage } from "@/pages/vendor-storefront-page";

function renderApp(initialEntries: string[]) {
  return render(
    <ThemeProvider>
      <AuthProvider>
        <MemoryRouter initialEntries={initialEntries}>
          <Routes>
            <Route element={<AppShell />}>
              <Route path="catalog" element={<CatalogPage />} />
              <Route path="products/:productId" element={<ProductPage />} />
              <Route path="vendors/:vendorId" element={<VendorStorefrontPage />} />
              <Route path="login" element={<LoginPage />} />
              <Route element={<ProtectedRoute />}>
                <Route path="vendor" element={<VendorConsolePage />} />
              </Route>
            </Route>
          </Routes>
        </MemoryRouter>
      </AuthProvider>
    </ThemeProvider>,
  );
}

async function signInAsVendor(user: ReturnType<typeof userEvent.setup>) {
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

describe("catalog, price ladder, and vendor console", () => {
  it("shows 3, 5, and 10 seat prices on the product page ladder", async () => {
    renderApp(["/products/prd_01JX8100000000000000000001"]);

    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: /forge profiler pro/i }),
      ).toBeInTheDocument();
    });

    expect(screen.getByText(/at 3 seats/i)).toBeInTheDocument();
    expect(screen.getByText(/at 5 seats/i)).toBeInTheDocument();
    expect(screen.getByText(/at 10 seats/i)).toBeInTheDocument();
    expect(screen.getAllByText("$49.00").length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText("$39.00").length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText("$29.00").length).toBeGreaterThanOrEqual(1);
  });

  it("supports cursor pagination on catalog", async () => {
    const user = userEvent.setup();

    server.use(
      http.get("/api/v1/catalog/products", ({ request }) => {
        const url = new URL(request.url);
        const cursor = url.searchParams.get("cursor");
        const published = MOCK_PRODUCTS.filter((p) => p.state === "published");
        if (!cursor) {
          return HttpResponse.json({
            items: [published[0]],
            page: { next_cursor: published[0]?.id ?? null, has_more: true },
          });
        }
        return HttpResponse.json({
          items: [published[1]],
          page: { next_cursor: null, has_more: false },
        });
      }),
    );

    renderApp(["/catalog"]);

    await waitFor(() => {
      expect(screen.getByText("Forge Profiler Pro")).toBeInTheDocument();
    });
    expect(
      screen.queryByText("VectorGrid Icon & Diagram Kit"),
    ).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /load more/i }));

    await waitFor(() => {
      expect(
        screen.getByText("VectorGrid Icon & Diagram Kit"),
      ).toBeInTheDocument();
    });
  });

  it("validates tier min_qty and descending unit prices inline", async () => {
    const user = userEvent.setup();
    renderApp(["/vendor"]);
    await signInAsVendor(user);

    await waitFor(() => {
      expect(screen.getByText("Forge Trace Studio")).toBeInTheDocument();
    });

    const tier2Price = screen.getByLabelText(/unit price \(usd\)/i, {
      selector: "#tier-price-1",
    });
    await user.clear(tier2Price);
    await user.type(tier2Price, "60.00");

    expect(
      screen.getByText(/unit price must decrease as seat count increases/i),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /save draft price version/i }),
    ).toBeDisabled();

    const tier2Qty = screen.getByLabelText(/min seats/i, {
      selector: "#tier-qty-1",
    });
    await user.clear(tier2Qty);
    await user.type(tier2Qty, "1");

    expect(
      screen.getByText(/minimum seats must exceed the previous tier/i),
    ).toBeInTheDocument();

    await user.clear(tier2Qty);
    await user.type(tier2Qty, "6");
    await user.clear(tier2Price);
    await user.type(tier2Price, "35.00");

    const saveTiersBtn = screen.getByRole("button", {
      name: /save draft price version/i,
    });
    expect(saveTiersBtn).toBeEnabled();
    await user.click(saveTiersBtn);

    await waitFor(() => {
      expect(
        screen.getByText(/saved draft price version/i),
      ).toBeInTheDocument();
    });
  });

  it("opens stale-version conflict dialog on 409 and preserves vendor edits", async () => {
    const user = userEvent.setup();
    let serverVersion = 2;

    server.use(
      http.patch("/api/v1/vendor/products/:productId", async ({ request, params }) => {
        const ifMatch = request.headers.get("If-Match");
        if (ifMatch !== `v${serverVersion}`) {
          return HttpResponse.json(
            {
              type: "https://stackcrate.dev/problems/conflict",
              title: "Conflict",
              status: 409,
              detail: `Product was updated to v${serverVersion} elsewhere.`,
              code: "STALE_VERSION",
            },
            { status: 409 },
          );
        }
        const body = (await request.json()) as { name?: string; summary?: string };
        serverVersion += 1;
        return HttpResponse.json({
          ...MOCK_PRODUCTS[0],
          id: String(params.productId),
          name: body.name ?? MOCK_PRODUCTS[0]?.name,
          summary: body.summary ?? MOCK_PRODUCTS[0]?.summary,
          version: serverVersion,
        });
      }),
      http.get("/api/v1/vendor/products", () => {
        return HttpResponse.json({
          items: [
            {
              ...MOCK_PRODUCTS[0],
              version: serverVersion,
            },
          ],
          page: { next_cursor: null, has_more: false },
        });
      }),
    );

    renderApp(["/vendor"]);
    await signInAsVendor(user);

    await waitFor(() => {
      expect(screen.getByLabelText(/product name/i)).toHaveValue(
        "Forge Profiler Pro",
      );
    });

    // Simulate another tab advancing the server version from v2 -> v3
    serverVersion = 3;

    const nameInput = screen.getByLabelText(/product name/i);
    await user.clear(nameInput);
    await user.type(nameInput, "Forge Profiler Edited");
    await user.click(screen.getByRole("button", { name: /^save product$/i }));

    await waitFor(() => {
      expect(screen.getByRole("dialog")).toBeInTheDocument();
    });
    expect(
      screen.getByText(/stale version conflict \(loaded v2\)/i),
    ).toBeInTheDocument();

    await user.click(
      screen.getByRole("button", {
        name: /keep my edits & reload latest version/i,
      }),
    );

    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });

    // Vendor's unsaved edit is preserved and version is now v3
    expect(screen.getByLabelText(/product name/i)).toHaveValue(
      "Forge Profiler Edited",
    );
    expect(screen.getByText(/product metadata · v3/i)).toBeInTheDocument();

    // Saving again succeeds against v3
    await user.click(screen.getByRole("button", { name: /^save product$/i }));
    await waitFor(() => {
      expect(
        screen.getByText(/saved product metadata \(v4\)/i),
      ).toBeInTheDocument();
    });
  });

  it("uploads license keys with Idempotency-Key and publishes draft product", async () => {
    const user = userEvent.setup();
    renderApp(["/vendor"]);
    await signInAsVendor(user);

    await waitFor(() => {
      expect(screen.getByText("Forge Trace Studio")).toBeInTheDocument();
    });

    await user.click(screen.getByText("Forge Trace Studio"));

    const keysBox = screen.getByLabelText(/upload license keys/i);
    await user.type(keysBox, "FORGE-1111-2222\nFORGE-3333-4444");
    await user.click(screen.getByRole("button", { name: /upload keys/i }));

    await waitFor(() => {
      expect(screen.getByText(/added 2 keys/i)).toBeInTheDocument();
    });

    await user.click(screen.getByRole("button", { name: /publish product/i }));
    await waitFor(() => {
      expect(screen.getByText(/published forge trace studio/i)).toBeInTheDocument();
    });
  });
});
