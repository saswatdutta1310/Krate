CREATE TABLE crates (
    id UUID PRIMARY KEY,
    demo_id UUID REFERENCES demo_sessions(id) ON DELETE CASCADE,
    code CHAR(6) NOT NULL CHECK (code ~ '^[0-9A-HJKMNP-TV-Z]{6}$'),
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    price_version_id UUID NOT NULL REFERENCES price_versions(id) ON DELETE RESTRICT,
    host_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    min_seats INTEGER NOT NULL CHECK (min_seats >= 1),
    max_seats INTEGER NOT NULL CHECK (max_seats >= min_seats AND max_seats <= 25),
    state TEXT NOT NULL CHECK (
        state IN (
            'OPEN',
            'LOCKED',
            'EXPIRED',
            'CANCELLED',
            'CAPTURING',
            'COMPLETED',
            'UNWINDING',
            'FAILED'
        )
    ),
    version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    CHECK (expires_at > created_at AND expires_at <= created_at + INTERVAL '48 hours'),
    UNIQUE NULLS NOT DISTINCT (demo_id, code)
);

CREATE TABLE crate_seats (
    id UUID PRIMARY KEY,
    demo_id UUID REFERENCES demo_sessions(id) ON DELETE CASCADE,
    crate_id UUID NOT NULL REFERENCES crates(id) ON DELETE RESTRICT,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    license_key_id UUID UNIQUE REFERENCES license_keys(id) ON DELETE RESTRICT,
    status TEXT NOT NULL CHECK (status IN ('ACTIVE', 'LEFT', 'DROPPED')),
    joined_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    left_at TIMESTAMPTZ
);

CREATE UNIQUE INDEX crate_seats_active_user_uidx
    ON crate_seats (crate_id, user_id)
    WHERE status = 'ACTIVE';

ALTER TABLE license_keys
    ADD CONSTRAINT license_keys_reserved_seat_fk
    FOREIGN KEY (reserved_seat_id) REFERENCES crate_seats(id) ON DELETE RESTRICT;

CREATE TABLE orders (
    id UUID PRIMARY KEY,
    demo_id UUID REFERENCES demo_sessions(id) ON DELETE CASCADE,
    crate_id UUID NOT NULL REFERENCES crates(id) ON DELETE RESTRICT,
    seat_id UUID NOT NULL UNIQUE REFERENCES crate_seats(id) ON DELETE RESTRICT,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    authorized_amount BIGINT NOT NULL CHECK (authorized_amount > 0),
    final_amount BIGINT CHECK (
        final_amount IS NULL
        OR (final_amount > 0 AND final_amount <= authorized_amount)
    ),
    currency CHAR(3) NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);

CREATE TABLE payments (
    id UUID PRIMARY KEY,
    demo_id UUID REFERENCES demo_sessions(id) ON DELETE CASCADE,
    order_id UUID NOT NULL UNIQUE REFERENCES orders(id) ON DELETE RESTRICT,
    psp_payment_id TEXT UNIQUE,
    state TEXT NOT NULL CHECK (
        state IN (
            'AUTHORIZING',
            'AUTHORIZED',
            'CAPTURING',
            'CAPTURED',
            'VOIDING',
            'VOIDED',
            'REFUNDING',
            'REFUNDED',
            'FAILED',
            'UNKNOWN'
        )
    ),
    authorized_amount BIGINT NOT NULL CHECK (authorized_amount > 0),
    captured_amount BIGINT CHECK (
        captured_amount IS NULL
        OR (captured_amount > 0 AND captured_amount <= authorized_amount)
    ),
    currency CHAR(3) NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    outbound_idempotency_key TEXT NOT NULL UNIQUE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
