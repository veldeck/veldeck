use axum::Json;
use axum::extract::FromRequestParts;
use axum::http::header::{AUTHORIZATION, COOKIE, HOST, ORIGIN};
use axum::http::request::Parts;
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use veldeck_core::CoreError;
use veldeck_core::crypto::ct_eq_str;
use veldeck_core::models::User;

use crate::state::AppState;

pub const SESSION_COOKIE_NAME: &str = "veldeck_session";

#[derive(Debug, Serialize)]
pub struct ApiErrorEnvelope {
    pub code: &'static str,
    pub message: String,
}

pub struct ApiError(pub CoreError);

impl From<CoreError> for ApiError {
    fn from(value: CoreError) -> Self {
        Self(value)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match &self.0 {
            CoreError::Validation(_) => StatusCode::BAD_REQUEST,
            CoreError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            CoreError::Forbidden(_) | CoreError::CapabilityDenied(_) => StatusCode::FORBIDDEN,
            CoreError::NotFound(_) => StatusCode::NOT_FOUND,
            CoreError::Conflict(_) => StatusCode::CONFLICT,
            CoreError::NodeOffline(_) => StatusCode::SERVICE_UNAVAILABLE,
            CoreError::Upstream(_) | CoreError::Wire(_) => StatusCode::BAD_GATEWAY,
            CoreError::Crypto(_)
            | CoreError::Database(_)
            | CoreError::Migration(_)
            | CoreError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        let body = ApiErrorEnvelope {
            code: self.0.api_code(),
            message: self.0.public_message(),
        };
        (status, Json(body)).into_response()
    }
}

/// Authenticated caller extracted from either Bearer token or HttpOnly session cookie.
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user: User,
    pub raw_session_token: Option<String>,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        // 1. Check Authorization: Bearer <token>
        if let Some(auth_val) = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            && let Some(token) = auth_val.strip_prefix("Bearer ")
        {
            let token = token.trim();
            if let Some(local_tok) = &state.local_bearer_token
                && ct_eq_str(token, local_tok)
            {
                return Ok(AuthUser {
                    user: User {
                        id: "local-desktop".into(),
                        username: "local".into(),
                        role: "admin".into(),
                        created_at: 0,
                    },
                    raw_session_token: None,
                });
            }
            let user = state.nodes.db.get_user_by_session_token(token).await?;
            return Ok(AuthUser {
                user,
                raw_session_token: Some(token.to_string()),
            });
        }

        // 1b. Desktop Local Mode WebSocket fallback via query parameters.
        if let Some(query) = parts.uri.query() {
            if let Some(local_tok) = &state.local_bearer_token
                && let Some(token) = extract_query_param(query, "local_token")
                && ct_eq_str(token, local_tok)
            {
                return Ok(AuthUser {
                    user: User {
                        id: "local-desktop".into(),
                        username: "local".into(),
                        role: "admin".into(),
                        created_at: 0,
                    },
                    raw_session_token: None,
                });
            }

            if state.desktop_local_mode
                && let Some(token) = extract_query_param(query, "token")
            {
                let user = state.nodes.db.get_user_by_session_token(token).await?;
                return Ok(AuthUser {
                    user,
                    raw_session_token: Some(token.to_string()),
                });
            }
        }

        // 2. Check HttpOnly session cookie + CSRF Origin validation on mutating requests.
        if let Some(cookie_hdr) = parts.headers.get(COOKIE).and_then(|v| v.to_str().ok())
            && let Some(token) = extract_cookie(cookie_hdr, SESSION_COOKIE_NAME)
        {
            if is_mutating(&parts.method) {
                validate_same_origin(parts)?;
            }
            let user = state.nodes.db.get_user_by_session_token(token).await?;
            return Ok(AuthUser {
                user,
                raw_session_token: Some(token.to_string()),
            });
        }

        Err(ApiError(CoreError::Unauthorized(
            "authentication required".into(),
        )))
    }
}

pub fn extract_cookie<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    for part in header.split(';') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=')
            && k.trim() == name
        {
            let val = v.trim();
            if !val.is_empty() {
                return Some(val);
            }
        }
    }
    None
}

fn extract_query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
            && !v.is_empty()
        {
            return Some(v);
        }
    }
    None
}

fn is_mutating(method: &Method) -> bool {
    matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    )
}

fn validate_same_origin(parts: &Parts) -> Result<(), ApiError> {
    let Some(origin) = parts.headers.get(ORIGIN).and_then(|v| v.to_str().ok()) else {
        return Ok(());
    };
    let Some(host) = parts.headers.get(HOST).and_then(|v| v.to_str().ok()) else {
        return Err(ApiError(CoreError::Forbidden("missing Host header".into())));
    };
    let origin_host = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
        .unwrap_or(origin)
        .trim_end_matches('/');
    if !origin_host.eq_ignore_ascii_case(host) {
        return Err(ApiError(CoreError::Forbidden(
            "cross-origin request blocked".into(),
        )));
    }
    Ok(())
}
