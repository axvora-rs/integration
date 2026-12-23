use axvora::{
    axum::{self, extract::{Path, State}, http::StatusCode, response::{IntoResponse, Response}, routing::get, Json, Router},
    HttpService, RouteContract, Service, ServiceDescriptor, ServiceId,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct @TYPE@Record { pub id: @ID@, pub name: String }

#[derive(Debug, Deserialize)]
struct @TYPE@Input { name: String }

@REPOSITORY@
#[derive(Default)]
pub struct @TYPE@Resource { repository: Repository }

#[async_trait::async_trait]
impl Service for @TYPE@Resource {
@START@
    fn descriptor(&self) -> ServiceDescriptor {
        let id = ServiceId::new("@NAME@").unwrap_or_else(|error| panic!("generated service id is valid: {error}"));
        let mut descriptor = ServiceDescriptor::new(id, env!("CARGO_PKG_VERSION"));
        descriptor.routes.extend([
            RouteContract { method: "GET".to_owned(), path: "/@NAME@".to_owned() },
            RouteContract { method: "POST".to_owned(), path: "/@NAME@".to_owned() },
            RouteContract { method: "GET".to_owned(), path: "/@NAME@/{id}".to_owned() },
            RouteContract { method: "PUT".to_owned(), path: "/@NAME@/{id}".to_owned() },
            RouteContract { method: "DELETE".to_owned(), path: "/@NAME@/{id}".to_owned() },
        ]);
        descriptor
    }
}

impl HttpService for @TYPE@Resource {
    fn router(&self) -> Router {
        Router::new()
            .route("/@NAME@", get(list).post(create))
            .route("/@NAME@/{id}", get(read).put(update).delete(delete))
            .with_state(self.repository.clone())
    }
}

async fn list(State(repository): State<Repository>) -> Response {
    match repository.list() {
        Ok(records) => Json(records).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn read(Path(id): Path<@ID@>, State(repository): State<Repository>) -> Response {
    match repository.get(id) {
        Ok(Some(record)) => Json(record).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn create(State(repository): State<Repository>, input: Result<Json<@TYPE@Input>, axum::extract::rejection::JsonRejection>) -> Response {
    let Json(input) = match input {
        Ok(input) => input,
        Err(_) => return (StatusCode::BAD_REQUEST, Json(json!({"error":"invalid_json"}))).into_response(),
    };
    let name = match validate_name(&input.name) {
        Ok(name) => name,
        Err(error) => return (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": error}))).into_response(),
    };
    match repository.create(name) {
        Ok(record) => (StatusCode::CREATED, Json(record)).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn update(Path(id): Path<@ID@>, State(repository): State<Repository>, input: Result<Json<@TYPE@Input>, axum::extract::rejection::JsonRejection>) -> Response {
    let Json(input) = match input {
        Ok(input) => input,
        Err(_) => return (StatusCode::BAD_REQUEST, Json(json!({"error":"invalid_json"}))).into_response(),
    };
    let name = match validate_name(&input.name) {
        Ok(name) => name,
        Err(error) => return (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": error}))).into_response(),
    };
    match repository.update(id, name) {
        Ok(Some(record)) => Json(record).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn delete(Path(id): Path<@ID@>, State(repository): State<Repository>) -> Response {
    match repository.delete(id) {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn validate_name(name: &str) -> Result<String, &'static str> {
    let name = name.trim();
    if name.is_empty() { return Err("name is required") }
    if name.chars().count() > 120 { return Err("name must contain at most 120 characters") }
    if name.chars().any(char::is_control) { return Err("name cannot contain control characters") }
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::axum::{body::{Body, to_bytes}, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn resource_crud() -> Result<(), Box<dyn std::error::Error>> {
        @ROUTER@
        for (method, path, body, expected) in [
            ("POST", "/@NAME@", r#"{"name":" "}"#, 422),
            ("POST", "/@NAME@", r#"{"name":"Before"}"#, 201),
            ("GET", "/@NAME@/1", "", 200),
            ("PUT", "/@NAME@/1", r#"{"name":"After"}"#, 200),
            ("GET", "/@NAME@", "", 200),
            ("DELETE", "/@NAME@/1", "", 204),
            ("GET", "/@NAME@/1", "", 404),
        ] {
            let request = Request::builder().method(method).uri(path)
                .header("content-type","application/json").body(Body::from(body))?;
            let response = app.clone().oneshot(request).await?;
            assert_eq!(response.status(), expected, "{method} {path}");
            if method == "GET" && path == "/@NAME@" {
                let bytes = to_bytes(response.into_body(), 4096).await?;
                let rows: serde_json::Value = serde_json::from_slice(&bytes)?;
                assert_eq!(rows, serde_json::json!([{"id":1,"name":"After"}]));
            }
        }
        @SHUTDOWN@
        Ok(())
    }
}
