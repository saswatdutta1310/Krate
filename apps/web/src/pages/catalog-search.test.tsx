import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { http, HttpResponse } from "msw";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { describe, expect, it } from "vitest";
import { AppShell } from "@/components/layout/app-shell";
import { AuthProvider } from "@/lib/auth";
import { ThemeProvider } from "@/lib/theme";
import { MOCK_PRODUCTS } from "@/mocks/handlers";
import { server } from "@/mocks/server";
import { CatalogPage } from "@/pages/catalog-page";

function LocationDisplay() {
  const location = useLocation();
  return <div data-testid="location-search">{location.search}</div>;
}

function renderCatalog(initialEntry = "/catalog") {
  return render(
    <ThemeProvider>
      <AuthProvider>
        <MemoryRouter initialEntries={[initialEntry]}>
          <Routes>
            <Route element={<AppShell />}>
              <Route
                path="catalog"
                element={
                  <>
                    <CatalogPage />
                    <LocationDisplay />
                  </>
                }
              />
            </Route>
          </Routes>
        </MemoryRouter>
      </AuthProvider>
    </ThemeProvider>,
  );
}

describe("catalog search, facets, keyboard shortcut, and empty states", () => {
  it("cancels or ignores stale slow responses when a newer search finishes first", async () => {
    const user = userEvent.setup();

    server.use(
      http.get("/api/v1/search", async ({ request }) => {
        const url = new URL(request.url);
        const q = url.searchParams.get("q");
        if (q === "old") {
          await new Promise((resolve) => setTimeout(resolve, 180));
          return HttpResponse.json({
            items: [MOCK_PRODUCTS[0]],
            page: { next_cursor: null, has_more: false },
          });
        }
        return HttpResponse.json({
          items: [MOCK_PRODUCTS[2]],
          page: { next_cursor: null, has_more: false },
        });
      }),
    );

    renderCatalog("/catalog?q=old");

    const searchBox = screen.getByRole("searchbox", {
      name: /search products/i,
    });
    await user.clear(searchBox);
    await user.type(searchBox, "vector");
    await user.click(screen.getByRole("button", { name: /^search$/i }));

    await waitFor(() => {
      expect(
        screen.getByText("VectorGrid Icon & Diagram Kit"),
      ).toBeInTheDocument();
    });

    // Wait past the slow "old" response window to ensure it does not overwrite.
    await new Promise((resolve) => setTimeout(resolve, 220));
    expect(screen.queryByText("Forge Profiler Pro")).not.toBeInTheDocument();
    expect(
      screen.getByText("VectorGrid Icon & Diagram Kit"),
    ).toBeInTheDocument();
  });

  it("focuses the search input when pressing / and stores facets in URL", async () => {
    const user = userEvent.setup();
    renderCatalog("/catalog");

    await waitFor(() => {
      expect(screen.getByText("Forge Profiler Pro")).toBeInTheDocument();
    });

    const searchBox = screen.getByRole("searchbox", {
      name: /search products/i,
    });
    expect(searchBox).not.toHaveFocus();

    await user.keyboard("/");
    expect(searchBox).toHaveFocus();

    await user.click(screen.getByRole("button", { name: "cli-tools" }));
    expect(screen.getByTestId("location-search")).toHaveTextContent(
      "?category=cli-tools",
    );

    await user.click(screen.getByRole("button", { name: "ForgeWorks" }));
    expect(screen.getByTestId("location-search")).toHaveTextContent(
      "vendor_id=vnd_01JX7Z1A2B3C4D5E6F7G8H9J",
    );
  });

  it("offers to remove active filters on empty results and restores catalog", async () => {
    const user = userEvent.setup();
    renderCatalog("/catalog?q=nonexistent&category=cli-tools");

    await waitFor(() => {
      expect(screen.getByText(/no matching products/i)).toBeInTheDocument();
    });

    expect(
      screen.getByRole("button", { name: /clear search/i }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /remove category: cli-tools/i }),
    ).toBeInTheDocument();

    const resetButtons = screen.getAllByRole("button", {
      name: /reset all filters/i,
    });
    expect(resetButtons.length).toBeGreaterThanOrEqual(1);
    const resetBtn = resetButtons[0];
    if (resetBtn) {
      await user.click(resetBtn);
    }

    await waitFor(() => {
      expect(screen.getByText("Forge Profiler Pro")).toBeInTheDocument();
    });
    expect(screen.getByTestId("location-search")).toHaveTextContent("");
  });
});
