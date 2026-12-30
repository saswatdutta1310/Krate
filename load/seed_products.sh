#!/usr/bin/env bash
set -euo pipefail

DB_URL="${DATABASE_URL:-postgres://stackcrate:stackcrate@localhost:5432/stackcrate}"
COUNT="${SEED_PRODUCT_COUNT:-100000}"

echo "Seeding ${COUNT} published products into ${DB_URL}..."

psql "$DB_URL" -v ON_ERROR_STOP=1 -v count="$COUNT" <<'SQL'
BEGIN;

CREATE TEMP TABLE seed_vendors (
    idx integer PRIMARY KEY,
    id uuid NOT NULL,
    name text NOT NULL
) ON COMMIT DROP;

WITH v_rows AS (
    SELECT
        g AS idx,
        md5('seed-user-' || g::text)::uuid AS user_id,
        md5('seed-vendor-' || g::text)::uuid AS vendor_id,
        'seed-vendor-' || g::text AS slug,
        (ARRAY[
            'ForgeWorks', 'CrateLabs', 'ByteCraft', 'NullPointer', 'TraceGrid',
            'StackPulse', 'KubeForge', 'RusticOps', 'DeltaSystems', 'VectorHQ'
        ])[g] AS name
    FROM generate_series(1, 10) AS g
),
ins_users AS (
    INSERT INTO users (id, email, password_hash, display_name)
    SELECT
        user_id,
        'seed-vendor-' || idx::text || '@example.com',
        'seed-not-for-login',
        name
    FROM v_rows
    ON CONFLICT DO NOTHING
),
ins_vendors AS (
    INSERT INTO vendors (id, owner_user_id, slug, name)
    SELECT vendor_id, user_id, slug, name
    FROM v_rows
    ON CONFLICT DO NOTHING
)
INSERT INTO seed_vendors (idx, id, name)
SELECT idx, vendor_id, name FROM v_rows;

CREATE TEMP TABLE seed_batch (
    seq integer PRIMARY KEY,
    product_id uuid NOT NULL,
    pv_id uuid NOT NULL,
    vendor_id uuid NOT NULL,
    slug text NOT NULL,
    name text NOT NULL,
    summary text NOT NULL,
    description text NOT NULL,
    category text NOT NULL,
    unit_price_amount bigint NOT NULL
) ON COMMIT DROP;

INSERT INTO seed_batch (
    seq, product_id, pv_id, vendor_id, slug, name, summary, description, category, unit_price_amount
)
SELECT
    g AS seq,
    md5('seed-product-' || g::text)::uuid AS product_id,
    md5('seed-pv-' || g::text)::uuid AS pv_id,
    sv.id AS vendor_id,
    'seed-tool-' || g::text AS slug,
    (ARRAY[
        'Forge', 'Pulse', 'Trace', 'Atlas', 'Beacon',
        'Cipher', 'Drift', 'Echo', 'Flux', 'Grid'
    ])[1 + (g % 10)]
    || ' ' ||
    (ARRAY[
        'Profiler', 'Debugger', 'Linter', 'Compiler', 'Monitor',
        'Scanner', 'Runner', 'Proxy', 'Router', 'Builder',
        'Analyzer', 'Indexer', 'Bundler', 'Checker', 'Tracker'
    ])[1 + ((g / 10) % 15)]
    || ' ' ||
    (ARRAY[
        'Pro', 'Studio', 'Core', 'CLI', 'Engine', 'Cloud', 'Edge', 'Kit'
    ])[1 + ((g / 150) % 8)]
    || ' ' || g::text AS name,
    'Low-overhead ' ||
    (ARRAY[
        'sampling profiler', 'distributed tracer', 'static analyzer', 'container runtime',
        'query planner', 'memory inspector', 'build accelerator', 'secret scanner'
    ])[1 + (g % 8)]
    || ' for ' ||
    (ARRAY['Rust', 'Go', 'PostgreSQL', 'TypeScript', 'Kubernetes', 'Linux'])[1 + ((g / 8) % 6)]
    || ' workloads.' AS summary,
    'Production-grade developer tool #' || g::text || ' with deterministic telemetry, ' ||
    'zero-copy pipelines, and automated regression detection for ' ||
    (ARRAY['backend', 'systems', 'database', 'observability', 'security', 'CI/CD'])[1 + (g % 6)] ||
    ' teams.' AS description,
    (ARRAY[
        'cli-tools', 'observability', 'databases', 'security', 'testing', 'devops'
    ])[1 + (g % 6)] AS category,
    (900 + ((g * 37) % 19100))::bigint AS unit_price_amount
FROM generate_series(1, :count) AS g
JOIN seed_vendors sv ON sv.idx = 1 + (g % 10);

INSERT INTO products (
    id, demo_id, vendor_id, slug, name, summary, description, category, state, version
)
SELECT
    product_id, NULL, vendor_id, slug, name, summary, description, category, 'draft', 1
FROM seed_batch
ON CONFLICT DO NOTHING;

INSERT INTO price_versions (id, product_id, version, state, published_at)
SELECT pv_id, product_id, 1, 'draft', NULL
FROM seed_batch
ON CONFLICT DO NOTHING;

INSERT INTO price_tiers (id, price_version_id, min_qty, unit_price_amount, currency)
SELECT
    md5('seed-tier1-' || seq::text)::uuid,
    pv_id,
    1,
    unit_price_amount,
    'USD'
FROM seed_batch
ON CONFLICT DO NOTHING;

INSERT INTO price_tiers (id, price_version_id, min_qty, unit_price_amount, currency)
SELECT
    md5('seed-tier5-' || seq::text)::uuid,
    pv_id,
    5,
    GREATEST(100, (unit_price_amount * 80) / 100),
    'USD'
FROM seed_batch
ON CONFLICT DO NOTHING;

UPDATE price_versions pv
SET state = 'published', published_at = clock_timestamp()
FROM seed_batch sb
WHERE pv.id = sb.pv_id AND pv.state = 'draft';

UPDATE products p
SET state = 'published', active_price_version_id = sb.pv_id
FROM seed_batch sb
WHERE p.id = sb.product_id AND p.state = 'draft';

COMMIT;

ANALYZE products;
ANALYZE price_versions;
ANALYZE price_tiers;
ANALYZE vendors;

SELECT COUNT(*) AS published_products
FROM products
WHERE state = 'published' AND demo_id IS NULL;
SQL
