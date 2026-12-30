# StackCrate Architecture

StackCrate is a single-binary Rust (Axum + SQLx + Tokio) API backed by PostgreSQL, paired with a React + TypeScript (Vite + Tailwind + shadcn/ui) frontend. There is no Redis, Python, or Node backend service.

## System Diagram

```mermaid
flowchart LR
  Browser["Browser (React + Vite + Tailwind)"] -->|"/api/v1 HTTP + Idempotency-Key"| Api["Axum API (crates/api)"]
  Browser -->|"SSE over fetch + Last-Event-ID"| Api
  Api -->|"Domain rules (pricing, state machine)"| Domain["Domain Crate (crates/domain)"]
  Api -->|"Authorize / Capture / Void / Refund"| Psp["Mock PSP (crates/mock-psp)"]
  Psp -->|"Signed webhooks"| Api
  Api -->|"FOR UPDATE / SKIP LOCKED / clock_timestamp()"| Pg[("PostgreSQL 16+")]
  Pg -->|"LISTEN / NOTIFY (crate version)"| Api
  Worker["Background Workers (Tokio)"] -->|"Claim jobs + reconcile UNKNOWN + expire crates"| Pg
  Worker -->|"Outbound capture / void / refund"| Psp
```

## Request & Settlement Flow

1. **Catalog & Search:** `GET /api/v1/search` queries published products and active `price_versions` / `price_tiers` using `pg_trgm` and GIN indexes, with cursor pagination and category/vendor facet counts.
2. **Seat Claim (`POST /api/v1/crates/{id}/join`):**
   - Validates `Idempotency-Key` + request hash per user (replays identical requests; returns `422` on body mismatch; `409` if still in flight).
   - Locks the `crates` row `FOR UPDATE`, checks `clock_timestamp()` against `expires_at`, then claims one available key in `license_keys` via `FOR UPDATE SKIP LOCKED` (strict lock order: `crate` then `key`).
   - Authorizes the hold at `min_seats` tier price via `crates/mock-psp` outside the open DB transaction, recording `AUTHORIZING` -> `AUTHORIZED` (or `UNKNOWN` on timeout).
3. **Live Updates:** Postgres `LISTEN/NOTIFY` emits crate state and seat changes carrying the crate `version` to connected SSE clients; clients resync via REST on reconnect or version gap.
4. **Lock & Settlement:** When authorized seats reach `max_seats` or the deadline passes with `>= min_seats` (after the 60-second in-flight authorization grace window), the crate transitions `OPEN -> LOCKED -> CAPTURING`. Captures use the final tier price. If `captured >= min_seats`, the crate becomes `COMPLETED` and reserved keys are issued; otherwise it transitions `UNWINDING -> FAILED`, refunding captured seats and voiding remaining holds.
