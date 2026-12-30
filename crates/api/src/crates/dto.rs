use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::catalog::{MoneyDto, PageInfoDto, PriceTierDto};

#[derive(Debug, Deserialize)]
pub struct CreateCrateRequest {
    pub product_id: Uuid,
    pub min_seats: u32,
    pub max_seats: u32,
    pub duration_hours: u32,
}

#[derive(Debug, Deserialize)]
pub struct ListCratesQuery {
    pub cursor: Option<String>,
    pub limit: Option<i64>,
    pub state: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrateSummaryDto {
    pub id: Uuid,
    pub code: String,
    pub product_id: Uuid,
    pub product_name: String,
    pub price_version_id: Uuid,
    pub host_id: Uuid,
    pub min_seats: i32,
    pub max_seats: i32,
    pub authorized_seats: i64,
    pub current_unit_price: MoneyDto,
    pub promised_max_unit_price: MoneyDto,
    pub state: String,
    pub version: i32,
    pub expires_at: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CratePreviewDto {
    pub id: Uuid,
    pub code: String,
    pub product_id: Uuid,
    pub product_name: String,
    pub vendor_name: String,
    pub min_seats: i32,
    pub max_seats: i32,
    pub authorized_seats: i64,
    pub current_unit_price: MoneyDto,
    pub promised_max_unit_price: MoneyDto,
    pub state: String,
    pub version: i32,
    pub expires_at: String,
    pub tiers: Vec<PriceTierDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrateSeatDto {
    pub id: Uuid,
    pub crate_id: Uuid,
    pub user_id: Uuid,
    pub payment_id: Uuid,
    pub payment_state: String,
    pub authorized_amount: MoneyDto,
    pub captured_amount: Option<MoneyDto>,
    pub joined_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrateDetailDto {
    pub id: Uuid,
    pub code: String,
    pub product_id: Uuid,
    pub product_name: String,
    pub price_version_id: Uuid,
    pub host_id: Uuid,
    pub min_seats: i32,
    pub max_seats: i32,
    pub authorized_seats: i64,
    pub current_unit_price: MoneyDto,
    pub promised_max_unit_price: MoneyDto,
    pub state: String,
    pub version: i32,
    pub expires_at: String,
    pub created_at: String,
    pub tiers: Vec<PriceTierDto>,
    pub seats: Vec<CrateSeatDto>,
}

#[derive(Debug, Serialize)]
pub struct CratePageDto {
    pub items: Vec<CrateSummaryDto>,
    pub page: PageInfoDto,
}

#[derive(Debug, Deserialize)]
pub struct JoinCrateRequest {
    pub payment_method_token: String,
}

#[derive(Debug, Serialize)]
pub struct JoinCrateResponseDto {
    #[serde(rename = "crate")]
    pub crate_summary: CrateSummaryDto,
    pub seat: CrateSeatDto,
    pub order_id: Uuid,
    pub payment_id: Uuid,
}
