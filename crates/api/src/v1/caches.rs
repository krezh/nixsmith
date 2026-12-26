use axum::Json;
use axum::extract::State;
use nixsmith_core::views::CacheDetails;

use super::viewer::Viewer;
use crate::error::ApiError;
use crate::state::ApiState;

/// By name.
pub async fn list(
    State(state): State<ApiState>,
    viewer: Viewer,
) -> Result<Json<Vec<CacheDetails>>, ApiError> {
    let sizes = state.database.cache_sizes().await?;
    let mut pushed = state.database.pushed_names().await?;
    let served = state.caches.borrow();
    let notes = state.cache_notes.borrow();
    let visible = notes
        .iter()
        .filter(|(_, note)| note.public || !viewer.only_public());
    let caches = visible.map(|(name, note)| {
        let cache = served.get(name);
        let keys = cache.map(|cache| cache.trusted_keys.iter());
        CacheDetails {
            name: name.0.clone(),
            url: format!("{}/cache/{}", state.public_url, name.0),
            public: note.public,
            public_keys: keys
                .into_iter()
                .flatten()
                .map(|key| key.public().to_string())
                .collect(),
            size: sizes.get(name).copied().unwrap_or_default(),
            max_size: note.max_size.clone(),
            max_age: note.max_age.clone(),
            is_served: cache.is_some(),
            problem: note.problem.clone().filter(|_| !viewer.only_public()),
            pushed: pushed.remove(name).unwrap_or_default(),
        }
    });
    Ok(Json(caches.collect()))
}
