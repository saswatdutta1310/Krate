# StackCrate

Group checkout for vendor-authorized volume seats of developer tools and digital assets. Each buyer receives an individual license key.

> You never pay more than the price shown when you join. The final price may be lower.

For the full product and concurrency specification, see [docs/SPEC.md](docs/SPEC.md) and [api/openapi.yaml](api/openapi.yaml).

## Repository layout

```text
api/
  openapi.yaml        OpenAPI 3.0.3 contract (/api/v1)
apps/
  web/                React + TypeScript + Vite + Tailwind + shadcn/ui frontend
crates/
  domain/             Pricing, crate state machine, payment & capture policy
  api/                Axum HTTP API & SQLx persistence
  psp/                PSP client traits and types
  mock-psp/           Local mock payment service provider
docs/
  SPEC.md             Product, payment, and concurrency specification
```

## Local setup

### 1. Environment and database

```bash
cp .env.example .env
make up
```

`docker-compose.yml` starts PostgreSQL 16 on `localhost:5432`.

### 2. Backend (Rust workspace)

```bash
make check            # cargo fmt --all -- --check, clippy -D warnings, cargo test --workspace
```

### 3. Frontend (`apps/web`)

```bash
cd apps/web
npm install
npm run dev
```

Available frontend scripts in `apps/web`:

```bash
npm run gen:api       # Regenerate src/api/schema.d.ts from api/openapi.yaml
npm test              # Run Vitest + MSW test suite
npm run build         # TypeScript check (tsc -b) and Vite production build
npm run lint          # ESLint
```

## Implemented frontend routes

- `/` — Active crates overview with physical slot-grid preview
- `/catalog` — Published product catalog with cursor pagination, debounced search, URL-persisted category/vendor facets, `/` keyboard shortcut, and filter-clearing empty states
- `/products/:productId` — Product detail and 3 / 5 / 10-seat volume price ladder
- `/vendors/:vendorId` — Public vendor storefront
- `/checkout/:productId` — Solo checkout reusing one `Idempotency-Key` per attempt on retry
- `/orders`, `/orders/:orderId` — Order list and honest payment settlement states (`AUTHORIZING`, `AUTHORIZED`, `CAPTURING`, `UNKNOWN`, `CAPTURED`, `VOIDED`, `REFUNDED`, `FAILED`)
- `/licenses`, `/verify`, `/verify/:licenseId` — Masked license keys with reveal/copy and license verification
- `/vendor` — Vendor workbench with inline tier validation, `409` stale-version conflict recovery, publishing, and key upload
- `/login`, `/register` — Session auth with in-memory access token and single shared in-flight refresh
