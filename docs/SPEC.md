# StackCrate specification

## Product
Group checkout for vendor-authorized volume seats of developer tools and
digital assets. Each buyer gets an individual license key. Vendors are fictional.
No account sharing, no API credit resale, no hardware.

## Promise
You never pay more than the price shown when you join. The final price may be lower.

## Stack
Rust (Axum, SQLx, Tokio), PostgreSQL, React + TypeScript (Vite, Tailwind,
shadcn/ui). No Redis, Python or Node services. A separate Rust mock PSP.

## Pricing
- A product has draft and published states and a version column.
- Published price versions are immutable. A crate pins one.
- Price for n seats = tier with the largest min_qty <= n. Price falls as n rises.
- The first tier min_qty must be <= the crate min_seats.
- Join authorizes the price at min_seats. Capture uses the final tier price.

## Crate
- max_seats <= 25, duration <= 48 hours. Code: 6 random Crockford base32 characters.
- Host is a relationship (crates.host_id), not a role.
- The code allows preview and join only.
- Only AUTHORIZED seats count toward price and minimum.
- States: OPEN -> LOCKED (max authorized, or deadline with >= min)
  OPEN -> EXPIRED (deadline with < min), OPEN -> CANCELLED (host)
  LOCKED -> CAPTURING -> COMPLETED (captured >= min)
  CAPTURING -> UNWINDING -> FAILED (captured < min)
- In-flight authorizations get 60 seconds after the deadline.
- A late authorization for an expired seat or closed crate is voided.
- A seat may be left while OPEN; its hold is voided.

## Payments
- States: AUTHORIZING, AUTHORIZED, CAPTURING, CAPTURED, VOIDING, VOIDED,
  REFUNDING, REFUNDED, FAILED, UNKNOWN.
- A timeout means UNKNOWN. Reconcile; never assume failure.
- If captured >= min, keep the locked price and drop failed seats.
  Otherwise refund captured seats and void the rest.
- Keys are issued only after captures are resolved.
- Deterministic outbound idempotency keys, e.g. capture:{payment_id}.
- Webhooks are signed, deduplicated and safe out of order.

## Concurrency
- Seat changes and crate transitions lock the crate row FOR UPDATE.
- License keys and worker jobs are claimed with FOR UPDATE SKIP LOCKED.
- One key is reserved per seat at claim time. Lock order: crate, then key.
- Check deadlines with clock_timestamp() after acquiring the lock.
- inventory_ledger is append-only.

## API
/api/v1. Mutations of checkout, seats and inventory require Idempotency-Key,
stored per user with a request hash. Same key, different body: 422.
Still running: 409. Errors use one JSON problem format.

## Auth
Argon2id. Short-lived JWT in memory. Rotating refresh token in an HttpOnly
cookie, stored hashed, with reuse detection. CSRF protection on cookie routes.

## Tables
users, refresh_tokens, vendors, products, price_versions, price_tiers,
license_keys, inventory_ledger, crates, crate_seats, orders, payments,
idempotency_keys, webhook_events, outbox, audit_events, demo_sessions.
Demo-visible rows are scoped by demo_id from the first migration.

## Real time
SSE over fetch, fed by Postgres LISTEN/NOTIFY. Events carry the crate version.
Clients refetch on reconnect or version gap.

## Out of scope
Real payouts, email, reviews, cart, mobile apps.
