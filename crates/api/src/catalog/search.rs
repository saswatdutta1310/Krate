use axum::extract::{Query, State};
use axum::Json;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::error::ApiError;
use crate::state::AppState;

use super::vendor::load_price_version;
use super::{PageInfoDto, ProductPageDto, ProductSummaryDto};

const SEARCH_CANDIDATE_CAP: i64 = 1000;
const CURSOR_VERSION: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchSort {
    Relevance,
}

impl SearchSort {
    fn as_str(self) -> &'static str {
        match self {
            Self::Relevance => "relevance",
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub q: Option<String>,
    pub category: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SearchCursor {
    v: u8,
    query_hash: String,
    sort: SearchSort,
    rank_score: Option<f64>,
    id: Uuid,
}

fn compute_query_hash(q: &str, category: Option<&str>, sort: SearchSort) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"search-cursor-v1\n");
    hasher.update(q.as_bytes());
    hasher.update(b"\n");
    if let Some(cat) = category {
        hasher.update(cat.as_bytes());
    }
    hasher.update(b"\n");
    hasher.update(sort.as_str().as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn encode_cursor(cursor: &SearchCursor) -> Result<String, ApiError> {
    let bytes =
        serde_json::to_vec(cursor).map_err(|_| ApiError::internal("failed to encode cursor"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn decode_cursor(
    raw: &str,
    expected_hash: &str,
    expected_sort: SearchSort,
) -> Result<SearchCursor, ApiError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(raw)
        .map_err(|_| ApiError::bad_request("INVALID_CURSOR", "Invalid pagination cursor."))?;
    let cursor: SearchCursor = serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::bad_request("INVALID_CURSOR", "Invalid pagination cursor."))?;

    if cursor.v != CURSOR_VERSION {
        return Err(ApiError::bad_request(
            "INVALID_CURSOR",
            "Invalid pagination cursor.",
        ));
    }
    if cursor.query_hash != expected_hash || cursor.sort != expected_sort {
        return Err(ApiError::bad_request(
            "INVALID_CURSOR",
            "Pagination cursor does not match the current query or sort.",
        ));
    }
    match cursor.rank_score {
        Some(score) if score.is_finite() => {}
        _ => {
            return Err(ApiError::bad_request(
                "INVALID_CURSOR",
                "Invalid pagination cursor.",
            ));
        }
    }

    Ok(cursor)
}

async fn build_search_page(
    pool: &PgPool,
    rows: Vec<sqlx::postgres::PgRow>,
    limit: i64,
    query_hash: &str,
    sort: SearchSort,
) -> Result<ProductPageDto, ApiError> {
    let has_more = rows.len() as i64 > limit;
    let mut items = Vec::new();
    let mut last_rank_score: Option<f64> = None;

    for row in rows.into_iter().take(limit as usize) {
        let pv_id: Option<Uuid> = row
            .try_get("active_price_version_id")
            .map_err(|_| ApiError::internal("invalid search row"))?;
        let active_price_version = match pv_id {
            Some(id) => Some(load_price_version(pool, id).await?),
            None => None,
        };
        last_rank_score = Some(
            row.try_get("rank_score")
                .map_err(|_| ApiError::internal("invalid search row"))?,
        );
        items.push(ProductSummaryDto {
            id: row
                .try_get("id")
                .map_err(|_| ApiError::internal("invalid search row"))?,
            vendor_id: row
                .try_get("vendor_id")
                .map_err(|_| ApiError::internal("invalid search row"))?,
            vendor_name: row
                .try_get("vendor_name")
                .map_err(|_| ApiError::internal("invalid search row"))?,
            slug: row
                .try_get("slug")
                .map_err(|_| ApiError::internal("invalid search row"))?,
            name: row
                .try_get("name")
                .map_err(|_| ApiError::internal("invalid search row"))?,
            summary: row
                .try_get("summary")
                .map_err(|_| ApiError::internal("invalid search row"))?,
            category: row
                .try_get("category")
                .map_err(|_| ApiError::internal("invalid search row"))?,
            state: row
                .try_get("state")
                .map_err(|_| ApiError::internal("invalid search row"))?,
            version: row
                .try_get("version")
                .map_err(|_| ApiError::internal("invalid search row"))?,
            active_price_version,
        });
    }

    let next_cursor = if has_more {
        match items.last() {
            Some(last) => Some(encode_cursor(&SearchCursor {
                v: CURSOR_VERSION,
                query_hash: query_hash.to_string(),
                sort,
                rank_score: last_rank_score,
                id: last.id,
            })?),
            None => None,
        }
    } else {
        None
    };

    Ok(ProductPageDto {
        items,
        page: PageInfoDto {
            next_cursor,
            has_more,
        },
    })
}

pub async fn search_products(
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<ProductPageDto>, ApiError> {
    let q = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ApiError::unprocessable("INVALID_QUERY", "Search query 'q' is required.", vec![])
        })?;

    let category = query
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let sort = SearchSort::Relevance;
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    let query_hash = compute_query_hash(q, category, sort);

    let decoded_cursor = query
        .cursor
        .as_deref()
        .map(|raw| decode_cursor(raw, &query_hash, sort))
        .transpose()?;

    let (cursor_rank, cursor_id) = match &decoded_cursor {
        Some(c) => (c.rank_score, Some(c.id)),
        None => (None, None),
    };

    let rows = sqlx::query(
        "WITH tsq AS (
             SELECT websearch_to_tsquery('english', $1) AS query
         ),
         ranked_candidates AS (
             SELECT p.id,
                    p.vendor_id,
                    p.slug,
                    p.name,
                    p.summary,
                    p.category,
                    p.state,
                    p.version,
                    p.active_price_version_id,
                    (
                        COALESCE(ts_rank_cd(p.search_tsv, tsq.query), 0.0)::double precision * 2.0
                        + GREATEST(similarity(p.name, $1), word_similarity($1, p.name))::double precision
                    ) AS rank_score
             FROM products p, tsq
             WHERE p.state = 'published'
               AND p.demo_id IS NULL
               AND (p.search_tsv @@ tsq.query OR p.name % $1 OR $1 <% p.name)
               AND ($2::text IS NULL OR p.category = $2)
             ORDER BY rank_score DESC, p.id ASC
             LIMIT $3
         )
         SELECT c.id, c.vendor_id, v.name AS vendor_name, c.slug, c.name, c.summary,
                c.category, c.state, c.version, c.active_price_version_id,
                c.rank_score
         FROM ranked_candidates c
         JOIN vendors v ON v.id = c.vendor_id
         WHERE (
             $4::double precision IS NULL
             OR c.rank_score < $4
             OR (c.rank_score = $4 AND c.id > $5)
         )
         ORDER BY c.rank_score DESC, c.id ASC
         LIMIT $6",
    )
    .bind(q)
    .bind(category)
    .bind(SEARCH_CANDIDATE_CAP)
    .bind(cursor_rank)
    .bind(cursor_id)
    .bind(limit + 1)
    .fetch_all(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to search products"))?;

    let page = build_search_page(&state.pool, rows, limit, &query_hash, sort).await?;
    Ok(Json(page))
}

#[cfg(test)]
mod tests {
    use super::{
        compute_query_hash, decode_cursor, encode_cursor, SearchCursor, SearchSort, CURSOR_VERSION,
    };
    use uuid::Uuid;

    #[test]
    fn cursor_binds_to_query_and_category() {
        let id = Uuid::new_v4();
        let hash = compute_query_hash("profiler", Some("cli-tools"), SearchSort::Relevance);
        let token = encode_cursor(&SearchCursor {
            v: CURSOR_VERSION,
            query_hash: hash.clone(),
            sort: SearchSort::Relevance,
            rank_score: Some(1.25),
            id,
        })
        .expect("encode");

        let decoded = decode_cursor(&token, &hash, SearchSort::Relevance).expect("valid cursor");
        assert_eq!(decoded.id, id);
        assert_eq!(decoded.rank_score, Some(1.25));

        let other_query_hash =
            compute_query_hash("debugger", Some("cli-tools"), SearchSort::Relevance);
        assert!(decode_cursor(&token, &other_query_hash, SearchSort::Relevance).is_err());

        let other_cat_hash = compute_query_hash("profiler", None, SearchSort::Relevance);
        assert!(decode_cursor(&token, &other_cat_hash, SearchSort::Relevance).is_err());
    }
}
