use crate::state::AppState;
use axum::Router;

pub mod accounting;
pub mod common;
pub mod crm;
pub mod files;
pub mod fulfillment;
pub mod merchant;
pub mod orders;
pub mod platform;
pub mod pos;
pub mod purchasing;
pub mod reports;
pub mod returns;
pub mod storefront;
pub mod supplier;
pub mod wms;

pub fn routes() -> Router<AppState> {
    Router::new().merge(platform::routes()).merge(orders::routes()).merge(merchant::routes()).merge(pos::routes()).merge(wms::routes()).merge(crm::routes()).merge(accounting::routes()).merge(reports::routes()).merge(files::routes()).merge(purchasing::routes()).merge(returns::routes()).merge(supplier::routes()).merge(storefront::routes())
}
