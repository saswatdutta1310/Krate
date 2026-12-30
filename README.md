# StackCrate

Group checkout for vendor-authorized volume seats of developer tools and digital assets. Each buyer receives an individual license key.

> You never pay more than the price shown when you join. The final price may be lower.

For the full product and concurrency specification, see [docs/SPEC.md](docs/SPEC.md) and [api/openapi.yaml](api/openapi.yaml).

## Live Demo

- **Status:** Pending cloud deployment (no live URL is provisioned yet; see [deploy/README.md](deploy/README.md) for Fly.io, Render, and Railway target configurations and trade-offs).
- **Local interactive demo:** Start the stack locally and click **Try the demo** on `/` to launch a seeded group crate with persona switching (`Buyer`, `Teammate`, `Vendor`), the live **X-Ray** timeline drawer, and the **Break It** failure lab.

## Screenshots

| Crates Overview (`/`) | Catalog Search (`/catalog`) | Demo Crate & X-Ray Drawer (`/c/:code`) |
| --- | --- | --- |
| ![Crates overview](docs/screenshots/landing.png) | ![Catalog search](docs/screenshots/catalog.png) | ![Demo crate and X-Ray drawer](docs/screenshots/crate-xray.png) |

## Architecture

```mermaid
flowchart LR
  Browser["Browser (React + Vite)"] -->|"/api/v1 HTTP + Idempotency-Key"| Api["Axum API (crates/api)"]
  Browser -->|"SSE over fetch + Last-Event-ID"| Api
  Api -->|"Pricing + state machine"| Domain["Domain (crates/domain)"]
  Api -->|"Authorize / Capture / Void / Refund"| Psp["Mock PSP (crates/mock-psp)"]
  Api -->|"FOR UPDATE / SKIP LOCKED"| Pg[("PostgreSQL 16+")]
  Pg -->|"LISTEN / NOTIFY"| Api
  Worker["Background Workers"] -->|"Expiry + reconciliation"| Pg
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the full request and settlement flow.

## One-Command Local Start

Prerequisites: Docker (for PostgreSQL 16), Rust toolchain (`cargo`), and Node.js 22+ (`npm`).

```bash
cp .env.example .env && make up && (cargo run -p api &) && npm --prefix apps/web install && npm --prefix apps/web run dev
```

This starts PostgreSQL 16 on `localhost:5432` via `docker-compose.yml`, runs SQLx migrations automatically on `api` startup, binds the Axum API on `http://127.0.0.1:8080`, and starts the Vite dev server on `http://127.0.0.1:5173` (proxying `/api` to `127.0.0.1:8080`).

### Step-by-Step Commands

1. **Database:**
   ```bash
   cp .env.example .env
   make up               # docker compose up -d (PostgreSQL 16 on localhost:5432)
   ```
2. **Backend (`crates/`):**
   ```bash
   make check            # cargo fmt --all -- --check, clippy -D warnings, cargo test --workspace
   cargo run -p api      # runs migrations on startup and serves 127.0.0.1:8080
   ```
3. **Frontend (`apps/web/`):**
   ```bash
   cd apps/web
   npm install
   npm run dev           # Vite dev server at http://127.0.0.1:5173
   npm run lint          # ESLint
   npm run typecheck     # tsc -b --noEmit
   npm test              # Vitest + MSW unit/integration suite
   npm run test:e2e      # Playwright real-stack & accessibility tests (requires running api + postgres)
   npm run build         # tsc -b && vite build
   ```

## Repository Layout

```text
api/
  openapi.yaml          OpenAPI 3.0.3 contract (/api/v1)
apps/
  web/                  React + TypeScript + Vite + Tailwind + shadcn/ui frontend + Playwright E2E
crates/
  domain/               Pricing tiers, crate state machine, payment & capture policy
  api/                  Axum HTTP API, SQLx persistence, background workers, SSE
  psp/                  PSP client traits and types
  mock-psp/             Local mock payment service provider
deploy/
  README.md             Container image, health checks, and hosting options
docs/
  SPEC.md               Product, payment, and concurrency specification
  ARCHITECTURE.md       System architecture diagram and data flow
  DECISIONS.md          Locking, settlement, and real-time decision records
  FAILURE_LAB.md        Failure Lab guide and honest limitations
load/
  search.md             PostgreSQL 18.7 search query plans and timings (100,027 products)
  search_load.js        k6 catalog search load script
  seat_claim_load.js    k6 concurrent seat-claim contention script
  verify_no_double_sold_keys.sql
```

## Measured Numbers (`load/` and `deploy/`)

All measurements below are taken directly from [`load/search.md`](load/search.md) and [`deploy/README.md`](deploy/README.md) against PostgreSQL 18.7:

- **Ranked catalog search** (`Forge Profiler`, 100,027 published products, candidate cap 1000, limit 20): **216.587 ms -> 207.480 ms** (buffers **20,132 -> 10,877**)
- **Selective ranked search** (`Forge Profiler Cloud 10050`): **270.616 ms -> 146.642 ms** (buffers **20,132 -> 6,728**)
- **Facet counts** (`Forge Profiler`, `GROUP BY category`): **199.727 ms -> 124.541 ms** (buffers **20,018 -> 10,835**)
- **Price-sorted search** (`Forge Profiler`, `price_asc`): **229.170 ms -> 192.070 ms** (buffers **26,090 -> 16,835**)
- **100-way concurrent last-seat contention** (`hundred_concurrent_claims_for_last_seat_exactly_one_wins`): **1** `201 Created`, **99** `409 Conflict`, **2** `RESERVED` keys, crate transitioned to `LOCKED` (**1.18 s**)
- **Double-sold key check** (`load/verify_no_double_sold_keys.sql`): `keys_with_multiple_seats = 0`, `keys_issued_multiple_times = 0`
- **k6 load scripts** (`load/search_load.js`, `load/seat_claim_load.js`): not executed locally (`k6` binary not installed in this environment)

## Failure Lab & Honest Limitations

- **Failure Lab:** Open the **Try the demo** crate, click **X-Ray**, and switch to **Break It** to run live idempotency replay, body mismatch (`422`), seat contention (`409`), and stale-version (`409`) scenarios against the real API. See [docs/FAILURE_LAB.md](docs/FAILURE_LAB.md) for the full guide.
- **Honest limitations:** Payments use an in-process mock PSP (`crates/mock-psp`), all vendors and license keys are fictional, and real payouts, email, reviews, carts, and mobile apps are out of scope ([docs/SPEC.md](docs/SPEC.md)).

## Further Documentation

- [System Architecture](docs/ARCHITECTURE.md)
- [Decision Records (Locking, Settlement, SSE)](docs/DECISIONS.md)
- [Failure Lab Guide & Honest Limitations](docs/FAILURE_LAB.md)
- [Deployment & Operations](deploy/README.md)
