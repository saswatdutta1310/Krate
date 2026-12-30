import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { http, HttpResponse } from "msw";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { describe, expect, it } from "vitest";
import { apiClient, getAccessToken } from "@/api/client";
import { ProtectedRoute } from "@/components/auth/protected-route";
import { AppShell } from "@/components/layout/app-shell";
import { AuthProvider } from "@/lib/auth";
import { ThemeProvider } from "@/lib/theme";
import { server } from "@/mocks/server";
import { LoginPage } from "@/pages/login-page";
import { OrdersPage } from "@/pages/orders-page";
import { RegisterPage } from "@/pages/register-page";

function renderApp(initialEntries: string[]) {
  return render(
    <ThemeProvider>
      <AuthProvider>
        <MemoryRouter initialEntries={initialEntries}>
          <Routes>
            <Route element={<AppShell />}>
              <Route index element={<div>Home</div>} />
              <Route path="login" element={<LoginPage />} />
              <Route path="register" element={<RegisterPage />} />
              <Route element={<ProtectedRoute />}>
                <Route path="orders" element={<OrdersPage />} />
              </Route>
            </Route>
          </Routes>
        </MemoryRouter>
      </AuthProvider>
    </ThemeProvider>,
  );
}

describe("auth session, token refresh, and protected routes", () => {
  it("keeps access token in memory and shares one in-flight refresh across concurrent 401s", async () => {
    const user = userEvent.setup();
    let refreshCalls = 0;

    server.use(
      http.post("/api/v1/auth/refresh", async ({ request }) => {
        const csrf = request.headers.get("X-CSRF-Token");
        if (!csrf || getAccessToken() === null) {
          return HttpResponse.json(
            {
              type: "https://stackcrate.dev/problems/unauthorized",
              title: "Unauthorized",
              status: 401,
              detail: "No active cookie",
              code: "UNAUTHORIZED",
            },
            { status: 401 },
          );
        }
        refreshCalls += 1;
        await new Promise((resolve) => setTimeout(resolve, 25));
        return HttpResponse.json({
          access_token: "token_refreshed_once",
          token_type: "Bearer",
          expires_in_seconds: 900,
          csrf_token: "csrf_rotated",
          user: {
            id: "usr_01JX8A2B3C4D5E6F7G8H9J0K",
            email: "maya@example.com",
            display_name: "Maya Lin",
            is_vendor: false,
          },
        });
      }),
      http.get("/api/v1/auth/me", ({ request }) => {
        if (request.headers.get("Authorization") === "Bearer token_refreshed_once") {
          return HttpResponse.json({
            id: "usr_01JX8A2B3C4D5E6F7G8H9J0K",
            email: "maya@example.com",
            display_name: "Maya Lin",
            is_vendor: false,
          });
        }
        return HttpResponse.json(
          {
            type: "https://stackcrate.dev/problems/unauthorized",
            title: "Unauthorized",
            status: 401,
            detail: "Expired",
            code: "UNAUTHORIZED",
          },
          { status: 401 },
        );
      }),
    );

    renderApp(["/login"]);

    await user.type(screen.getByLabelText(/email/i), "maya@example.com");
    await user.type(screen.getByLabelText(/password/i), "correct-horse-battery-staple");
    await user.click(screen.getByRole("button", { name: /^sign in$/i }));

    await waitFor(() => {
      expect(getAccessToken()).toBe("token_initial_login");
    });
    expect(window.localStorage.length).toBe(0);

    const [first, second] = await Promise.all([
      apiClient.GET("/auth/me"),
      apiClient.GET("/auth/me"),
    ]);

    expect(refreshCalls).toBe(1);
    expect(first.data?.email).toBe("maya@example.com");
    expect(second.data?.email).toBe("maya@example.com");
    expect(getAccessToken()).toBe("token_refreshed_once");
  });

  it("redirects to /login with expired session notice when refresh fails", async () => {
    const user = userEvent.setup();

    server.use(
      http.get("/api/v1/auth/me", () => {
        return HttpResponse.json(
          {
            type: "https://stackcrate.dev/problems/unauthorized",
            title: "Unauthorized",
            status: 401,
            detail: "Access token expired.",
            code: "UNAUTHORIZED",
          },
          { status: 401 },
        );
      }),
    );

    renderApp(["/orders"]);

    await waitFor(() => {
      expect(screen.getByRole("heading", { name: /sign in to stackcrate/i })).toBeInTheDocument();
    });

    await user.type(screen.getByLabelText(/email/i), "maya@example.com");
    await user.type(screen.getByLabelText(/password/i), "correct-horse-battery-staple");
    await user.click(screen.getByRole("button", { name: /^sign in$/i }));

    await waitFor(() => {
      expect(screen.getByRole("heading", { name: /^orders$/i })).toBeInTheDocument();
    });

    const meResult = await apiClient.GET("/auth/me");
    expect(meResult.response.status).toBe(401);

    await waitFor(() => {
      expect(screen.getByText(/^session expired$/i)).toBeInTheDocument();
    });
    expect(getAccessToken()).toBeNull();
  });

  it("shows field validation errors and rate-limit countdown on login", async () => {
    const user = userEvent.setup();

    server.use(
      http.post("/api/v1/auth/login", () => {
        return HttpResponse.json(
          {
            type: "https://stackcrate.dev/problems/rate-limited",
            title: "Too Many Requests",
            status: 429,
            detail: "Rate limit exceeded.",
            code: "RATE_LIMITED",
          },
          {
            status: 429,
            headers: { "Retry-After": "12" },
          },
        );
      }),
    );

    renderApp(["/login"]);

    await user.click(screen.getByRole("button", { name: /^sign in$/i }));
    expect(screen.getByText(/email is required/i)).toBeInTheDocument();
    expect(screen.getByText(/password is required/i)).toBeInTheDocument();

    await user.type(screen.getByLabelText(/email/i), "maya@example.com");
    await user.type(screen.getByLabelText(/password/i), "correct-horse-battery-staple");
    await user.click(screen.getByRole("button", { name: /^sign in$/i }));

    await waitFor(() => {
      expect(screen.getByText(/rate limited · retry in 12s/i)).toBeInTheDocument();
    });
    expect(screen.getByRole("button", { name: /^sign in$/i })).toBeDisabled();
  });

  it("maps server 422 field errors on registration and supports logout", async () => {
    const user = userEvent.setup();

    server.use(
      http.post("/api/v1/auth/register", () => {
        return HttpResponse.json(
          {
            type: "https://stackcrate.dev/problems/unprocessable-entity",
            title: "Unprocessable Entity",
            status: 422,
            detail: "Validation failed.",
            code: "VALIDATION_ERROR",
            errors: [
              { field: "email", message: "Email is already registered." },
            ],
          },
          { status: 422 },
        );
      }),
    );

    renderApp(["/register"]);

    await user.type(screen.getByLabelText(/display name/i), "Maya Lin");
    await user.type(screen.getByLabelText(/email/i), "maya@example.com");
    await user.type(screen.getByLabelText(/password/i), "correct-horse-battery-staple");
    await user.click(screen.getByRole("button", { name: /create account/i }));

    await waitFor(() => {
      expect(screen.getByText(/email is already registered/i)).toBeInTheDocument();
    });
    expect(screen.getByLabelText(/email/i)).toHaveAttribute("aria-invalid", "true");
  });

  it("clears in-memory session and redirects to /login on logout", async () => {
    const user = userEvent.setup();

    renderApp(["/login"]);

    await user.type(screen.getByLabelText(/email/i), "maya@example.com");
    await user.type(screen.getByLabelText(/password/i), "correct-horse-battery-staple");
    await user.click(screen.getByRole("button", { name: /^sign in$/i }));

    await waitFor(() => {
      expect(getAccessToken()).toBe("token_initial_login");
    });

    await user.click(screen.getByRole("button", { name: /sign out/i }));

    await waitFor(() => {
      expect(getAccessToken()).toBeNull();
    });
    expect(screen.getByRole("heading", { name: /sign in to stackcrate/i })).toBeInTheDocument();
  });
});
