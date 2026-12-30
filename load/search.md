# Search Query Performance (`EXPLAIN (ANALYZE, BUFFERS)`)

Measured on PostgreSQL 18.7 against 100,027 published products (100,000 seeded via [`load/seed_products.sh`](./seed_products.sh) plus test rows) with `ANALYZE` run on `products`, `price_versions`, `price_tiers`, and `vendors`.

Indexes from [`migrations/0006_product_search_indexes.sql`](../migrations/0006_product_search_indexes.sql):
- `idx_products_search_tsv` — partial GIN index on `search_tsv` (`name` weight A, `summary` weight B, `description` weight C) `WHERE state = 'published' AND demo_id IS NULL`
- `idx_products_name_trgm` — partial GIN (`gin_trgm_ops`) index on `name` `WHERE state = 'published' AND demo_id IS NULL`
- `idx_products_published_category_id` — partial B-tree index on `(category, id)` `WHERE state = 'published' AND demo_id IS NULL`

"Before indexing" plans were captured in a rolled-back transaction (`BEGIN; DROP INDEX ...; EXPLAIN (ANALYZE, BUFFERS) ...; ROLLBACK;`) on the exact same 100,027-row dataset.

## Summary

| Query | Before Indexing | After Indexing | Buffers (Before -> After) |
| --- | --- | --- | --- |
| Ranked search (`Forge Profiler`) | 216.587 ms (Parallel Seq Scan) | 207.480 ms (BitmapOr GIN) | 20,132 -> 10,877 |
| Selective ranked search (`Forge Profiler Cloud 10050`) | 270.616 ms (Parallel Seq Scan) | 146.642 ms (BitmapOr GIN) | 20,132 -> 6,728 |
| Facet counts (`Forge Profiler`) | 199.727 ms (Parallel Seq Scan) | 124.541 ms (BitmapOr GIN) | 20,018 -> 10,835 |
| Price-sorted search (`Forge Profiler`, `price_asc`) | 229.170 ms (Parallel Seq Scan) | 192.070 ms (BitmapOr GIN + Tier Index) | 26,090 -> 16,835 |

---

## 1. Ranked Search (`q = 'Forge Profiler'`, candidate cap 1000, limit 20)

### Before Indexing

```text
 Limit  (cost=22169.25..22175.24 rows=21 width=182) (actual time=213.861..216.459 rows=21.00 loops=1)
   Buffers: shared hit=14395 read=5737
   ->  Nested Loop  (cost=22169.25..22454.34 rows=1000 width=182) (actual time=213.860..216.455 rows=21.00 loops=1)
         Buffers: shared hit=14395 read=5737
         ->  Limit  (cost=22169.11..22285.58 rows=1000 width=169) (actual time=213.830..216.414 rows=21.00 loops=1)
               Buffers: shared hit=14353 read=5737
               ->  Gather Merge  (cost=22169.11..23414.60 rows=10694 width=169) (actual time=213.829..216.411 rows=21.00 loops=1)
                     Workers Planned: 2
                     Workers Launched: 2
                     Buffers: shared hit=14353 read=5737
                     ->  Sort  (cost=21169.09..21180.23 rows=4456 width=169) (actual time=204.688..204.696 rows=220.67 loops=3)
                           Sort Key: ((((COALESCE(ts_rank_cd(p.search_tsv, '''forg'' & ''profil'''::tsquery), '0'::real))::double precision * '2'::double precision) + (GREATEST(similarity(p.name, 'Forge Profiler'::text), word_similarity('Forge Profiler'::text, p.name)))::double precision)) DESC, p.id
                           Sort Method: top-N heapsort  Memory: 484kB
                           Buffers: shared hit=14353 read=5737
                           Worker 0:  Sort Method: top-N heapsort  Memory: 487kB
                           Worker 1:  Sort Method: top-N heapsort  Memory: 484kB
                           ->  Parallel Seq Scan on products p  (cost=0.00..20924.77 rows=4456 width=169) (actual time=0.377..202.562 rows=3484.33 loops=3)
                                 Filter: ((demo_id IS NULL) AND (state = 'published'::text) AND ((search_tsv @@ '''forg'' & ''profil'''::tsquery) OR (name % 'Forge Profiler'::text) OR ('Forge Profiler'::text <% name)))
                                 Rows Removed by Filter: 29862
                                 Buffers: shared hit=14265 read=5737
         ->  Index Scan using vendors_pkey on vendors v  (cost=0.14..0.17 rows=1 width=29) (actual time=0.001..0.001 rows=1.00 loops=21)
               Index Cond: (id = p.vendor_id)
               Index Searches: 21
               Buffers: shared hit=42
 Planning:
   Buffers: shared hit=186 read=38
 Planning Time: 3.046 ms
 Execution Time: 216.587 ms
```

### After Indexing

```text
 Limit  (cost=21329.10..21332.70 rows=21 width=182) (actual time=207.338..207.369 rows=21.00 loops=1)
   Buffers: shared hit=4259 read=6618 written=4008
   ->  Nested Loop  (cost=21329.10..21500.22 rows=1000 width=182) (actual time=207.336..207.365 rows=21.00 loops=1)
         Buffers: shared hit=4259 read=6618 written=4008
         ->  Limit  (cost=21328.96..21331.46 rows=1000 width=169) (actual time=207.322..207.325 rows=21.00 loops=1)
               Buffers: shared hit=4217 read=6618 written=4008
               ->  Sort  (cost=21328.96..21355.70 rows=10694 width=169) (actual time=207.321..207.323 rows=21.00 loops=1)
                     Sort Key: ((((COALESCE(ts_rank_cd(p.search_tsv, '''forg'' & ''profil'''::tsquery), '0'::real))::double precision * '2'::double precision) + (GREATEST(similarity(p.name, 'Forge Profiler'::text), word_similarity('Forge Profiler'::text, p.name)))::double precision)) DESC, p.id
                     Sort Method: top-N heapsort  Memory: 482kB
                     Buffers: shared hit=4217 read=6618 written=4008
                     ->  Bitmap Heap Scan on products p  (cost=2835.65..20742.62 rows=10694 width=169) (actual time=16.145..203.589 rows=10453.00 loops=1)
                           Recheck Cond: (((search_tsv @@ '''forg'' & ''profil'''::tsquery) AND (state = 'published'::text) AND (demo_id IS NULL)) OR ((name % 'Forge Profiler'::text) AND (state = 'published'::text) AND (demo_id IS NULL)) OR (('Forge Profiler'::text <% name) AND (state = 'published'::text) AND (demo_id IS NULL)))
                           Rows Removed by Index Recheck: 8249
                           Filter: ((search_tsv @@ '''forg'' & ''profil'''::tsquery) OR (name % 'Forge Profiler'::text) OR ('Forge Profiler'::text <% name))
                           Heap Blocks: exact=10003
                           Buffers: shared hit=4217 read=6618 written=4008
                           ->  BitmapOr  (cost=2835.65..2835.65 rows=10942 width=0) (actual time=15.009..15.010 rows=0.00 loops=1)
                                 Buffers: shared hit=199 read=633 written=103
                                 ->  Bitmap Index Scan on idx_products_search_tsv  (cost=0.00..2147.30 rows=1850 width=0) (actual time=3.349..3.349 rows=3015.00 loops=1)
                                       Index Cond: (search_tsv @@ '''forg'' & ''profil'''::tsquery)
                                       Index Searches: 1
                                       Buffers: shared hit=7 read=510 written=52
                                 ->  Bitmap Index Scan on idx_products_name_trgm  (cost=0.00..318.36 rows=1010 width=0) (actual time=7.791..7.791 rows=18702.00 loops=1)
                                       Index Cond: (name % 'Forge Profiler'::text)
                                       Index Searches: 1
                                       Buffers: shared hit=29 read=123 written=51
                                 ->  Bitmap Index Scan on idx_products_name_trgm  (cost=0.00..361.97 rows=8083 width=0) (actual time=3.867..3.867 rows=9011.00 loops=1)
                                       Index Cond: (name %> 'Forge Profiler'::text)
                                       Index Searches: 1
                                       Buffers: shared hit=163
         ->  Index Scan using vendors_pkey on vendors v  (cost=0.14..0.17 rows=1 width=29) (actual time=0.001..0.001 rows=1.00 loops=21)
               Index Cond: (id = p.vendor_id)
               Index Searches: 21
               Buffers: shared hit=42
 Planning:
   Buffers: shared hit=82 read=4
 Planning Time: 1.551 ms
 Execution Time: 207.480 ms
```

---

## 2. Selective Ranked Search (`q = 'Forge Profiler Cloud 10050'`, candidate cap 1000, limit 20)

### Before Indexing

```text
 Limit  (cost=21993.63..21999.61 rows=21 width=182) (actual time=266.013..270.454 rows=21.00 loops=1)
   Buffers: shared hit=13594 read=6538
   ->  Nested Loop  (cost=21993.63..22278.71 rows=1000 width=182) (actual time=266.011..270.450 rows=21.00 loops=1)
         Buffers: shared hit=13594 read=6538
         ->  Limit  (cost=21993.49..22109.95 rows=1000 width=169) (actual time=265.994..270.419 rows=21.00 loops=1)
               Buffers: shared hit=13552 read=6538
               ->  Gather Merge  (cost=21993.49..22583.04 rows=5062 width=169) (actual time=265.990..270.414 rows=21.00 loops=1)
                     Workers Planned: 2
                     Workers Launched: 2
                     Buffers: shared hit=13552 read=6538
                     ->  Sort  (cost=20993.46..20998.74 rows=2109 width=169) (actual time=260.404..260.410 rows=217.67 loops=3)
                           Sort Key: ((((COALESCE(ts_rank_cd(p.search_tsv, '''forg'' & ''profil'' & ''cloud'' & ''10050'''::tsquery), '0'::real))::double precision * '2'::double precision) + (GREATEST(similarity(p.name, 'Forge Profiler Cloud 10050'::text), word_similarity('Forge Profiler Cloud 10050'::text, p.name)))::double precision)) DESC, p.id
                           Sort Method: quicksort  Memory: 245kB
                           Buffers: shared hit=13552 read=6538
                           Worker 0:  Sort Method: quicksort  Memory: 288kB
                           Worker 1:  Sort Method: quicksort  Memory: 285kB
                           ->  Parallel Seq Scan on products p  (cost=0.00..20877.83 rows=2109 width=169) (actual time=8.249..259.831 rows=962.33 loops=3)
                                 Filter: ((demo_id IS NULL) AND (state = 'published'::text) AND ((search_tsv @@ '''forg'' & ''profil'' & ''cloud'' & ''10050'''::tsquery) OR (name % 'Forge Profiler Cloud 10050'::text) OR ('Forge Profiler Cloud 10050'::text <% name)))
                                 Rows Removed by Filter: 32384
                                 Buffers: shared hit=13464 read=6538
         ->  Index Scan using vendors_pkey on vendors v  (cost=0.14..0.17 rows=1 width=29) (actual time=0.001..0.001 rows=1.00 loops=21)
               Index Cond: (id = p.vendor_id)
               Index Searches: 21
               Buffers: shared hit=42
 Planning:
   Buffers: shared hit=192 read=22
 Planning Time: 2.716 ms
 Execution Time: 270.616 ms
```

### After Indexing

```text
 Limit  (cost=15236.57..15236.62 rows=21 width=182) (actual time=146.512..146.519 rows=21.00 loops=1)
   Buffers: shared hit=6679 read=49
   ->  Sort  (cost=15236.57..15239.07 rows=1000 width=182) (actual time=146.511..146.516 rows=21.00 loops=1)
         Sort Key: ((((COALESCE(ts_rank_cd(p.search_tsv, '''forg'' & ''profil'' & ''cloud'' & ''10050'''::tsquery), '0'::real))::double precision * '2'::double precision) + (GREATEST(similarity(p.name, 'Forge Profiler Cloud 10050'::text), word_similarity('Forge Profiler Cloud 10050'::text, p.name)))::double precision)) DESC, p.id
         Sort Method: top-N heapsort  Memory: 30kB
         Buffers: shared hit=6679 read=49
         ->  Hash Join  (cost=15204.18..15209.61 rows=1000 width=182) (actual time=146.145..146.376 rows=1000.00 loops=1)
               Hash Cond: (p.vendor_id = v.id)
               Buffers: shared hit=6679 read=49
               ->  Limit  (cost=15202.35..15204.85 rows=1000 width=169) (actual time=146.129..146.190 rows=1000.00 loops=1)
                     Buffers: shared hit=6678 read=49
                     ->  Sort  (cost=15202.35..15215.01 rows=5062 width=169) (actual time=146.128..146.155 rows=1000.00 loops=1)
                           Sort Key: ((((COALESCE(ts_rank_cd(p.search_tsv, '''forg'' & ''profil'' & ''cloud'' & ''10050'''::tsquery), '0'::real))::double precision * '2'::double precision) + (GREATEST(similarity(p.name, 'Forge Profiler Cloud 10050'::text), word_similarity('Forge Profiler Cloud 10050'::text, p.name)))::double precision)) DESC, p.id
                           Sort Method: top-N heapsort  Memory: 490kB
                           Buffers: shared hit=6678 read=49
                           ->  Bitmap Heap Scan on products p  (cost=3134.93..14924.81 rows=5062 width=169) (actual time=19.678..144.944 rows=2887.00 loops=1)
                                 Recheck Cond: (((search_tsv @@ '''forg'' & ''profil'' & ''cloud'' & ''10050'''::tsquery) AND (state = 'published'::text) AND (demo_id IS NULL)) OR ((name % 'Forge Profiler Cloud 10050'::text) AND (state = 'published'::text) AND (demo_id IS NULL)) OR (('Forge Profiler Cloud 10050'::text <% name) AND (state = 'published'::text) AND (demo_id IS NULL)))
                                 Rows Removed by Index Recheck: 10455
                                 Filter: ((search_tsv @@ '''forg'' & ''profil'' & ''cloud'' & ''10050'''::tsquery) OR (name % 'Forge Profiler Cloud 10050'::text) OR ('Forge Profiler Cloud 10050'::text <% name))
                                 Heap Blocks: exact=5761
                                 Buffers: shared hit=6678 read=49
                                 ->  BitmapOr  (cost=3134.93..3134.93 rows=5063 width=0) (actual time=19.014..19.016 rows=0.00 loops=1)
                                       Buffers: shared hit=917 read=49
                                       ->  Bitmap Index Scan on idx_products_search_tsv  (cost=0.00..2163.98 rows=1 width=0) (actual time=2.180..2.180 rows=0.00 loops=1)
                                             Index Cond: (search_tsv @@ '''forg'' & ''profil'' & ''cloud'' & ''10050'''::tsquery)
                                             Index Searches: 1
                                             Buffers: shared hit=510 read=5
                                       ->  Bitmap Index Scan on idx_products_name_trgm  (cost=0.00..498.24 rows=5052 width=0) (actual time=11.598..11.598 rows=13342.00 loops=1)
                                             Index Cond: (name % 'Forge Profiler Cloud 10050'::text)
                                             Index Searches: 1
                                             Buffers: shared hit=172 read=44
                                       ->  Bitmap Index Scan on idx_products_name_trgm  (cost=0.00..468.91 rows=10 width=0) (actual time=5.234..5.234 rows=246.00 loops=1)
                                             Index Cond: (name %> 'Forge Profiler Cloud 10050'::text)
                                             Index Searches: 1
                                             Buffers: shared hit=235
               ->  Hash  (cost=1.37..1.37 rows=37 width=29) (actual time=0.010..0.011 rows=37.00 loops=1)
                     Buckets: 1024  Batches: 1  Memory Usage: 11kB
                     Buffers: shared hit=1
                     ->  Seq Scan on vendors v  (cost=0.00..1.37 rows=37 width=29) (actual time=0.004..0.006 rows=37.00 loops=1)
                           Buffers: shared hit=1
 Planning:
   Buffers: shared hit=86
 Planning Time: 1.743 ms
 Execution Time: 146.642 ms
```

---

## 3. Facet Counts (`q = 'Forge Profiler'`, `GROUP BY p.category`)

### Before Indexing

```text
 Sort  (cost=21860.36..21860.37 rows=7 width=17) (actual time=194.632..199.658 rows=6.00 loops=1)
   Sort Key: (count(*)) DESC, p.category
   Sort Method: quicksort  Memory: 25kB
   Buffers: shared hit=14770 read=5251
   ->  Finalize GroupAggregate  (cost=21858.12..21860.26 rows=7 width=17) (actual time=194.621..199.650 rows=6.00 loops=1)
         Group Key: p.category
         Buffers: shared hit=14767 read=5251
         ->  Gather Merge  (cost=21858.12..21860.10 rows=17 width=17) (actual time=194.611..199.638 rows=18.00 loops=1)
               Workers Planned: 2
               Workers Launched: 2
               Buffers: shared hit=14767 read=5251
               ->  Sort  (cost=20858.10..20858.12 rows=7 width=17) (actual time=189.778..189.780 rows=6.00 loops=3)
                     Sort Key: p.category
                     Sort Method: quicksort  Memory: 25kB
                     Buffers: shared hit=14767 read=5251
                     Worker 0:  Sort Method: quicksort  Memory: 25kB
                     Worker 1:  Sort Method: quicksort  Memory: 25kB
                     ->  Partial HashAggregate  (cost=20857.93..20858.00 rows=7 width=17) (actual time=189.754..189.756 rows=6.00 loops=3)
                           Group Key: p.category
                           Batches: 1  Memory Usage: 32kB
                           Buffers: shared hit=14751 read=5251
                           Worker 0:  Batches: 1  Memory Usage: 32kB
                           Worker 1:  Batches: 1  Memory Usage: 32kB
                           ->  Parallel Seq Scan on products p  (cost=0.00..20835.65 rows=4456 width=9) (actual time=2.252..189.014 rows=3484.33 loops=3)
                                 Filter: ((demo_id IS NULL) AND (state = 'published'::text) AND ((search_tsv @@ '''forg'' & ''profil'''::tsquery) OR (name % 'Forge Profiler'::text) OR ('Forge Profiler'::text <% name)))
                                 Rows Removed by Filter: 29862
                                 Buffers: shared hit=14751 read=5251
 Planning:
   Buffers: shared hit=31 read=3
 Planning Time: 1.608 ms
 Execution Time: 199.727 ms
```

### After Indexing

```text
 Sort  (cost=20582.38..20582.40 rows=7 width=17) (actual time=124.337..124.340 rows=6.00 loops=1)
   Sort Key: (count(*)) DESC, p.category
   Sort Method: quicksort  Memory: 25kB
   Buffers: shared hit=10835
   ->  HashAggregate  (cost=20582.21..20582.28 rows=7 width=17) (actual time=124.327..124.331 rows=6.00 loops=1)
         Group Key: p.category
         Batches: 1  Memory Usage: 32kB
         Buffers: shared hit=10835
         ->  Bitmap Heap Scan on products p  (cost=2835.65..20528.74 rows=10694 width=9) (actual time=15.183..123.196 rows=10453.00 loops=1)
               Recheck Cond: (((search_tsv @@ '''forg'' & ''profil'''::tsquery) AND (state = 'published'::text) AND (demo_id IS NULL)) OR ((name % 'Forge Profiler'::text) AND (state = 'published'::text) AND (demo_id IS NULL)) OR (('Forge Profiler'::text <% name) AND (state = 'published'::text) AND (demo_id IS NULL)))
               Rows Removed by Index Recheck: 8249
               Filter: ((search_tsv @@ '''forg'' & ''profil'''::tsquery) OR (name % 'Forge Profiler'::text) OR ('Forge Profiler'::text <% name))
               Heap Blocks: exact=10003
               Buffers: shared hit=10835
               ->  BitmapOr  (cost=2835.65..2835.65 rows=10942 width=0) (actual time=14.126..14.128 rows=0.00 loops=1)
                     Buffers: shared hit=832
                     ->  Bitmap Index Scan on idx_products_search_tsv  (cost=0.00..2147.30 rows=1850 width=0) (actual time=2.073..2.073 rows=3015.00 loops=1)
                           Index Cond: (search_tsv @@ '''forg'' & ''profil'''::tsquery)
                           Index Searches: 1
                           Buffers: shared hit=517
                     ->  Bitmap Index Scan on idx_products_name_trgm  (cost=0.00..318.36 rows=1010 width=0) (actual time=7.675..7.675 rows=18702.00 loops=1)
                           Index Cond: (name % 'Forge Profiler'::text)
                           Index Searches: 1
                           Buffers: shared hit=152
                     ->  Bitmap Index Scan on idx_products_name_trgm  (cost=0.00..361.97 rows=8083 width=0) (actual time=4.376..4.376 rows=9011.00 loops=1)
                           Index Cond: (name %> 'Forge Profiler'::text)
                           Index Searches: 1
                           Buffers: shared hit=163
 Planning:
   Buffers: shared hit=53
 Planning Time: 1.200 ms
 Execution Time: 124.541 ms
```

---

## 4. Price-Sorted Search (`q = 'Forge Profiler'`, `sort = price_asc`, candidate cap 1000, limit 20)

### Before Indexing

```text
 Limit  (cost=28938.80..28938.85 rows=21 width=190) (actual time=226.163..229.130 rows=21.00 loops=1)
   Buffers: shared hit=19455 read=6635 written=796
   ->  Sort  (cost=28938.80..28941.30 rows=1000 width=190) (actual time=226.162..229.128 rows=21.00 loops=1)
         Sort Key: (COALESCE(pt.unit_price_amount, '9223372036854775807'::bigint)), p.id
         Sort Method: top-N heapsort  Memory: 34kB
         Buffers: shared hit=19455 read=6635 written=796
         ->  Nested Loop  (cost=22169.67..28911.84 rows=1000 width=190) (actual time=214.741..228.918 rows=1000.00 loops=1)
               Buffers: shared hit=19455 read=6635 written=796
               ->  Nested Loop Left Join  (cost=22169.53..28743.08 rows=1000 width=177) (actual time=214.731..228.316 rows=1000.00 loops=1)
                     Buffers: shared hit=17455 read=6635 written=796
                     ->  Limit  (cost=22169.11..22285.58 rows=1000 width=169) (actual time=214.620..217.914 rows=1000.00 loops=1)
                           Buffers: shared hit=14938 read=5152 written=60
                           ->  Gather Merge  (cost=22169.11..23414.60 rows=10694 width=169) (actual time=214.618..217.875 rows=1000.00 loops=1)
                                 Workers Planned: 2
                                 Workers Launched: 2
                                 Buffers: shared hit=14938 read=5152 written=60
                                 ->  Sort  (cost=21169.09..21180.23 rows=4456 width=169) (actual time=209.897..209.964 rows=521.00 loops=3)
                                       Sort Key: ((((COALESCE(ts_rank_cd(p.search_tsv, '''forg'' & ''profil'''::tsquery), '0'::real))::double precision * '2'::double precision) + (GREATEST(similarity(p.name, 'Forge Profiler'::text), word_similarity('Forge Profiler'::text, p.name)))::double precision)) DESC, p.id
                                       Sort Method: top-N heapsort  Memory: 488kB
                                       Buffers: shared hit=14938 read=5152 written=60
                                       Worker 0:  Sort Method: top-N heapsort  Memory: 487kB
                                       Worker 1:  Sort Method: top-N heapsort  Memory: 483kB
                                       ->  Parallel Seq Scan on products p  (cost=0.00..20924.77 rows=4456 width=169) (actual time=2.292..207.701 rows=3484.33 loops=3)
                                             Filter: ((demo_id IS NULL) AND (state = 'published'::text) AND ((search_tsv @@ '''forg'' & ''profil'''::tsquery) OR (name % 'Forge Profiler'::text) OR ('Forge Profiler'::text <% name)))
                                             Rows Removed by Filter: 29862
                                             Buffers: shared hit=14850 read=5152 written=60
                     ->  Limit  (cost=0.42..6.44 rows=1 width=12) (actual time=0.010..0.010 rows=1.00 loops=1000)
                           Buffers: shared hit=2517 read=1483 written=736
                           ->  Index Scan using price_tiers_price_version_id_min_qty_key on price_tiers pt  (cost=0.42..12.45 rows=2 width=12) (actual time=0.010..0.010 rows=1.00 loops=1000)
                                 Index Cond: (price_version_id = p.active_price_version_id)
                                 Index Searches: 1000
                                 Buffers: shared hit=2517 read=1483 written=736
               ->  Index Scan using vendors_pkey on vendors v  (cost=0.14..0.17 rows=1 width=29) (actual time=0.000..0.000 rows=1.00 loops=1000)
                     Index Cond: (id = p.vendor_id)
                     Index Searches: 1000
                     Buffers: shared hit=2000
 Planning:
   Buffers: shared hit=65 read=2
 Planning Time: 1.941 ms
 Execution Time: 229.170 ms
```

### After Indexing

```text
 Limit  (cost=27984.68..27984.74 rows=21 width=190) (actual time=192.012..192.017 rows=21.00 loops=1)
   Buffers: shared hit=16596 read=239 written=85
   ->  Sort  (cost=27984.68..27987.18 rows=1000 width=190) (actual time=192.011..192.015 rows=21.00 loops=1)
         Sort Key: (COALESCE(pt.unit_price_amount, '9223372036854775807'::bigint)), p.id
         Sort Method: top-N heapsort  Memory: 34kB
         Buffers: shared hit=16596 read=239 written=85
         ->  Nested Loop  (cost=21329.52..27957.72 rows=1000 width=190) (actual time=188.621..191.825 rows=1000.00 loops=1)
               Buffers: shared hit=16596 read=239 written=85
               ->  Nested Loop Left Join  (cost=21329.38..27788.96 rows=1000 width=177) (actual time=188.608..191.362 rows=1000.00 loops=1)
                     Buffers: shared hit=14596 read=239 written=85
                     ->  Limit  (cost=21328.96..21331.46 rows=1000 width=169) (actual time=188.561..188.695 rows=1000.00 loops=1)
                           Buffers: shared hit=10596 read=239 written=85
                           ->  Sort  (cost=21328.96..21355.70 rows=10694 width=169) (actual time=188.560..188.661 rows=1000.00 loops=1)
                                 Sort Key: ((((COALESCE(ts_rank_cd(p.search_tsv, '''forg'' & ''profil'''::tsquery), '0'::real))::double precision * '2'::double precision) + (GREATEST(similarity(p.name, 'Forge Profiler'::text), word_similarity('Forge Profiler'::text, p.name)))::double precision)) DESC, p.id
                                 Sort Method: top-N heapsort  Memory: 482kB
                                 Buffers: shared hit=10596 read=239 written=85
                                 ->  Bitmap Heap Scan on products p  (cost=2835.65..20742.62 rows=10694 width=169) (actual time=15.156..184.858 rows=10453.00 loops=1)
                                       Recheck Cond: (((search_tsv @@ '''forg'' & ''profil'''::tsquery) AND (state = 'published'::text) AND (demo_id IS NULL)) OR ((name % 'Forge Profiler'::text) AND (state = 'published'::text) AND (demo_id IS NULL)) OR (('Forge Profiler'::text <% name) AND (state = 'published'::text) AND (demo_id IS NULL)))
                                       Rows Removed by Index Recheck: 8249
                                       Filter: ((search_tsv @@ '''forg'' & ''profil'''::tsquery) OR (name % 'Forge Profiler'::text) OR ('Forge Profiler'::text <% name))
                                       Heap Blocks: exact=10003
                                       Buffers: shared hit=10596 read=239 written=85
                                       ->  BitmapOr  (cost=2835.65..2835.65 rows=10942 width=0) (actual time=14.210..14.211 rows=0.00 loops=1)
                                             Buffers: shared hit=593 read=239 written=85
                                             ->  Bitmap Index Scan on idx_products_search_tsv  (cost=0.00..2147.30 rows=1850 width=0) (actual time=2.916..2.916 rows=3015.00 loops=1)
                                                   Index Cond: (search_tsv @@ '''forg'' & ''profil'''::tsquery)
                                                   Index Searches: 1
                                                   Buffers: shared hit=278 read=239 written=85
                                             ->  Bitmap Index Scan on idx_products_name_trgm  (cost=0.00..318.36 rows=1010 width=0) (actual time=7.604..7.604 rows=18702.00 loops=1)
                                                   Index Cond: (name % 'Forge Profiler'::text)
                                                   Index Searches: 1
                                                   Buffers: shared hit=152
                                             ->  Bitmap Index Scan on idx_products_name_trgm  (cost=0.00..361.97 rows=8083 width=0) (actual time=3.687..3.687 rows=9011.00 loops=1)
                                                   Index Cond: (name %> 'Forge Profiler'::text)
                                                   Index Searches: 1
                                                   Buffers: shared hit=163
                     ->  Limit  (cost=0.42..6.44 rows=1 width=12) (actual time=0.002..0.002 rows=1.00 loops=1000)
                           Buffers: shared hit=4000
                           ->  Index Scan using price_tiers_price_version_id_min_qty_key on price_tiers pt  (cost=0.42..12.45 rows=2 width=12) (actual time=0.002..0.002 rows=1.00 loops=1000)
                                 Index Cond: (price_version_id = p.active_price_version_id)
                                 Index Searches: 1000
                                 Buffers: shared hit=4000
               ->  Index Scan using vendors_pkey on vendors v  (cost=0.14..0.17 rows=1 width=29) (actual time=0.000..0.000 rows=1.00 loops=1000)
                     Index Cond: (id = p.vendor_id)
                     Index Searches: 1000
                     Buffers: shared hit=2000
 Planning:
   Buffers: shared hit=54 read=1 written=1
 Planning Time: 1.403 ms
 Execution Time: 192.070 ms
```
