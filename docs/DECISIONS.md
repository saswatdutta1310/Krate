# Architecture Decision Records

## ADR-001: Pessimistic Crate Locking and `SKIP LOCKED` Key Reservation

- **Context:** Multiple buyers can race for the last seat of a crate or claim limited license keys concurrently.
- **Decision:**
  - Lock the `crates` row with `SELECT ... FOR UPDATE` for all seat changes and crate state transitions.
  - Check deadlines using PostgreSQL `clock_timestamp()` after acquiring the crate lock.
  - Claim one `license_keys` row per seat at claim time using `FOR UPDATE SKIP LOCKED`, and claim background worker jobs using `FOR UPDATE SKIP LOCKED`.
  - Enforce a strict lock order: always acquire `crates` before `license_keys`.
  - Record all key state transitions in an append-only `inventory_ledger`.
- **Consequences:** Eliminates double-sold keys and lost seat updates without distributed locks or Redis. Verified by the 100-way last-seat contention test (`1` `201 Created`, `99` `409 Conflict`, `2` `RESERVED` keys, crate `LOCKED` in `1.18 s`) and `load/verify_no_double_sold_keys.sql` (`0` duplicate seats or issuances).

## ADR-002: Two-Phase Authorization, Capture Policy, and `UNKNOWN` Reconciliation

- **Context:** Group crates promise buyers they never pay more than the price at join time (`min_seats` tier), while the final price may roll down as more seats authorize. Network calls to a PSP can also time out.
- **Decision:**
  - Authorize holds at the `min_seats` tier price when a buyer joins; capture at the final tier price only after the crate transitions `OPEN -> LOCKED -> CAPTURING`.
  - Never hold a database transaction open while calling the PSP; persist `AUTHORIZING` / `CAPTURING` / `VOIDING` / `REFUNDING` state first, execute the PSP call with deterministic outbound idempotency keys (e.g. `capture:{payment_id}`), and apply the result in a new transaction.
  - Treat PSP timeouts as `UNKNOWN` and reconcile asynchronously rather than assuming failure.
  - Allow 60 seconds after `expires_at` for in-flight authorizations; void any late authorization for an expired seat or closed crate.
  - Issue license keys only after captures resolve: if `captured >= min_seats`, keep the locked price, drop failed seats, and transition to `COMPLETED`; otherwise transition `UNWINDING -> FAILED`, refund captured seats, and void remaining holds.
- **Consequences:** Prevents charging buyers for unfilled crates and prevents double-charges on network ambiguity, at the cost of explicit `UNKNOWN` and `UNWINDING` states surfaced in the UI.

## ADR-003: PostgreSQL `LISTEN/NOTIFY` + SSE Instead of Redis

- **Context:** Buyers on a crate page need live seat and price roll-down updates without polling or adding extra infrastructure.
- **Decision:** Use PostgreSQL `LISTEN/NOTIFY` to push crate updates carrying the monotonic crate `version` to the Axum API, which fans them out over Server-Sent Events (`SSE` over `fetch` with `Last-Event-ID`). Clients refetch the crate snapshot on reconnect or when a version gap is detected.
- **Consequences:** Keeps the production runtime to a single Rust binary and PostgreSQL. Requires persistent compute (no idle spin-down) for long-lived SSE streams, as noted in [deploy/README.md](../deploy/README.md).

## ADR-004: Integer Minor Units for Money

- **Context:** Floating-point arithmetic introduces rounding drift in tiered pricing and partial-capture/refund calculations.
- **Decision:** Represent all monetary values as `i64` minor units paired with a currency code (e.g. `USD`) across `crates/domain`, SQLx schemas, and the OpenAPI contract.
- **Consequences:** Exact arithmetic for tier roll-downs and hold/capture comparisons.
