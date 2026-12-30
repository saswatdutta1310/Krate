# Failure Lab Guide & Honest Limitations

## Failure Lab (X-Ray Drawer -> Break It)

StackCrate includes an interactive Failure Lab inside the **X-Ray** drawer so you can trigger real concurrency and idempotency edge cases against the running Rust API and PostgreSQL database.

### How to Run It

1. Start the local stack and open `http://127.0.0.1:5173`.
2. Click **Try the demo** on `/` to launch a seeded demo crate (`/c/:code`).
3. Use the top **Persona** switcher (`Buyer`, `Teammate`, `Vendor`) to switch authenticated demo users.
4. Click **X-Ray** to open the **X-Ray timeline drawer**, then switch to the **Break It** tab.

### Scenarios

| Scenario | What it sends | Expected server behavior |
| --- | --- | --- |
| **Duplicate `Idempotency-Key` replay** | Two `POST /api/v1/crates` calls with the same `Idempotency-Key` and identical body | Replays the first response and returns the same crate ID without creating a duplicate |
| **Mismatched `Idempotency-Key` body** | Two `POST /api/v1/crates` calls with the same `Idempotency-Key` and different `max_seats` | Rejects the second request with `HTTP 422` |
| **Seat contention on full crate** | Creates a 1-seat crate, joins once, then attempts a second join | Rejects the second join with `HTTP 409` without double-reserving a license key |
| **Stale version conflict** | Submits a mutation with an outdated version | Rejects the stale write with `HTTP 409` so the client can resync |

After running any scenario, switch back to the **Timeline** tab in the X-Ray drawer to inspect the resulting holds, idempotency records, and `inventory_ledger` entries.

### Database Invariant Check

You can verify at any time that no license key was reserved for multiple seats or issued more than once:

```bash
psql "$DATABASE_URL" -f load/verify_no_double_sold_keys.sql
```

Expected output from `deploy/README.md`: `keys_with_multiple_seats = 0`, `keys_issued_multiple_times = 0`.

## Honest Limitations

- **Mock payments (`crates/mock-psp`):** Authorizations, captures, voids, and refunds are simulated locally by `crates/mock-psp`. No real payment processor or card network is connected.
- **Fictional vendors and products:** All vendors, developer tools, and license keys in the catalog are fictional seed data.
- **Out-of-scope features ([docs/SPEC.md](SPEC.md)):** Real vendor payouts, email delivery, user reviews, multi-item carts, and mobile apps are not implemented.
- **k6 load scripts:** Query plans in `load/search.md` and the 100-way seat-claim integration test (`1` `201 Created`, `99` `409 Conflict`, `2` `RESERVED` keys, `LOCKED` in `1.18 s`) were measured against PostgreSQL 18.7, while `load/search_load.js` and `load/seat_claim_load.js` have not been executed locally (`k6` binary is not installed in this environment).
- **No live deployment yet:** Cloud hosting (Fly.io, Render, or Railway) is documented in [deploy/README.md](../deploy/README.md) and pending selection.
