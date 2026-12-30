import { http, HttpResponse } from "msw";
import type {
  AuthTokenResponse,
  CsrfResponse,
  LoginRequest,
  ProblemDetails,
  RegisterRequest,
  UserProfile,
} from "@/api/client";

const DEFAULT_USER: UserProfile = {
  id: "usr_01JX8A2B3C4D5E6F7G8H9J0K",
  email: "maya@example.com",
  display_name: "Maya Lin",
  is_vendor: false,
};

function makeAuthResponse(
  accessToken: string,
  csrfToken = "csrf_mock_token",
  user: UserProfile = DEFAULT_USER,
): AuthTokenResponse {
  return {
    access_token: accessToken,
    token_type: "Bearer",
    expires_in_seconds: 900,
    csrf_token: csrfToken,
    user,
  };
}

function problem(
  status: number,
  code: string,
  detail: string,
  errors?: Array<{ field: string; message: string }>,
): ProblemDetails {
  return {
    type: `https://stackcrate.dev/problems/${code.toLowerCase().replaceAll("_", "-")}`,
    title: code,
    status,
    detail,
    code,
    ...(errors ? { errors } : {}),
  };
}

export const handlers = [
  http.get("/api/v1/auth/csrf", () => {
    const body: CsrfResponse = { csrf_token: "csrf_mock_token" };
    return HttpResponse.json(body, { status: 200 });
  }),

  http.post("/api/v1/auth/login", async ({ request }) => {
    const body = (await request.json()) as LoginRequest;
    if (body.password === "wrong-password") {
      return HttpResponse.json(
        problem(401, "UNAUTHORIZED", "Invalid email or password."),
        { status: 401 },
      );
    }
    return HttpResponse.json(
      makeAuthResponse("token_initial_login", "csrf_mock_token", {
        ...DEFAULT_USER,
        email: body.email,
      }),
      { status: 200 },
    );
  }),

  http.post("/api/v1/auth/register", async ({ request }) => {
    const body = (await request.json()) as RegisterRequest;
    if (body.password.length < 12) {
      return HttpResponse.json(
        problem(422, "VALIDATION_ERROR", "Validation failed.", [
          { field: "password", message: "Password must be at least 12 characters." },
        ]),
        { status: 422 },
      );
    }
    return HttpResponse.json(
      makeAuthResponse("token_registered", "csrf_mock_token", {
        ...DEFAULT_USER,
        email: body.email,
        display_name: body.display_name,
      }),
      { status: 201 },
    );
  }),

  http.post("/api/v1/auth/refresh", ({ request }) => {
    const csrf = request.headers.get("X-CSRF-Token");
    if (!csrf) {
      return HttpResponse.json(
        problem(403, "FORBIDDEN", "Invalid or missing CSRF token."),
        { status: 403 },
      );
    }
    return HttpResponse.json(
      problem(401, "UNAUTHORIZED", "Refresh token missing or expired."),
      { status: 401 },
    );
  }),

  http.post("/api/v1/auth/logout", () => {
    return new HttpResponse(null, { status: 204 });
  }),

  http.get("/api/v1/auth/me", ({ request }) => {
    const authHeader = request.headers.get("Authorization");
    if (!authHeader?.startsWith("Bearer ")) {
      return HttpResponse.json(
        problem(401, "UNAUTHORIZED", "Access token is missing or expired."),
        { status: 401 },
      );
    }
    return HttpResponse.json(DEFAULT_USER, { status: 200 });
  }),
];
