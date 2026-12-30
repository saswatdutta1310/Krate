import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { describe, expect, it } from "vitest";
import { AppShell } from "@/components/layout/app-shell";
import { AuthProvider } from "@/lib/auth";
import { DemoProvider } from "@/lib/demo";
import { ThemeProvider } from "@/lib/theme";
import { CrateDetailPage } from "@/pages/crate-detail-page";
import { CratesPage } from "@/pages/crates-page";

function renderDemoApp(initialEntries: string[]) {
  return render(
    <ThemeProvider>
      <AuthProvider>
        <DemoProvider>
          <MemoryRouter initialEntries={initialEntries}>
            <Routes>
              <Route element={<AppShell />}>
                <Route index element={<CratesPage />} />
                <Route path="c/:code" element={<CrateDetailPage />} />
              </Route>
            </Routes>
          </MemoryRouter>
        </DemoProvider>
      </AuthProvider>
    </ThemeProvider>,
  );
}

describe("demo entry, persona switcher, x-ray drawer, and break-it failure lab", () => {
  it("explains the price promise in one sentence and launches the seeded demo crate", async () => {
    const user = userEvent.setup();
    renderDemoApp(["/"]);

    expect(
      screen.getByText(
        /you never pay more than the price shown when you join, and the final price may roll down as more seats authorize\./i,
      ),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /try the demo/i }));

    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: /forge profiler pro/i }),
      ).toBeInTheDocument();
    });
    expect(screen.getByText("7K4M9P")).toBeInTheDocument();
  });

  it("switches personas (Buyer, Teammate, Vendor) and inspects holds, idempotency, and ledger in X-Ray", async () => {
    const user = userEvent.setup();
    renderDemoApp(["/c/7K4M9P"]);

    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: /forge profiler pro/i }),
      ).toBeInTheDocument();
    });

    // Switch to Teammate and join the crate
    await user.click(screen.getByRole("button", { name: /^teammate$/i }));
    await waitFor(() => {
      expect(screen.getByText("Alex Rivera")).toBeInTheDocument();
    });

    await user.click(
      screen.getByRole("button", { name: /join crate & authorize hold/i }),
    );
    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: /leave crate & void hold/i }),
      ).toBeInTheDocument();
    });

    // Switch to Vendor so inventory ledger is accessible
    await user.click(screen.getByRole("button", { name: /^vendor$/i }));
    await waitFor(() => {
      expect(screen.getByText("ForgeWorks Ops")).toBeInTheDocument();
    });

    // Open X-Ray drawer
    await user.click(screen.getByRole("button", { name: /x-ray/i }));

    const dialog = await screen.findByRole("dialog", {
      name: /x-ray timeline drawer/i,
    });
    expect(dialog).toBeInTheDocument();

    // Holds & payment states
    await waitFor(() => {
      expect(screen.getAllByText("AUTHORIZED").length).toBeGreaterThan(0);
    });

    // Idempotency outcomes from the Teammate join
    expect(screen.getByText(/POST \/api\/v1\/crates\//i)).toBeInTheDocument();

    // Inventory ledger events
    await waitFor(() => {
      expect(screen.getByText("VENDOR_UPLOAD")).toBeInTheDocument();
    });
    expect(screen.getByText("SEAT_RESERVED")).toBeInTheDocument();
  });

  it("runs Break It scenarios showing what should happen and highlighting what did happen", async () => {
    const user = userEvent.setup();
    renderDemoApp(["/c/7K4M9P"]);

    // Authenticate as Buyer via persona switcher
    await user.click(screen.getByRole("button", { name: /^buyer$/i }));
    await waitFor(() => {
      expect(screen.getByText("Maya Lin")).toBeInTheDocument();
    });

    await user.click(screen.getByRole("button", { name: /x-ray/i }));
    await screen.findByRole("dialog", { name: /x-ray timeline drawer/i });

    await user.click(screen.getByRole("button", { name: /^break it$/i }));

    // Verify expectation copy is visible before running
    expect(
      screen.getByText(/reusing an idempotency-key with a different payload is rejected with 422/i),
    ).toBeInTheDocument();

    // 1. Run Idempotency-Key body mismatch -> 422
    await user.click(screen.getByRole("button", { name: /run mismatch/i }));
    await waitFor(() => {
      expect(screen.getByText(/HTTP 422 IDEMPOTENCY_CONFLICT/i)).toBeInTheDocument();
    });

    // 2. Run Duplicate Idempotency-Key replay -> 201 -> 201
    await user.click(screen.getByRole("button", { name: /run replay/i }));
    await waitFor(() => {
      expect(screen.getByText("201 -> 201")).toBeInTheDocument();
    });

    // 3. Run Join full / closed crate -> 409 CRATE_NOT_OPEN / CRATE_FULL
    await user.click(screen.getByRole("button", { name: /run conflict/i }));
    await waitFor(() => {
      expect(
        screen.getByText(/HTTP 409 CRATE_(NOT_OPEN|FULL)/i),
      ).toBeInTheDocument();
    });

    // 4. Run Stale optimistic lock version -> 409 STALE_VERSION
    await user.click(screen.getByRole("button", { name: /run stale write/i }));
    await waitFor(() => {
      expect(screen.getByText(/HTTP 409 STALE_VERSION/i)).toBeInTheDocument();
    });
  });
});
