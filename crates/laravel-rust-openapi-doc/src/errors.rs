//! Automatic OpenAPI error documentation (`OpenApiErrors`) and RFC 9457
//! `application/problem+json` runtime middleware for `.openapi()` endpoints.

use std::any::TypeId;
use std::collections::HashSet;
use std::marker::PhantomData;

use indexmap::IndexMap;
use laravel::http::{Json, Middleware, Next, Request, Response, StatusCode, header};
use serde_json::{Map, Value, json};

use crate::schema::SchemaRegistry;
use crate::spec::{ExampleSpec, MediaTypeSpec, ResponseSpec};

/// Media type used for RFC 7807 / RFC 9457 Problem Details responses.
pub const PROBLEM_JSON_MEDIA_TYPE: &str = "application/problem+json";

/// Metadata for a single documented error variant produced by [`OpenApiErrors`].
#[derive(Debug, Clone)]
pub struct OpenApiErrorVariant {
    /// HTTP status code (e.g. `401`, `409`, `410`).
    pub status: u16,
    /// Variant or example name (e.g. `"InvalidPollSecret"`).
    pub name: String,
    /// Human-readable error detail message (e.g. from `#[error("...")]`).
    pub detail: Option<String>,
    /// Optional RFC 9457 `type` identifier (e.g. from `#[error_type("...")]` or
    /// `#[openapi(type = "...")]`).
    pub error_type: Option<String>,
    /// Optional OpenAPI response description override (from `///` doc comments or
    /// `#[openapi(description = "...")]`).
    pub description: Option<String>,
    /// Optional custom body schema builder (from `#[openapi(body = CustomDto)]`).
    pub body_schema: Option<fn(&mut SchemaRegistry) -> Value>,
    /// Optional media type used with `body_schema` (defaults to `"application/problem+json"`).
    pub content_type: Option<String>,
}

impl OpenApiErrorVariant {
    /// Create a new error variant descriptor for `status` and `name`.
    pub fn new(status: u16, name: impl Into<String>) -> Self {
        Self {
            status,
            name: name.into(),
            detail: None,
            error_type: None,
            description: None,
            body_schema: None,
            content_type: None,
        }
    }

    /// Set the RFC 9457 `detail` message.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Set the RFC 9457 `type` identifier.
    pub fn error_type(mut self, error_type: impl Into<String>) -> Self {
        self.error_type = Some(error_type.into());
        self
    }

    /// Set an explicit OpenAPI response description.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Override the response body schema with a custom schema builder.
    pub fn body_schema(mut self, schema: fn(&mut SchemaRegistry) -> Value) -> Self {
        self.body_schema = Some(schema);
        self
    }

    /// Override the response media type (used with [`Self::body_schema`]).
    pub fn content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }
}

/// Describes the possible HTTP error responses of an error enum or struct for OpenAPI
/// documentation and runtime RFC 9457 `type` resolution.
///
/// Usually derived with `#[derive(OpenApiErrors)]` alongside `thiserror::Error` and
/// `laravel::errors::Status`:
///
/// ```no_run
/// use laravel::errors::Status;
/// use laravel_rust_openapi_doc::prelude::*;
///
/// #[derive(Debug, thiserror::Error, Status, OpenApiErrors)]
/// pub enum RunnerPairingError {
///     #[error("Invalid pairing poll secret.")]
///     #[status(401)]
///     #[error_type("INVALID_POLL_SECRET")]
///     InvalidPollSecret,
///
///     #[error("This pairing code has expired.")]
///     #[status(410)]
///     Expired,
///
///     #[error("{0}")]
///     #[openapi(internal)]
///     Internal(laravel::Error),
/// }
/// ```
///
/// Mark catch-all internal variants (such as `#[error("{0}")] Internal(laravel::Error)`) with
/// `#[openapi(internal)]` to document a safe `500` RFC 9457 `application/problem+json` response
/// (`detail = "Server Error"`, `description = "Internal Server Error"`) without leaking format
/// placeholders or inheriting container-level `#[status(...)]` / `#[error_type(...)]`. Explicit
/// variant-level overrides (`status`, `detail`, `description`, `///` doc comments, `type`,
/// `body`, `content_type`, `example_name`) remain supported.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not implement `OpenApiErrors`",
    label = "cannot document errors from `{Self}`",
    note = "derive `#[derive(OpenApiErrors)]` on `{Self}` or implement `OpenApiErrors` manually"
)]
pub trait OpenApiErrors: 'static {
    /// Return all documented error variants for this type.
    fn openapi_errors() -> Vec<OpenApiErrorVariant>;

    /// Return the RFC 9457 `type` identifier for a specific runtime error instance, if declared.
    fn error_type(&self) -> Option<&'static str> {
        None
    }
}

/// Compile-time `inventory` entry mapping a concrete error type's [`TypeId`] to its
/// [`OpenApiErrors::openapi_errors`] function.
///
/// Submitted automatically by `#[derive(OpenApiErrors)]` for non-generic types so handlers
/// returning `Result<T, E>` (with a concrete error type `E`) automatically inherit documented
/// error responses without extra attributes.
#[derive(Debug)]
pub struct OpenApiErrorsLookup {
    /// Returns the `TypeId` of the error type.
    pub type_id: fn() -> TypeId,
    /// Returns all documented error variants for the error type.
    pub variants: fn() -> Vec<OpenApiErrorVariant>,
}

inventory::collect!(OpenApiErrorsLookup);

/// Look up documented error variants for a concrete error type by [`TypeId`].
pub fn find_error_variants(type_id: TypeId) -> Option<Vec<OpenApiErrorVariant>> {
    inventory::iter::<OpenApiErrorsLookup>
        .into_iter()
        .find(|entry| (entry.type_id)() == type_id)
        .map(|entry| (entry.variants)())
}

/// Compile-time `inventory` entry resolving an RFC 9457 `type` identifier from a live
/// [`laravel::Error`] at runtime.
///
/// Submitted automatically by `#[derive(OpenApiErrors)]` for non-generic error types.
#[derive(Debug)]
pub struct RuntimeErrorTypeLookup {
    /// Downcasts `error` (or any cause in its error chain) and returns its declared `type`.
    pub error_type_of: fn(&laravel::Error) -> Option<&'static str>,
}

inventory::collect!(RuntimeErrorTypeLookup);

/// Resolve an RFC 9457 `type` identifier from a live [`laravel::Error`] using all registered
/// `#[derive(OpenApiErrors)]` types.
pub fn find_runtime_error_type(error: &laravel::Error) -> Option<&'static str> {
    for entry in inventory::iter::<RuntimeErrorTypeLookup> {
        if let Some(error_type) = (entry.error_type_of)(error) {
            return Some(error_type);
        }
    }
    None
}

/// Autoref probe used by `#[derive(OpenApiErrors)]` to register runtime `error_type` lookups
/// without requiring `std::error::Error` on the `OpenApiErrors` trait itself.
#[doc(hidden)]
pub struct ErrorTypeProbe<T>(pub PhantomData<T>);

#[doc(hidden)]
pub trait LookupRuntimeErrorType {
    fn error_type_of(&self, error: &laravel::Error) -> Option<&'static str>;
}

impl<T> LookupRuntimeErrorType for &ErrorTypeProbe<T>
where
    T: OpenApiErrors + std::error::Error + Send + Sync + 'static,
{
    fn error_type_of(&self, error: &laravel::Error) -> Option<&'static str> {
        if let Some(found) = error.downcast_ref::<T>()
            && let Some(error_type) = found.error_type()
        {
            return Some(error_type);
        }
        for cause in error.chain() {
            if let Some(found) = cause.downcast_ref::<T>()
                && let Some(error_type) = found.error_type()
            {
                return Some(error_type);
            }
        }
        None
    }
}

#[doc(hidden)]
pub trait FallbackRuntimeErrorType {
    fn error_type_of(&self, _error: &laravel::Error) -> Option<&'static str> {
        None
    }
}

impl<T> FallbackRuntimeErrorType for ErrorTypeProbe<T> {}

/// Middleware automatically attached to every `.openapi()` route group so all errors returned by
/// OpenAPI endpoints render as RFC 9457 `application/problem+json`.
///
/// - Includes `title`, `status`, and `detail` (via `laravel::errors::public_message`).
/// - Includes `type` when the underlying error (or a cause in its chain) declares
///   `#[error_type("...")]` or `#[openapi(type = "...")]` via `#[derive(OpenApiErrors)]`.
/// - Includes `errors` for `422` [`laravel::validation::InvalidInput`] failures (even if session
///   middleware is active and the client omitted `Accept: application/json`).
/// - Preserves non-body headers such as `Retry-After` and `X-RateLimit-*`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProblemJsonMiddleware;

impl Middleware for ProblemJsonMiddleware {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let response = next.run(request).await;
        Ok(format_problem_json_response(response))
    }
}

/// Convert an error [`Response`] (whose `response.error()` is `Some`) into an RFC 9457
/// `application/problem+json` response, leaving non-error and already-`application/problem+json`
/// responses untouched.
pub fn format_problem_json_response(mut response: Response) -> Response {
    if response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().starts_with(PROBLEM_JSON_MEDIA_TYPE))
    {
        return response;
    }

    let extracted = {
        let Some(error) = response.error() else {
            return response;
        };
        let invalid_errors = error
            .downcast_ref::<laravel::validation::InvalidInput>()
            .map(|invalid| serde_json::to_value(invalid.errors()).unwrap_or_else(|_| json!({})));
        let detail = laravel::errors::public_message(error);
        let error_type = find_runtime_error_type(error);
        (invalid_errors, detail, error_type)
    };

    let (invalid_errors, detail, error_type) = extracted;

    if invalid_errors.is_some()
        && !response.status().is_client_error()
        && !response.status().is_server_error()
    {
        response = response.with_status(StatusCode::UNPROCESSABLE_ENTITY);
        response.headers_mut().remove(header::LOCATION);
    }

    let status = response.status();
    let localize = crate::localization::should_localize_runtime(&response);
    let raw_title = canonical_reason(status.as_u16());
    let title = if localize {
        crate::localization::translate_text(raw_title)
    } else {
        raw_title.to_owned()
    };
    // `InvalidInput` already translates validation messages and its summary via `laravel::lang`,
    // so only translate non-validation error details here.
    let detail = if localize && invalid_errors.is_none() {
        crate::localization::translate_text(&detail)
    } else {
        detail
    };

    let mut body = Map::new();
    if let Some(error_type) = error_type {
        body.insert("type".to_owned(), Value::String(error_type.to_owned()));
    }
    body.insert("title".to_owned(), Value::String(title));
    body.insert("status".to_owned(), Value::from(status.as_u16()));
    body.insert("detail".to_owned(), Value::String(detail));
    if let Some(errors) = invalid_errors {
        body.insert("errors".to_owned(), errors);
    }

    response
        .with_body(Json(Value::Object(body)))
        .with_header("content-type", PROBLEM_JSON_MEDIA_TYPE)
}

/// Build an RFC 9457 Problem Details JSON example object for `(status, error_type, detail)`.
///
/// Omits `type` when `error_type` is `None`.
pub fn build_problem_example(status: u16, error_type: Option<&str>, detail: Option<&str>) -> Value {
    let mut obj = Map::new();
    if let Some(error_type) = error_type {
        obj.insert("type".to_owned(), Value::String(error_type.to_owned()));
    }
    obj.insert(
        "title".to_owned(),
        Value::String(canonical_reason(status).to_owned()),
    );
    obj.insert("status".to_owned(), Value::from(status));
    if let Some(detail) = detail {
        obj.insert("detail".to_owned(), Value::String(detail.to_owned()));
    }
    Value::Object(obj)
}

/// Group error variants by HTTP status code, deduplicate by `(status, error_type, detail)`,
/// and build `application/problem+json` [`ResponseSpec`] entries.
pub(crate) fn build_error_responses(
    variants: Vec<OpenApiErrorVariant>,
    registry: &mut SchemaRegistry,
) -> Vec<(String, ResponseSpec)> {
    if variants.is_empty() {
        return Vec::new();
    }

    let mut by_status: IndexMap<u16, Vec<OpenApiErrorVariant>> = IndexMap::new();
    let mut seen: HashSet<(u16, Option<String>, Option<String>)> = HashSet::new();

    for variant in variants {
        let key = (
            variant.status,
            variant.error_type.clone(),
            variant.detail.clone(),
        );
        if seen.insert(key) {
            by_status.entry(variant.status).or_default().push(variant);
        }
    }

    let mut out = Vec::with_capacity(by_status.len());

    for (status, group) in by_status {
        let reason = canonical_reason(status);
        let response = if group.len() == 1 {
            let variant = &group[0];
            let description = variant
                .description
                .clone()
                .or_else(|| variant.detail.clone())
                .unwrap_or_else(|| reason.to_owned());

            if let Some(body_fn) = variant.body_schema {
                let media_type = variant
                    .content_type
                    .as_deref()
                    .unwrap_or(PROBLEM_JSON_MEDIA_TYPE);
                ResponseSpec::media(description, media_type, body_fn(registry))
            } else {
                let schema = build_problem_details_schema(&[variant], registry);
                let example = build_problem_example(
                    status,
                    variant.error_type.as_deref(),
                    variant.detail.as_deref(),
                );
                ResponseSpec::from_media(
                    description,
                    PROBLEM_JSON_MEDIA_TYPE,
                    MediaTypeSpec::new(schema).example(example),
                )
            }
        } else {
            let description = group
                .iter()
                .map(|variant| {
                    let text = variant
                        .description
                        .as_deref()
                        .or(variant.detail.as_deref())
                        .unwrap_or(variant.name.as_str());
                    if let Some(error_type) = &variant.error_type {
                        format!("- `{error_type}`: {text}")
                    } else {
                        format!("- {text}")
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");

            let any_custom_body = group.iter().any(|v| v.body_schema.is_some());
            if any_custom_body {
                #[derive(Default)]
                struct MediaAccumulator {
                    schemas: Vec<Value>,
                    examples: Vec<(String, ExampleSpec)>,
                }

                let mut per_media: IndexMap<String, MediaAccumulator> = IndexMap::new();
                let mut used_names: HashSet<String> = HashSet::new();
                let mut problem_schema: Option<Value> = None;

                for variant in &group {
                    let media_type = if variant.body_schema.is_some() {
                        variant
                            .content_type
                            .as_deref()
                            .unwrap_or(PROBLEM_JSON_MEDIA_TYPE)
                    } else {
                        PROBLEM_JSON_MEDIA_TYPE
                    };
                    let schema = if let Some(body_fn) = variant.body_schema {
                        body_fn(registry)
                    } else {
                        problem_schema
                            .get_or_insert_with(|| {
                                let problem_variants: Vec<&OpenApiErrorVariant> =
                                    group.iter().filter(|v| v.body_schema.is_none()).collect();
                                build_problem_details_schema(&problem_variants, registry)
                            })
                            .clone()
                    };

                    let entry = per_media.entry(media_type.to_owned()).or_default();
                    if !entry.schemas.contains(&schema) {
                        entry.schemas.push(schema);
                    }
                    if variant.body_schema.is_none() {
                        let ex_name = allocate_unique_example_name(&variant.name, &mut used_names);
                        let mut example = ExampleSpec::new(build_problem_example(
                            status,
                            variant.error_type.as_deref(),
                            variant.detail.as_deref(),
                        ));
                        if let Some(summary) =
                            variant.description.as_deref().or(variant.detail.as_deref())
                        {
                            example = example.summary(summary);
                        }
                        entry.examples.push((ex_name, example));
                    }
                }

                let mut resp = ResponseSpec::empty(description);
                for (media_type, acc) in per_media {
                    let combined_schema = if acc.schemas.len() == 1 {
                        acc.schemas.into_iter().next().expect("single schema")
                    } else {
                        json!({ "oneOf": acc.schemas })
                    };
                    let mut media = MediaTypeSpec::new(combined_schema);
                    for (name, example) in acc.examples {
                        media = media.named_example(name, example);
                    }
                    resp = resp.content(media_type, media);
                }
                resp
            } else {
                let problem_variants: Vec<&OpenApiErrorVariant> = group.iter().collect();
                let schema = build_problem_details_schema(&problem_variants, registry);
                let mut media = MediaTypeSpec::new(schema);
                let mut used_names: HashSet<String> = HashSet::new();
                for variant in &group {
                    let ex_name = allocate_unique_example_name(&variant.name, &mut used_names);
                    let mut example = ExampleSpec::new(build_problem_example(
                        status,
                        variant.error_type.as_deref(),
                        variant.detail.as_deref(),
                    ));
                    if let Some(summary) =
                        variant.description.as_deref().or(variant.detail.as_deref())
                    {
                        example = example.summary(summary);
                    }
                    media = media.named_example(ex_name, example);
                }
                ResponseSpec::from_media(description, PROBLEM_JSON_MEDIA_TYPE, media)
            }
        };

        out.push((status.to_string(), response));
    }

    out
}

fn build_problem_details_schema(
    variants: &[&OpenApiErrorVariant],
    registry: &mut SchemaRegistry,
) -> Value {
    let base_ref = registry.problem_details_schema();

    let mut error_types: Vec<&str> = Vec::new();
    let mut seen_types: HashSet<&str> = HashSet::new();
    let mut has_untyped = false;

    for variant in variants {
        if let Some(error_type) = variant.error_type.as_deref() {
            if seen_types.insert(error_type) {
                error_types.push(error_type);
            }
        } else {
            has_untyped = true;
        }
    }

    if error_types.is_empty() {
        return base_ref;
    }

    let enum_values: Vec<Value> = error_types
        .into_iter()
        .map(|code| Value::String(code.to_owned()))
        .collect();

    let mut narrowing = Map::new();
    narrowing.insert("type".to_owned(), Value::String("object".to_owned()));
    narrowing.insert(
        "properties".to_owned(),
        json!({
            "type": {
                "type": "string",
                "enum": enum_values
            }
        }),
    );
    if !has_untyped {
        narrowing.insert("required".to_owned(), json!(["type"]));
    }

    json!({
        "allOf": [
            base_ref,
            Value::Object(narrowing)
        ]
    })
}

fn canonical_reason(status: u16) -> &'static str {
    StatusCode::from_u16(status)
        .ok()
        .and_then(|code| code.canonical_reason())
        .unwrap_or("Error")
}

fn allocate_unique_example_name(base: &str, used: &mut HashSet<String>) -> String {
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}_{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_variants_by_status_type_and_detail() {
        let mut registry = SchemaRegistry::new();
        let responses = build_error_responses(
            vec![
                OpenApiErrorVariant::new(401, "InvalidPollSecret")
                    .detail("Invalid pairing poll secret.")
                    .error_type("INVALID_POLL_SECRET"),
                // Exact duplicate across all three params -> dropped
                OpenApiErrorVariant::new(401, "DuplicatePollSecret")
                    .detail("Invalid pairing poll secret.")
                    .error_type("INVALID_POLL_SECRET"),
                // Same status & detail, different error_type -> kept
                OpenApiErrorVariant::new(409, "ConflictA")
                    .detail("Conflict occurred.")
                    .error_type("CONFLICT_A"),
                OpenApiErrorVariant::new(409, "ConflictB")
                    .detail("Conflict occurred.")
                    .error_type("CONFLICT_B"),
                // Same status & error_type (None), different detail -> kept
                OpenApiErrorVariant::new(410, "Expired").detail("This pairing code has expired."),
                OpenApiErrorVariant::new(410, "AlreadyConsumed")
                    .detail("This pairing request has already been consumed."),
                // Duplicate of Expired -> dropped
                OpenApiErrorVariant::new(410, "ExpiredAgain")
                    .detail("This pairing code has expired."),
            ],
            &mut registry,
        );

        assert_eq!(responses.len(), 3);

        // 401 collapsed to a single example with `type` and narrowed `allOf` schema
        let (code_401, resp_401) = &responses[0];
        assert_eq!(code_401, "401");
        let media_401 = &resp_401.content[PROBLEM_JSON_MEDIA_TYPE];
        assert_eq!(
            media_401.schema,
            json!({
                "allOf": [
                    { "$ref": "#/components/schemas/ProblemDetails" },
                    {
                        "type": "object",
                        "properties": {
                            "type": {
                                "type": "string",
                                "enum": ["INVALID_POLL_SECRET"]
                            }
                        },
                        "required": ["type"]
                    }
                ]
            })
        );
        assert!(media_401.examples.is_empty());
        assert_eq!(
            media_401.example,
            Some(json!({
                "type": "INVALID_POLL_SECRET",
                "title": "Unauthorized",
                "status": 401,
                "detail": "Invalid pairing poll secret."
            }))
        );

        // 409 kept both because error_type differs, with ordered `enum` + required `type`
        let (code_409, resp_409) = &responses[1];
        assert_eq!(code_409, "409");
        let media_409 = &resp_409.content[PROBLEM_JSON_MEDIA_TYPE];
        assert_eq!(
            media_409.schema,
            json!({
                "allOf": [
                    { "$ref": "#/components/schemas/ProblemDetails" },
                    {
                        "type": "object",
                        "properties": {
                            "type": {
                                "type": "string",
                                "enum": ["CONFLICT_A", "CONFLICT_B"]
                            }
                        },
                        "required": ["type"]
                    }
                ]
            })
        );
        assert!(media_409.example.is_none());
        assert_eq!(media_409.examples.len(), 2);
        assert!(media_409.examples.contains_key("ConflictA"));
        assert!(media_409.examples.contains_key("ConflictB"));

        // 410 kept 2 (Expired + AlreadyConsumed), omitted `type` field -> plain ProblemDetails ref
        let (code_410, resp_410) = &responses[2];
        assert_eq!(code_410, "410");
        let media_410 = &resp_410.content[PROBLEM_JSON_MEDIA_TYPE];
        assert_eq!(
            media_410.schema,
            json!({ "$ref": "#/components/schemas/ProblemDetails" })
        );
        assert_eq!(media_410.examples.len(), 2);
        let expired_val = media_410.examples["Expired"]
            .as_item()
            .unwrap()
            .value
            .as_ref()
            .unwrap();
        assert!(expired_val.get("type").is_none());
        assert_eq!(expired_val["status"], 410);
        assert_eq!(expired_val["title"], "Gone");
    }

    #[test]
    fn narrows_problem_details_schema_for_single_multi_deduped_untyped_and_mixed_variants() {
        let mut registry = SchemaRegistry::new();
        let responses = build_error_responses(
            vec![
                // 400: single untyped variant -> bare $ref
                OpenApiErrorVariant::new(400, "BadPayload").detail("Malformed payload."),
                // 401: single typed variant -> allOf with 1-element enum & required type
                OpenApiErrorVariant::new(401, "InvalidSecret")
                    .detail("Invalid secret.")
                    .error_type("INVALID_SECRET"),
                // 409: multiple variants sharing an error_type with different details + another type
                OpenApiErrorVariant::new(409, "FirstDup")
                    .detail("First conflict reason.")
                    .error_type("CONFLICT_CODE"),
                OpenApiErrorVariant::new(409, "SecondDistinct")
                    .detail("Distinct conflict reason.")
                    .error_type("OTHER_CONFLICT"),
                OpenApiErrorVariant::new(409, "SecondDup")
                    .detail("Second conflict reason.")
                    .error_type("CONFLICT_CODE"),
                // 410: mixed typed + untyped variants -> allOf with enum, NO required
                OpenApiErrorVariant::new(410, "Expired")
                    .detail("Pairing expired.")
                    .error_type("PAIRING_EXPIRED"),
                OpenApiErrorVariant::new(410, "GoneUntyped").detail("Resource no longer exists."),
                OpenApiErrorVariant::new(410, "Consumed")
                    .detail("Pairing already consumed.")
                    .error_type("PAIRING_ALREADY_CONSUMED"),
            ],
            &mut registry,
        );

        assert_eq!(responses.len(), 4);

        // 400: plain ProblemDetails $ref
        let (code_400, resp_400) = &responses[0];
        assert_eq!(code_400, "400");
        assert_eq!(resp_400.description, "Malformed payload.");
        let media_400 = &resp_400.content[PROBLEM_JSON_MEDIA_TYPE];
        assert_eq!(
            media_400.schema,
            json!({ "$ref": "#/components/schemas/ProblemDetails" })
        );
        assert_eq!(
            media_400.example,
            Some(json!({
                "title": "Bad Request",
                "status": 400,
                "detail": "Malformed payload."
            }))
        );

        // 401: single typed variant
        let (code_401, resp_401) = &responses[1];
        assert_eq!(code_401, "401");
        assert_eq!(resp_401.description, "Invalid secret.");
        let media_401 = &resp_401.content[PROBLEM_JSON_MEDIA_TYPE];
        assert_eq!(
            media_401.schema,
            json!({
                "allOf": [
                    { "$ref": "#/components/schemas/ProblemDetails" },
                    {
                        "type": "object",
                        "properties": {
                            "type": {
                                "type": "string",
                                "enum": ["INVALID_SECRET"]
                            }
                        },
                        "required": ["type"]
                    }
                ]
            })
        );
        assert_eq!(
            media_401.example,
            Some(json!({
                "type": "INVALID_SECRET",
                "title": "Unauthorized",
                "status": 401,
                "detail": "Invalid secret."
            }))
        );

        // 409: deduplicated enum preserving declaration order, all 3 named examples kept
        let (code_409, resp_409) = &responses[2];
        assert_eq!(code_409, "409");
        let media_409 = &resp_409.content[PROBLEM_JSON_MEDIA_TYPE];
        assert_eq!(
            media_409.schema,
            json!({
                "allOf": [
                    { "$ref": "#/components/schemas/ProblemDetails" },
                    {
                        "type": "object",
                        "properties": {
                            "type": {
                                "type": "string",
                                "enum": ["CONFLICT_CODE", "OTHER_CONFLICT"]
                            }
                        },
                        "required": ["type"]
                    }
                ]
            })
        );
        assert_eq!(media_409.examples.len(), 3);
        assert!(media_409.examples.contains_key("FirstDup"));
        assert!(media_409.examples.contains_key("SecondDistinct"));
        assert!(media_409.examples.contains_key("SecondDup"));

        // 410: mixed typed + untyped -> enum present, `required` omitted
        let (code_410, resp_410) = &responses[3];
        assert_eq!(code_410, "410");
        let media_410 = &resp_410.content[PROBLEM_JSON_MEDIA_TYPE];
        assert_eq!(
            media_410.schema,
            json!({
                "allOf": [
                    { "$ref": "#/components/schemas/ProblemDetails" },
                    {
                        "type": "object",
                        "properties": {
                            "type": {
                                "type": "string",
                                "enum": ["PAIRING_EXPIRED", "PAIRING_ALREADY_CONSUMED"]
                            }
                        }
                    }
                ]
            })
        );
        assert!(media_410.schema["allOf"][1].get("required").is_none());
        assert_eq!(media_410.examples.len(), 3);

        // components.schemas.ProblemDetails remains completely unchanged
        let problem_details = &registry.schemas()["ProblemDetails"];
        assert_eq!(problem_details["properties"]["type"]["type"], "string");
        assert!(problem_details["properties"]["type"].get("enum").is_none());
        assert_eq!(
            problem_details["required"],
            json!(["title", "status", "detail"])
        );
    }

    #[test]
    fn narrows_problem_details_when_mixed_with_custom_body_on_same_status() {
        fn custom_body_schema(registry: &mut SchemaRegistry) -> Value {
            struct CustomErrorBody;
            registry.register_named::<CustomErrorBody>("CustomErrorBody", |_| {
                json!({
                    "type": "object",
                    "properties": { "code": { "type": "string" } },
                    "required": ["code"]
                })
            })
        }

        let mut registry = SchemaRegistry::new();
        let responses = build_error_responses(
            vec![
                // 409: custom body on application/problem+json + two typed ProblemDetails variants
                OpenApiErrorVariant::new(409, "CustomConflict")
                    .detail("Custom conflict payload.")
                    .body_schema(custom_body_schema),
                OpenApiErrorVariant::new(409, "AlreadyApproved")
                    .detail("Already approved.")
                    .error_type("ALREADY_APPROVED"),
                OpenApiErrorVariant::new(409, "WrongOrg")
                    .detail("Wrong org.")
                    .error_type("WRONG_ORG"),
                // 422: custom body on application/json + mixed typed/untyped ProblemDetails
                OpenApiErrorVariant::new(422, "CustomJsonError")
                    .detail("Custom JSON payload.")
                    .body_schema(custom_body_schema)
                    .content_type("application/json"),
                OpenApiErrorVariant::new(422, "InvalidState")
                    .detail("Invalid state.")
                    .error_type("INVALID_STATE"),
                OpenApiErrorVariant::new(422, "GenericUnprocessable")
                    .detail("Generic unprocessable."),
            ],
            &mut registry,
        );

        assert_eq!(responses.len(), 2);

        // 409: oneOf combines CustomErrorBody with a single narrowed ProblemDetails schema
        let (code_409, resp_409) = &responses[0];
        assert_eq!(code_409, "409");
        let media_409 = &resp_409.content[PROBLEM_JSON_MEDIA_TYPE];
        assert_eq!(
            media_409.schema,
            json!({
                "oneOf": [
                    { "$ref": "#/components/schemas/CustomErrorBody" },
                    {
                        "allOf": [
                            { "$ref": "#/components/schemas/ProblemDetails" },
                            {
                                "type": "object",
                                "properties": {
                                    "type": {
                                        "type": "string",
                                        "enum": ["ALREADY_APPROVED", "WRONG_ORG"]
                                    }
                                },
                                "required": ["type"]
                            }
                        ]
                    }
                ]
            })
        );
        assert_eq!(media_409.examples.len(), 2);
        assert!(media_409.examples.contains_key("AlreadyApproved"));
        assert!(media_409.examples.contains_key("WrongOrg"));

        // 422: application/json keeps CustomErrorBody; application/problem+json gets narrowed
        // ProblemDetails without `required: ["type"]` (mixed typed + untyped)
        let (code_422, resp_422) = &responses[1];
        assert_eq!(code_422, "422");
        assert_eq!(
            resp_422.content["application/json"].schema,
            json!({ "$ref": "#/components/schemas/CustomErrorBody" })
        );
        assert_eq!(
            resp_422.content[PROBLEM_JSON_MEDIA_TYPE].schema,
            json!({
                "allOf": [
                    { "$ref": "#/components/schemas/ProblemDetails" },
                    {
                        "type": "object",
                        "properties": {
                            "type": {
                                "type": "string",
                                "enum": ["INVALID_STATE"]
                            }
                        }
                    }
                ]
            })
        );
        assert_eq!(resp_422.content[PROBLEM_JSON_MEDIA_TYPE].examples.len(), 2);

        // ProblemDetails base schema still registered and unchanged
        let problem_details = &registry.schemas()["ProblemDetails"];
        assert!(problem_details["properties"]["type"].get("enum").is_none());
        assert_eq!(
            problem_details["required"],
            json!(["title", "status", "detail"])
        );
    }
}
