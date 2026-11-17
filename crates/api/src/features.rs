//! The feature pages (`backend::features`), for `ui::pages::features`.
//! Anyone may read them, signed in or not.

use dioxus::prelude::*;

use models::feature::{Feature, FeatureInfo};

/// Every feature, in the index's order.
#[get("/api/features")]
pub async fn features() -> Result<Vec<FeatureInfo>> {
    Ok(backend::features::features())
}

/// The feature at `/features/<slug>`; `None` if there's no such feature.
#[get("/api/features/{slug}")]
pub async fn feature(slug: String) -> Result<Option<Feature>> {
    Ok(backend::features::feature(&slug))
}
