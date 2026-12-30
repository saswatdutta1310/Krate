import { http, HttpResponse } from "msw";
import type {
  AuthTokenResponse,
  CsrfResponse,
  LoginRequest,
  ProblemDetails,
  RegisterRequest,
  UserProfile,
} from "@/api/client";
import type { components } from "@/api/schema";

type ProductDetail = components["schemas"]["ProductDetail"];
type ProductSummary = components["schemas"]["ProductSummary"];
type ProductPage = components["schemas"]["ProductPage"];
type CreateProductRequest = components["schemas"]["CreateProductRequest"];
type UpdateProductRequest = components["schemas"]["UpdateProductRequest"];
type CreatePriceVersionRequest = components["schemas"]["CreatePriceVersionRequest"];
type UploadLicenseKeysRequest = components["schemas"]["UploadLicenseKeysRequest"];
type InventoryLedgerEntry = components["schemas"]["InventoryLedgerEntry"];
type CreateCrateRequest = components["schemas"]["CreateCrateRequest"];
type CrateDetail = components["schemas"]["CrateDetail"];
type CratePreview = components["schemas"]["CratePreview"];
type OrderSummary = components["schemas"]["OrderSummary"];
type LicenseKeySummary = components["schemas"]["LicenseKeySummary"];

const DEFAULT_USER: UserProfile = {
  id: "usr_01JX8A2B3C4D5E6F7G8H9J0K",
  email: "maya@example.com",
  display_name: "Maya Lin",
  is_vendor: true,
};

const PERSONA_USERS: Record<string, UserProfile> = {
  "maya@example.com": DEFAULT_USER,
  "alex@example.com": {
    id: "usr_01JX8A2B3C4D5E6F7G8H9J0T",
    email: "alex@example.com",
    display_name: "Alex Rivera",
    is_vendor: false,
  },
  "vendor@forgeworks.dev": {
    id: "usr_01JX8A2B3C4D5E6F7G8H9J0V",
    email: "vendor@forgeworks.dev",
    display_name: "ForgeWorks Ops",
    is_vendor: true,
  },
};

let activeMockUser: UserProfile = DEFAULT_USER;
const IDEMPOTENCY_STORE = new Map<
  string,
  { bodyHash: string; status: number; payload: unknown }
>();

export const MOCK_PRODUCTS: ProductDetail[] = [
  {
    id: "prd_01JX8100000000000000000001",
    vendor_id: "vnd_01JX7Z1A2B3C4D5E6F7G8H9J",
    vendor_name: "ForgeWorks",
    slug: "forge-profiler-pro",
    name: "Forge Profiler Pro",
    summary: "Low-overhead sampling profiler for Rust and Go binaries.",
    description:
      "Individual annual license key for Forge Profiler Pro CLI and flamegraph UI.",
    category: "cli-tools",
    state: "published",
    version: 3,
    available_keys: 42,
    active_price_version: {
      id: "pvr_01JX8100000000000000000010",
      version: 2,
      state: "published",
      published_at: "2026-12-20T10:00:00Z",
      tiers: [
        {
          id: "ptr_01JX81000000000000000101",
          min_qty: 1,
          unit_price: { amount: 4900, currency: "USD" },
        },
        {
          id: "ptr_01JX81000000000000000102",
          min_qty: 5,
          unit_price: { amount: 3900, currency: "USD" },
        },
        {
          id: "ptr_01JX81000000000000000103",
          min_qty: 10,
          unit_price: { amount: 2900, currency: "USD" },
        },
      ],
    },
  },
  {
    id: "prd_01JX8100000000000000000002",
    vendor_id: "vnd_01JX7Z1A2B3C4D5E6F7G8H9J",
    vendor_name: "ForgeWorks",
    slug: "forge-trace-studio",
    name: "Forge Trace Studio",
    summary: "Distributed trace viewer for local development.",
    description:
      "Individual license key for Forge Trace Studio desktop client.",
    category: "observability",
    state: "draft",
    version: 1,
    available_keys: 12,
    active_price_version: {
      id: "pvr_01JX8100000000000000000020",
      version: 1,
      state: "draft",
      published_at: null,
      tiers: [
        {
          id: "ptr_01JX81000000000000000201",
          min_qty: 2,
          unit_price: { amount: 3500, currency: "USD" },
        },
        {
          id: "ptr_01JX81000000000000000202",
          min_qty: 10,
          unit_price: { amount: 2500, currency: "USD" },
        },
      ],
    },
  },
  {
    id: "prd_01JX8100000000000000000003",
    vendor_id: "vnd_01JX7Z999999999999999999",
    vendor_name: "GridFoundry",
    slug: "vectorgrid-kit",
    name: "VectorGrid Icon & Diagram Kit",
    summary: "Precision 1.5px technical icons and schematic grids.",
    description:
      "Per-seat commercial license for the full SVG and Figma library.",
    category: "assets",
    state: "published",
    version: 2,
    available_keys: 25,
    active_price_version: {
      id: "pvr_01JX8100000000000000000030",
      version: 1,
      state: "published",
      published_at: "2026-12-22T14:00:00Z",
      tiers: [
        {
          id: "ptr_01JX81000000000000000301",
          min_qty: 1,
          unit_price: { amount: 6400, currency: "USD" },
        },
        {
          id: "ptr_01JX81000000000000000302",
          min_qty: 3,
          unit_price: { amount: 5200, currency: "USD" },
        },
        {
          id: "ptr_01JX81000000000000000303",
          min_qty: 8,
          unit_price: { amount: 4100, currency: "USD" },
        },
      ],
    },
  },
];

function toSummary(detail: ProductDetail): ProductSummary {
  return {
    id: detail.id,
    vendor_id: detail.vendor_id,
    vendor_name: detail.vendor_name,
    slug: detail.slug,
    name: detail.name,
    summary: detail.summary,
    category: detail.category,
    state: detail.state,
    version: detail.version,
    active_price_version: detail.active_price_version,
  };
}

function paginate<T extends { id: string }>(
  all: T[],
  cursor: string | null,
  limit: number,
): { items: T[]; page: { next_cursor: string | null; has_more: boolean } } {
  const startIdx = cursor
    ? Math.max(0, all.findIndex((item) => item.id === cursor) + 1)
    : 0;
  const slice = all.slice(startIdx, startIdx + limit);
  const hasMore = startIdx + limit < all.length;
  const last = slice[slice.length - 1];
  return {
    items: slice,
    page: {
      next_cursor: hasMore && last ? last.id : null,
      has_more: hasMore,
    },
  };
}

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

const LEDGER_ENTRIES: Record<string, InventoryLedgerEntry[]> = {
  prd_01JX8100000000000000000001: [
    {
      id: "led_01JX8200000000000000000010",
      product_id: "prd_01JX8100000000000000000001",
      delta: 45,
      reason: "VENDOR_UPLOAD",
      reference_id: "idem_seed_forge_01",
      created_at: "2026-12-30T08:40:00Z",
    },
    {
      id: "led_01JX8200000000000000000011",
      product_id: "prd_01JX8100000000000000000001",
      delta: -3,
      reason: "SEAT_RESERVED",
      reference_id: "crt_01JX8300000000000000000001",
      created_at: "2026-12-30T08:52:00Z",
    },
  ],
  prd_01JX8100000000000000000002: [
    {
      id: "led_01JX8200000000000000000001",
      product_id: "prd_01JX8100000000000000000002",
      delta: 12,
      reason: "VENDOR_UPLOAD",
      reference_id: "idem_seed_01",
      created_at: "2026-12-30T08:51:00Z",
    },
  ],
};

export const MOCK_ORDERS: OrderSummary[] = [
  {
    id: "ord_01JX8600000000000000000001",
    crate_id: "crt_01JX8300000000000000000001",
    seat_id: "set_01JX8400000000000000000001",
    user_id: DEFAULT_USER.id,
    product_name: "Forge Profiler Pro",
    authorized_amount: { amount: 4900, currency: "USD" },
    final_amount: { amount: 2900, currency: "USD" },
    payment_state: "CAPTURED",
    created_at: "2026-12-30T08:52:00Z",
  },
];

export const MOCK_LICENSES: LicenseKeySummary[] = [
  {
    id: "key_01JX8800000000000000000001",
    order_id: "ord_01JX8600000000000000000001",
    product_id: "prd_01JX8100000000000000000001",
    product_name: "Forge Profiler Pro",
    key_value: "FORGE-9X2K-7M4P-1Q8R",
    issued_at: "2026-12-30T09:01:00Z",
  },
];

export const MOCK_CRATES: CrateDetail[] = [
  {
    id: "crt_01JX8300000000000000000001",
    code: "7K4M9P",
    product_id: "prd_01JX8100000000000000000001",
    product_name: "Forge Profiler Pro",
    price_version_id: "pvr_01JX8100000000000000000010",
    host_id: DEFAULT_USER.id,
    min_seats: 5,
    max_seats: 15,
    authorized_seats: 3,
    current_unit_price: { amount: 3900, currency: "USD" },
    promised_max_unit_price: { amount: 3900, currency: "USD" },
    state: "OPEN",
    version: 4,
    expires_at: new Date(Date.now() + 14 * 3600 * 1000).toISOString(),
    created_at: new Date(Date.now() - 2 * 3600 * 1000).toISOString(),
    tiers: MOCK_PRODUCTS[0]?.active_price_version?.tiers ?? [],
    seats: [
      {
        id: "set_01JX8400000000000000000001",
        crate_id: "crt_01JX8300000000000000000001",
        user_id: "usr_peer_001",
        payment_id: "pay_01JX8500000000000000000001",
        payment_state: "AUTHORIZED",
        authorized_amount: { amount: 3900, currency: "USD" },
        captured_amount: null,
        joined_at: new Date(Date.now() - 90 * 60 * 1000).toISOString(),
      },
      {
        id: "set_01JX8400000000000000000002",
        crate_id: "crt_01JX8300000000000000000001",
        user_id: "usr_peer_002",
        payment_id: "pay_01JX8500000000000000000002",
        payment_state: "AUTHORIZED",
        authorized_amount: { amount: 3900, currency: "USD" },
        captured_amount: null,
        joined_at: new Date(Date.now() - 60 * 60 * 1000).toISOString(),
      },
      {
        id: "set_01JX8400000000000000000003",
        crate_id: "crt_01JX8300000000000000000001",
        user_id: "usr_peer_003",
        payment_id: "pay_01JX8500000000000000000003",
        payment_state: "AUTHORIZED",
        authorized_amount: { amount: 3900, currency: "USD" },
        captured_amount: null,
        joined_at: new Date(Date.now() - 30 * 60 * 1000).toISOString(),
      },
    ],
  },
];

function toCratePreview(crate: CrateDetail): CratePreview {
  const product = MOCK_PRODUCTS.find((p) => p.id === crate.product_id);
  return {
    id: crate.id,
    code: crate.code,
    product_id: crate.product_id,
    product_name: crate.product_name,
    vendor_name: product?.vendor_name ?? "StackCrate Vendor",
    min_seats: crate.min_seats,
    max_seats: crate.max_seats,
    authorized_seats: crate.authorized_seats,
    current_unit_price: crate.current_unit_price,
    promised_max_unit_price: crate.promised_max_unit_price,
    state: crate.state,
    version: crate.version,
    expires_at: crate.expires_at,
    tiers: crate.tiers,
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
    const matched = PERSONA_USERS[body.email.toLowerCase()];
    const user: UserProfile = matched ?? {
      ...DEFAULT_USER,
      email: body.email,
    };
    activeMockUser = user;
    return HttpResponse.json(
      makeAuthResponse("token_initial_login", "csrf_mock_token", user),
      { status: 200 },
    );
  }),

  http.post("/api/v1/auth/register", async ({ request }) => {
    const body = (await request.json()) as RegisterRequest;
    if (body.password.length < 12) {
      return HttpResponse.json(
        problem(422, "VALIDATION_ERROR", "Validation failed.", [
          {
            field: "password",
            message: "Password must be at least 12 characters.",
          },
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

  http.get("/api/v1/catalog/products", ({ request }) => {
    const url = new URL(request.url);
    const category = url.searchParams.get("category");
    const vendorId = url.searchParams.get("vendor_id");
    const cursor = url.searchParams.get("cursor");
    const limit = Number.parseInt(url.searchParams.get("limit") ?? "20", 10);

    const filtered = MOCK_PRODUCTS.filter((p) => p.state === "published")
      .filter((p) => (!category ? true : p.category === category))
      .filter((p) => (!vendorId ? true : p.vendor_id === vendorId))
      .map(toSummary);

    const result: ProductPage = paginate(filtered, cursor, limit);
    return HttpResponse.json(result, { status: 200 });
  }),

  http.get("/api/v1/catalog/products/:productId", ({ params }) => {
    const product = MOCK_PRODUCTS.find(
      (p) => p.id === params.productId && p.state === "published",
    );
    if (!product) {
      return HttpResponse.json(
        problem(404, "NOT_FOUND", "Product not found."),
        { status: 404 },
      );
    }
    return HttpResponse.json(product, { status: 200 });
  }),

  http.get("/api/v1/search", ({ request }) => {
    const url = new URL(request.url);
    const q = (url.searchParams.get("q") ?? "").toLowerCase();
    const category = url.searchParams.get("category");
    const cursor = url.searchParams.get("cursor");
    const limit = Number.parseInt(url.searchParams.get("limit") ?? "20", 10);

    const filtered = MOCK_PRODUCTS.filter((p) => p.state === "published")
      .filter((p) => (!category ? true : p.category === category))
      .filter(
        (p) =>
          p.name.toLowerCase().includes(q) ||
          p.summary.toLowerCase().includes(q) ||
          p.category.toLowerCase().includes(q),
      )
      .map(toSummary);

    return HttpResponse.json(paginate(filtered, cursor, limit), { status: 200 });
  }),

  http.get("/api/v1/vendor/products", ({ request }) => {
    const url = new URL(request.url);
    const cursor = url.searchParams.get("cursor");
    const limit = Number.parseInt(url.searchParams.get("limit") ?? "20", 10);
    const owned = MOCK_PRODUCTS.filter(
      (p) => p.vendor_id === "vnd_01JX7Z1A2B3C4D5E6F7G8H9J",
    ).map(toSummary);
    return HttpResponse.json(paginate(owned, cursor, limit), { status: 200 });
  }),

  http.post("/api/v1/vendor/products", async ({ request }) => {
    const body = (await request.json()) as CreateProductRequest;
    const created: ProductDetail = {
      id: `prd_01JX81${Date.now()}`,
      vendor_id: "vnd_01JX7Z1A2B3C4D5E6F7G8H9J",
      vendor_name: "ForgeWorks",
      slug: body.slug,
      name: body.name,
      summary: body.summary,
      description: body.description,
      category: body.category,
      state: "draft",
      version: 1,
      available_keys: 0,
      active_price_version: null,
    };
    MOCK_PRODUCTS.unshift(created);
    return HttpResponse.json(created, { status: 201 });
  }),

  http.patch("/api/v1/vendor/products/:productId", async ({ params, request }) => {
    const product = MOCK_PRODUCTS.find((p) => p.id === params.productId);
    if (!product) {
      return HttpResponse.json(problem(404, "NOT_FOUND", "Product not found."), {
        status: 404,
      });
    }
    const ifMatch = request.headers.get("If-Match");
    if (ifMatch && ifMatch !== `v${product.version}`) {
      return HttpResponse.json(
        problem(
          409,
          "STALE_VERSION",
          `Product was updated to v${product.version} elsewhere.`,
        ),
        { status: 409 },
      );
    }
    const body = (await request.json()) as UpdateProductRequest;
    if (body.name !== undefined) product.name = body.name;
    if (body.summary !== undefined) product.summary = body.summary;
    if (body.description !== undefined) product.description = body.description;
    if (body.category !== undefined) product.category = body.category;
    product.version += 1;
    return HttpResponse.json(product, { status: 200 });
  }),

  http.post(
    "/api/v1/vendor/products/:productId/price-versions",
    async ({ params, request }) => {
      const product = MOCK_PRODUCTS.find((p) => p.id === params.productId);
      if (!product) {
        return HttpResponse.json(
          problem(404, "NOT_FOUND", "Product not found."),
          { status: 404 },
        );
      }
      const body = (await request.json()) as CreatePriceVersionRequest;
      const nextVersion = (product.active_price_version?.version ?? 0) + 1;
      const pv = {
        id: `pvr_${Date.now()}`,
        version: nextVersion,
        state: "draft" as const,
        published_at: null,
        tiers: body.tiers.map((t, idx) => ({
          id: `ptr_${Date.now()}_${idx}`,
          min_qty: t.min_qty,
          unit_price: t.unit_price,
        })),
      };
      product.active_price_version = pv;
      return HttpResponse.json(pv, { status: 201 });
    },
  ),

  http.post("/api/v1/vendor/products/:productId/publish", ({ params }) => {
    const product = MOCK_PRODUCTS.find((p) => p.id === params.productId);
    if (!product) {
      return HttpResponse.json(problem(404, "NOT_FOUND", "Product not found."), {
        status: 404,
      });
    }
    if (!product.active_price_version || product.active_price_version.tiers.length === 0) {
      return HttpResponse.json(
        problem(422, "UNPROCESSABLE_ENTITY", "Add at least one price tier before publishing."),
        { status: 422 },
      );
    }
    product.state = "published";
    product.version += 1;
    product.active_price_version = {
      ...product.active_price_version,
      state: "published",
      published_at: new Date().toISOString(),
    };
    return HttpResponse.json(product, { status: 200 });
  }),

  http.post(
    "/api/v1/vendor/products/:productId/keys",
    async ({ params, request }) => {
      const idemKey = request.headers.get("Idempotency-Key");
      if (!idemKey) {
        return HttpResponse.json(
          problem(400, "BAD_REQUEST", "Missing required Idempotency-Key header."),
          { status: 400 },
        );
      }
      const product = MOCK_PRODUCTS.find((p) => p.id === params.productId);
      if (!product) {
        return HttpResponse.json(
          problem(404, "NOT_FOUND", "Product not found."),
          { status: 404 },
        );
      }
      const body = (await request.json()) as UploadLicenseKeysRequest;
      product.available_keys += body.keys.length;
      const entries = LEDGER_ENTRIES[product.id] ?? [];
      entries.unshift({
        id: `led_${Date.now()}`,
        product_id: product.id,
        delta: body.keys.length,
        reason: "VENDOR_UPLOAD",
        reference_id: idemKey,
        created_at: new Date().toISOString(),
      });
      LEDGER_ENTRIES[product.id] = entries;
      return HttpResponse.json(
        {
          product_id: product.id,
          added_count: body.keys.length,
          available_keys: product.available_keys,
        },
        { status: 201 },
      );
    },
  ),

  http.get("/api/v1/vendor/products/:productId/inventory", ({ params }) => {
    const product = MOCK_PRODUCTS.find((p) => p.id === params.productId);
    if (!product) {
      return HttpResponse.json(problem(404, "NOT_FOUND", "Product not found."), {
        status: 404,
      });
    }
    return HttpResponse.json(
      {
        product_id: product.id,
        available_keys: product.available_keys,
        reserved_keys: 0,
        issued_keys: 0,
      },
      { status: 200 },
    );
  }),

  http.get("/api/v1/vendor/products/:productId/inventory/ledger", ({ params }) => {
    const productId = String(params.productId ?? "");
    const entries = LEDGER_ENTRIES[productId] ?? [];
    return HttpResponse.json(
      {
        items: entries,
        page: { next_cursor: null, has_more: false },
      },
      { status: 200 },
    );
  }),

  http.get("/api/v1/crates", ({ request }) => {
    const url = new URL(request.url);
    const cursor = url.searchParams.get("cursor");
    const limit = Number.parseInt(url.searchParams.get("limit") ?? "20", 10);
    const state = url.searchParams.get("state");
    const filtered = state
      ? MOCK_CRATES.filter((c) => c.state === state)
      : MOCK_CRATES;
    return HttpResponse.json(paginate(filtered, cursor, limit), { status: 200 });
  }),

  http.get("/api/v1/crates/code/:code", ({ params }) => {
    const code = String(params.code ?? "").toUpperCase();
    const crate = MOCK_CRATES.find((c) => c.code === code);
    if (!crate) {
      return HttpResponse.json(problem(404, "NOT_FOUND", "Crate not found."), {
        status: 404,
      });
    }
    return HttpResponse.json(toCratePreview(crate), {
      status: 200,
      headers: { Date: new Date().toUTCString() },
    });
  }),

  http.get("/api/v1/crates/:crateId", ({ params }) => {
    const crate = MOCK_CRATES.find((c) => c.id === params.crateId);
    if (!crate) {
      return HttpResponse.json(problem(404, "NOT_FOUND", "Crate not found."), {
        status: 404,
      });
    }
    return HttpResponse.json(crate, {
      status: 200,
      headers: { Date: new Date().toUTCString() },
    });
  }),

  http.post("/api/v1/crates", async ({ request }) => {
    const idemKey = request.headers.get("Idempotency-Key");
    if (!idemKey) {
      return HttpResponse.json(
        problem(400, "BAD_REQUEST", "Missing required Idempotency-Key header."),
        { status: 400 },
      );
    }
    const rawBody = await request.text();
    const storeKey = `POST:/crates:${activeMockUser.id}:${idemKey}`;
    const cached = IDEMPOTENCY_STORE.get(storeKey);
    if (cached) {
      if (cached.bodyHash !== rawBody) {
        return HttpResponse.json(
          problem(
            422,
            "IDEMPOTENCY_CONFLICT",
            "Idempotency-Key was already used with a different request body.",
          ),
          { status: 422 },
        );
      }
      return HttpResponse.json(cached.payload as Record<string, unknown>, {
        status: cached.status,
      });
    }
    const body = JSON.parse(rawBody) as CreateCrateRequest;
    const product = MOCK_PRODUCTS.find((p) => p.id === body.product_id);
    if (!product) {
      return HttpResponse.json(problem(404, "NOT_FOUND", "Product not found."), {
        status: 404,
      });
    }
    const tiers = product.active_price_version?.tiers ?? [];
    const sortedTiers = [...tiers].sort((a, b) => a.min_qty - b.min_qty);
    let minSeatPrice = sortedTiers[0]?.unit_price ?? { amount: 4900, currency: "USD" };
    for (const tier of sortedTiers) {
      if (tier.min_qty <= body.min_seats) {
        minSeatPrice = tier.unit_price;
      }
    }
    const created: CrateDetail = {
      id: `crt_${Date.now()}`,
      code: "7K4M9P",
      product_id: product.id,
      product_name: product.name,
      price_version_id: product.active_price_version?.id ?? "pvr_1",
      host_id: activeMockUser.id,
      min_seats: body.min_seats,
      max_seats: body.max_seats,
      authorized_seats: 0,
      current_unit_price: minSeatPrice,
      promised_max_unit_price: minSeatPrice,
      state: "OPEN",
      version: 1,
      expires_at: new Date(Date.now() + body.duration_hours * 3600 * 1000).toISOString(),
      created_at: new Date().toISOString(),
      tiers,
      seats: [],
    };
    MOCK_CRATES.unshift(created);
    IDEMPOTENCY_STORE.set(storeKey, {
      bodyHash: rawBody,
      status: 201,
      payload: created,
    });
    return HttpResponse.json(created, { status: 201 });
  }),

  http.post("/api/v1/crates/:crateId/join", ({ params, request }) => {
    const idemKey = request.headers.get("Idempotency-Key");
    if (!idemKey) {
      return HttpResponse.json(
        problem(400, "BAD_REQUEST", "Missing required Idempotency-Key header."),
        { status: 400 },
      );
    }
    const crateId = String(params.crateId ?? "crt_1");
    const target = MOCK_CRATES.find((c) => c.id === crateId);
    if (target) {
      if (target.state !== "OPEN") {
        return HttpResponse.json(
          problem(409, "CRATE_NOT_OPEN", "Crate is no longer open for joining."),
          { status: 409 },
        );
      }
      if (target.authorized_seats >= target.max_seats) {
        return HttpResponse.json(
          problem(409, "CRATE_FULL", "All seats in this crate are already filled."),
          { status: 409 },
        );
      }
      const alreadyJoined = target.seats.some(
        (s) =>
          s.user_id === activeMockUser.id &&
          (s.payment_state === "AUTHORIZED" || s.payment_state === "AUTHORIZING"),
      );
      if (alreadyJoined) {
        return HttpResponse.json(
          problem(409, "ALREADY_JOINED", "You already hold a seat in this crate."),
          { status: 409 },
        );
      }

      const orderId = `ord_${Date.now()}`;
      const paymentId = `pay_${Date.now()}`;
      const seatId = `set_${Date.now()}`;
      const newSeat = {
        id: seatId,
        crate_id: target.id,
        user_id: activeMockUser.id,
        payment_id: paymentId,
        payment_state: "AUTHORIZED" as const,
        authorized_amount: target.promised_max_unit_price,
        captured_amount: null,
        joined_at: new Date().toISOString(),
      };
      target.seats.push(newSeat);
      target.authorized_seats += 1;
      target.version += 1;
      const sortedTiers = [...target.tiers].sort((a, b) => a.min_qty - b.min_qty);
      for (const tier of sortedTiers) {
        if (tier.min_qty <= target.authorized_seats) {
          target.current_unit_price = tier.unit_price;
        }
      }
      if (target.authorized_seats >= target.max_seats) {
        target.state = "LOCKED";
      }

      MOCK_ORDERS.unshift({
        id: orderId,
        crate_id: target.id,
        seat_id: seatId,
        user_id: activeMockUser.id,
        product_name: target.product_name,
        authorized_amount: target.promised_max_unit_price,
        final_amount: null,
        payment_state: "AUTHORIZED",
        created_at: new Date().toISOString(),
      });

      return HttpResponse.json(
        {
          crate: target,
          seat: newSeat,
          order_id: orderId,
          payment_id: paymentId,
        },
        { status: 201 },
      );
    }

    const orderId = `ord_${Date.now()}`;
    const paymentId = `pay_${Date.now()}`;
    const seatId = `set_${Date.now()}`;
    const unitPrice = { amount: 4900, currency: "USD" };
    const newOrder: OrderSummary = {
      id: orderId,
      crate_id: crateId,
      seat_id: seatId,
      user_id: DEFAULT_USER.id,
      product_name: "Forge Profiler Pro",
      authorized_amount: unitPrice,
      final_amount: unitPrice,
      payment_state: "CAPTURED",
      created_at: new Date().toISOString(),
    };
    MOCK_ORDERS.unshift(newOrder);
    return HttpResponse.json(
      {
        crate: {
          id: crateId,
          code: "7K4M9P",
          product_id: "prd_01JX8100000000000000000001",
          product_name: "Forge Profiler Pro",
          price_version_id: "pvr_01JX8100000000000000000010",
          host_id: DEFAULT_USER.id,
          min_seats: 1,
          max_seats: 1,
          authorized_seats: 1,
          current_unit_price: unitPrice,
          promised_max_unit_price: unitPrice,
          state: "COMPLETED",
          version: 2,
          expires_at: new Date(Date.now() + 3600 * 1000).toISOString(),
          created_at: new Date().toISOString(),
        },
        seat: {
          id: seatId,
          crate_id: crateId,
          user_id: DEFAULT_USER.id,
          payment_id: paymentId,
          payment_state: "CAPTURED",
          authorized_amount: unitPrice,
          captured_amount: unitPrice,
          joined_at: new Date().toISOString(),
        },
        order_id: orderId,
        payment_id: paymentId,
      },
      { status: 201 },
    );
  }),

  http.delete("/api/v1/crates/:crateId/seats/me", ({ params, request }) => {
    const idemKey = request.headers.get("Idempotency-Key");
    if (!idemKey) {
      return HttpResponse.json(
        problem(400, "BAD_REQUEST", "Missing required Idempotency-Key header."),
        { status: 400 },
      );
    }
    const target = MOCK_CRATES.find((c) => c.id === params.crateId);
    if (!target) {
      return HttpResponse.json(problem(404, "NOT_FOUND", "Crate not found."), {
        status: 404,
      });
    }
    if (target.state !== "OPEN") {
      return HttpResponse.json(
        problem(409, "CRATE_NOT_OPEN", "Cannot leave a crate that is not open."),
        { status: 409 },
      );
    }
    const seatIdx = target.seats.findIndex(
      (s) =>
        s.user_id === activeMockUser.id &&
        (s.payment_state === "AUTHORIZED" || s.payment_state === "AUTHORIZING"),
    );
    if (seatIdx === -1) {
      return HttpResponse.json(
        problem(404, "NOT_FOUND", "No active seat found for user."),
        { status: 404 },
      );
    }
    target.seats.splice(seatIdx, 1);
    target.authorized_seats = Math.max(0, target.authorized_seats - 1);
    target.version += 1;
    const sortedTiers = [...target.tiers].sort((a, b) => a.min_qty - b.min_qty);
    let nextPrice = sortedTiers[0]?.unit_price ?? target.promised_max_unit_price;
    for (const tier of sortedTiers) {
      if (tier.min_qty <= target.authorized_seats) {
        nextPrice = tier.unit_price;
      }
    }
    target.current_unit_price = nextPrice;
    return HttpResponse.json(target, { status: 200 });
  }),

  http.post("/api/v1/crates/:crateId/cancel", ({ params, request }) => {
    const idemKey = request.headers.get("Idempotency-Key");
    if (!idemKey) {
      return HttpResponse.json(
        problem(400, "BAD_REQUEST", "Missing required Idempotency-Key header."),
        { status: 400 },
      );
    }
    const target = MOCK_CRATES.find((c) => c.id === params.crateId);
    if (!target) {
      return HttpResponse.json(problem(404, "NOT_FOUND", "Crate not found."), {
        status: 404,
      });
    }
    if (target.state !== "OPEN") {
      return HttpResponse.json(
        problem(409, "CRATE_NOT_OPEN", "Only OPEN crates can be cancelled."),
        { status: 409 },
      );
    }
    target.state = "CANCELLED";
    target.authorized_seats = 0;
    target.version += 1;
    for (const seat of target.seats) {
      seat.payment_state = "VOIDED";
    }
    return HttpResponse.json(target, { status: 200 });
  }),

  http.get("/api/v1/events/crates/:crateId", ({ request }) => {
    const stream = new ReadableStream<Uint8Array>({
      start(controller) {
        const encoder = new TextEncoder();
        controller.enqueue(encoder.encode(": connected\n\n"));
        const onAbort = () => {
          try {
            controller.close();
          } catch {
            // Stream already closed.
          }
        };
        request.signal.addEventListener("abort", onAbort, { once: true });
      },
    });
    return new HttpResponse(stream, {
      status: 200,
      headers: { "Content-Type": "text/event-stream" },
    });
  }),

  http.get("/api/v1/checkout/orders", ({ request }) => {
    const url = new URL(request.url);
    const cursor = url.searchParams.get("cursor");
    const limit = Number.parseInt(url.searchParams.get("limit") ?? "20", 10);
    return HttpResponse.json(paginate(MOCK_ORDERS, cursor, limit), { status: 200 });
  }),

  http.get("/api/v1/checkout/orders/:orderId", ({ params }) => {
    const order = MOCK_ORDERS.find((o) => o.id === params.orderId);
    if (!order) {
      return HttpResponse.json(problem(404, "NOT_FOUND", "Order not found."), {
        status: 404,
      });
    }
    return HttpResponse.json(order, { status: 200 });
  }),

  http.get("/api/v1/licenses", ({ request }) => {
    const url = new URL(request.url);
    const cursor = url.searchParams.get("cursor");
    const limit = Number.parseInt(url.searchParams.get("limit") ?? "20", 10);
    return HttpResponse.json(paginate(MOCK_LICENSES, cursor, limit), {
      status: 200,
    });
  }),

  http.get("/api/v1/licenses/:licenseId", ({ params }) => {
    const lic = MOCK_LICENSES.find((l) => l.id === params.licenseId);
    if (!lic) {
      return HttpResponse.json(problem(404, "NOT_FOUND", "License not found."), {
        status: 404,
      });
    }
    return HttpResponse.json(lic, { status: 200 });
  }),

  http.post("/api/v1/demo/sessions", () => {
    const seeded = MOCK_CRATES[0];
    return HttpResponse.json(
      {
        demo_id: "dem_01JX8900000000000000000001",
        seeded_crate_code: seeded?.code ?? "7K4M9P",
        expires_at: new Date(Date.now() + 4 * 3600 * 1000).toISOString(),
      },
      { status: 201 },
    );
  }),

  http.post("/api/v1/demo/sessions/:demoId/reset", ({ params }) => {
    const seeded = MOCK_CRATES[0];
    if (seeded) {
      seeded.state = "OPEN";
      seeded.authorized_seats = Math.min(3, seeded.seats.length);
      seeded.version += 1;
    }
    return HttpResponse.json(
      {
        demo_id: String(params.demoId ?? "dem_01JX8900000000000000000001"),
        seeded_crate_code: seeded?.code ?? "7K4M9P",
        expires_at: new Date(Date.now() + 4 * 3600 * 1000).toISOString(),
      },
      { status: 200 },
    );
  }),
];
