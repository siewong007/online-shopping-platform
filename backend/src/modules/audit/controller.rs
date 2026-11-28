use axum::{
    Json,
    extract::{Query, State},
};

use crate::{
    app_state::AppState,
    error,
    modules::{auth::model::AdminIdentity, permissions},
};

use super::{dto::AuditEventQuery, model::AuditEvent, service};

pub async fn admin_audit_events(
    State(state): State<AppState>,
    identity: AdminIdentity,
    Query(query): Query<AuditEventQuery>,
) -> Result<Json<Vec<AuditEvent>>, error::HttpError> {
    permissions::service::ensure_permission(
        &state.pool,
        &identity,
        permissions::model::ADMIN_PERMISSIONS_PAGE,
        permissions::model::PermissionAction::Read,
        "audit event",
    )
    .await?;

    service::fetch_audit_events(&state.pool, query.limit, query.before)
        .await
        .map(Json)
        .map_err(|error| error::map_admin_query_error("admin audit events query failed", error))
}
