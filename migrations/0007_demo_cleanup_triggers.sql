CREATE OR REPLACE FUNCTION forbid_inventory_ledger_mutation()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
BEGIN
    IF TG_OP = 'DELETE' AND OLD.demo_id IS NOT NULL THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION 'inventory_ledger is append-only';
END;
$$;

CREATE OR REPLACE FUNCTION prevent_published_price_version_mutation()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
DECLARE
    is_demo BOOLEAN;
BEGIN
    IF TG_OP = 'DELETE' THEN
        SELECT demo_id IS NOT NULL INTO is_demo
        FROM products
        WHERE id = OLD.product_id;
        IF COALESCE(is_demo, FALSE) THEN
            RETURN OLD;
        END IF;
    END IF;

    IF OLD.state = 'published' THEN
        RAISE EXCEPTION 'published price_versions are immutable';
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END;
$$;

CREATE OR REPLACE FUNCTION prevent_published_price_tier_mutation()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
DECLARE
    target_version_id UUID;
    version_state TEXT;
    is_demo BOOLEAN;
BEGIN
    IF TG_OP = 'DELETE' THEN
        SELECT p.demo_id IS NOT NULL INTO is_demo
        FROM price_versions pv
        JOIN products p ON p.id = pv.product_id
        WHERE pv.id = OLD.price_version_id;
        IF COALESCE(is_demo, FALSE) THEN
            RETURN OLD;
        END IF;
    END IF;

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
