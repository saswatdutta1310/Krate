# StackCrate Deployment & Operations

## Container Image & Release Migrations

The multi-stage [`Dockerfile`](../Dockerfile) builds release binaries for `api` (`/usr/local/bin/stackcrate-api`) and `mock-psp` (`/usr/local/bin/stackcrate-mock-psp`) into a non-root `debian:bookworm-slim` image with `migrations/` bundled.

- **Migrations on release**: `stackcrate-api` runs `sqlx::migrate!("../../migrations")` automatically on startup before binding `API_ADDR`, logging `{"level":"info","event":"db.migrated"}`.
- **Health & readiness**:
  - `GET /health` -> `200 OK` `{"status":"ok"}` (liveness)
  - `GET /ready` -> `200 OK` `{"status":"ready","database":"ok"}` or `503 Service Unavailable` (runs `SELECT 1`)
- **Structured logs**: JSON lines on stdout (`http.request` with `method`, `path`, `status`, `latency_ms`, `request_id`; `db.migrated`; `api.listening`).
- **Required environment variables** (see [`.env.example`](../.env.example)):
  - `DATABASE_URL` (PostgreSQL 16+ with `pg_trgm` and `LISTEN/NOTIFY` support)
  - `API_ADDR` (defaults to `0.0.0.0:8080` in container)
  - `JWT_SECRET`
  - `KEY_ENCRYPTION_SECRET`
  - `PSP_WEBHOOK_SECRET`

## Hosting Options (Pending Choice Before Deploying)

| Option | Compute Limits | Postgres Limits | `LISTEN/NOTIFY` & SSE | Notes |
| --- | --- | --- | --- | --- |
| **Fly.io** | Pay-as-you-go Machines (no permanent free tier for new orgs; ~$2-5/mo for 1x `shared-cpu-1x` 256MB) | Fly MPG / Supabase / Neon | Full `LISTEN/NOTIFY` on persistent Fly Machine; no spin-down | Best fit for long-lived SSE connections and background deadline worker |
| **Render** | Free web service: 750 hrs/mo, 512MB RAM, spins down after 15m idle | Free Postgres: 256MB storage, expires after 90 days | SSE drops on idle spin-down; `LISTEN/NOTIFY` works while awake | Paid Starter ($7/mo) avoids spin-down |
| **Railway** | Trial credit ($5 one-time), then Hobby ($5/mo usage-based) | Included usage-based Postgres | Persistent container, full `LISTEN/NOTIFY` | Simple `Dockerfile` + Postgres service deploy |

## Measured Numbers

All measurements below were observed directly against PostgreSQL 18.7 in this workspace:

### Search (`load/search.md`, 100,027 published products)
- Ranked search (`Forge Profiler`, candidate cap 1000, limit 20): **216.587 ms -> 207.480 ms** (buffers **20,132 -> 10,877**)
- Selective ranked search (`Forge Profiler Cloud 10050`): **270.616 ms -> 146.642 ms** (buffers **20,132 -> 6,728**)
- Facet counts (`Forge Profiler`, `GROUP BY category`): **199.727 ms -> 124.541 ms** (buffers **20,018 -> 10,835**)
- Price-sorted search (`Forge Profiler`, `price_asc`): **229.170 ms -> 192.070 ms** (buffers **26,090 -> 16,835**)

### Invariant & Integration Verification
- 100-way concurrent last-seat contention (`hundred_concurrent_claims_for_last_seat_exactly_one_wins`): **1** `201 Created`, **99** `409 Conflict`, **2** `RESERVED` keys, crate transitioned to `LOCKED` (**1.18 s**).
- Double-sold key check (`load/verify_no_double_sold_keys.sql`): `keys_with_multiple_seats = 0`, `keys_issued_multiple_times = 0`.
- k6 load scripts ([`load/search_load.js`](../load/search_load.js), [`load/seat_claim_load.js`](../load/seat_claim_load.js)): not executed locally (`k6` binary not installed in this environment).
