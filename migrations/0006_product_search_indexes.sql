CREATE EXTENSION IF NOT EXISTS pg_trgm;

ALTER TABLE products
    ADD COLUMN search_tsv tsvector
    GENERATED ALWAYS AS (
        setweight(to_tsvector('english', name), 'A')
        || setweight(to_tsvector('english', summary), 'B')
        || setweight(to_tsvector('english', description), 'C')
    ) STORED;

CREATE INDEX idx_products_search_tsv
    ON products USING GIN (search_tsv)
    WHERE state = 'published' AND demo_id IS NULL;

CREATE INDEX idx_products_name_trgm
    ON products USING GIN (name gin_trgm_ops)
    WHERE state = 'published' AND demo_id IS NULL;

CREATE INDEX idx_products_published_category_id
    ON products (category, id)
    WHERE state = 'published' AND demo_id IS NULL;
