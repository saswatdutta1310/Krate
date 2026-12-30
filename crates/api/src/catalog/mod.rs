pub mod public;
pub mod search;
pub mod vendor;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoneyDto {
    pub amount: i64,
    pub currency: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceTierDto {
    pub id: Uuid,
    pub min_qty: i32,
    pub unit_price: MoneyDto,
}

#[derive(Debug, Clone, Serialize)]
pub struct PriceVersionDto {
    pub id: Uuid,
    pub version: i32,
    pub state: String,
    pub published_at: Option<String>,
    pub tiers: Vec<PriceTierDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProductSummaryDto {
    pub id: Uuid,
    pub vendor_id: Uuid,
    pub vendor_name: String,
    pub slug: String,
    pub name: String,
    pub summary: String,
    pub category: String,
    pub state: String,
    pub version: i32,
    pub active_price_version: Option<PriceVersionDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProductDetailDto {
    pub id: Uuid,
    pub vendor_id: Uuid,
    pub vendor_name: String,
    pub slug: String,
    pub name: String,
    pub summary: String,
    pub description: String,
    pub category: String,
    pub state: String,
    pub version: i32,
    pub available_keys: i64,
    pub active_price_version: Option<PriceVersionDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PageInfoDto {
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProductPageDto {
    pub items: Vec<ProductSummaryDto>,
    pub page: PageInfoDto,
}

#[derive(Debug, Clone, Serialize)]
pub struct FacetCountDto {
    pub value: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchFacetsDto {
    pub categories: Vec<FacetCountDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchPageDto {
    pub items: Vec<ProductSummaryDto>,
    pub page: PageInfoDto,
    pub facets: SearchFacetsDto,
}
