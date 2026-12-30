CREATE TABLE license_keys (
    id UUID PRIMARY KEY,
    demo_id UUID REFERENCES demo_sessions(id) ON DELETE CASCADE,
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    key_value TEXT NOT NULL CHECK (char_length(key_value) >= 1),
    state TEXT NOT NULL CHECK (state IN ('AVAILABLE', 'RESERVED', 'ISSUED', 'VOIDED')),
    reserved_seat_id UUID,
    issued_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (product_id, key_value),
    CHECK (
        (state = 'ISSUED' AND issued_at IS NOT NULL)
        OR (state <> 'ISSUED' AND issued_at IS NULL)
    )
);

CREATE INDEX license_keys_available_idx
    ON license_keys (product_id, id)
    WHERE state = 'AVAILABLE';

CREATE TABLE inventory_ledger (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    demo_id UUID REFERENCES demo_sessions(id) ON DELETE CASCADE,
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    license_key_id UUID REFERENCES license_keys(id) ON DELETE RESTRICT,
    delta INTEGER NOT NULL CHECK (delta <> 0),
    reason TEXT NOT NULL CHECK (reason IN ('VENDOR_UPLOAD', 'SEAT_RESERVED', 'SEAT_RELEASED', 'KEY_ISSUED')),
    reference_id TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);

CREATE INDEX inventory_ledger_product_idx ON inventory_ledger (product_id, id DESC);

CREATE FUNCTION forbid_inventory_ledger_mutation()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
BEGIN
    RAISE EXCEPTION 'inventory_ledger is append-only';
END;
$$;

CREATE TRIGGER trg_inventory_ledger_append_only_row
    BEFORE UPDATE OR DELETE ON inventory_ledger
    FOR EACH ROW
    EXECUTE FUNCTION forbid_inventory_ledger_mutation();

CREATE TRIGGER trg_inventory_ledger_append_only_stmt
    BEFORE TRUNCATE ON inventory_ledger
    FOR EACH STATEMENT
    EXECUTE FUNCTION forbid_inventory_ledger_mutation();
