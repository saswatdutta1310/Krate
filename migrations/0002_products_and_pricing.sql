CREATE TABLE products (
    id UUID PRIMARY KEY,
    demo_id UUID REFERENCES demo_sessions(id) ON DELETE CASCADE,
    vendor_id UUID NOT NULL REFERENCES vendors(id) ON DELETE RESTRICT,
    slug TEXT NOT NULL CHECK (slug ~ '^[a-z0-9-]+$'),
    name TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 120),
    summary TEXT NOT NULL CHECK (char_length(summary) BETWEEN 1 AND 240),
    description TEXT NOT NULL,
    category TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('draft', 'published')),
    version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    active_price_version_id UUID,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    UNIQUE NULLS NOT DISTINCT (demo_id, slug)
);

CREATE TABLE price_versions (
    id UUID PRIMARY KEY,
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    version INTEGER NOT NULL CHECK (version >= 1),
    state TEXT NOT NULL CHECK (state IN ('draft', 'published')),
    published_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (product_id, version),
    CHECK (
        (state = 'draft' AND published_at IS NULL)
        OR (state = 'published' AND published_at IS NOT NULL)
    )
);

ALTER TABLE products
    ADD CONSTRAINT products_active_price_version_fk
    FOREIGN KEY (active_price_version_id) REFERENCES price_versions(id) ON DELETE RESTRICT;

CREATE TABLE price_tiers (
    id UUID PRIMARY KEY,
    price_version_id UUID NOT NULL REFERENCES price_versions(id) ON DELETE CASCADE,
    min_qty INTEGER NOT NULL CHECK (min_qty >= 1),
    unit_price_amount BIGINT NOT NULL CHECK (unit_price_amount > 0),
    currency CHAR(3) NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    UNIQUE (price_version_id, min_qty)
);

CREATE FUNCTION prevent_published_price_version_mutation()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
BEGIN
    IF OLD.state = 'published' THEN
        RAISE EXCEPTION 'published price_versions are immutable';
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER trg_price_versions_immutable
    BEFORE UPDATE OR DELETE ON price_versions
    FOR EACH ROW
    EXECUTE FUNCTION prevent_published_price_version_mutation();

CREATE FUNCTION prevent_published_price_tier_mutation()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
DECLARE
    target_version_id UUID;
    version_state TEXT;
BEGIN
    target_version_id := COALESCE(NEW.price_version_id, OLD.price_version_id);
    SELECT state INTO version_state
    FROM price_versions
    WHERE id = target_version_id;

    IF version_state = 'published' THEN
        RAISE EXCEPTION 'price_tiers of a published price_version are immutable';
    END IF;

    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER trg_price_tiers_immutable
    BEFORE INSERT OR UPDATE OR DELETE ON price_tiers
    FOR EACH ROW
    EXECUTE FUNCTION prevent_published_price_tier_mutation();
