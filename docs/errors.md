# Typed Errors & RFC 9457 Problem Details

Every `.openapi()` route group automatically attaches `ProblemJsonMiddleware` and defaults `OpenApiConfig::error_response_format` to `ErrorResponseFormat::ProblemJson`, keeping generated error schemas and live runtime responses aligned on RFC 9457 (`application/problem+json`).

## Default Runtime & Spec Behavior

- **Runtime responses (`ProblemJsonMiddleware`)**: errors from `.openapi()` routes return `Content-Type: application/problem+json` with `{ "title", "status", "detail" }`, plus:
  - `"type"` when the error (or any cause in `error.chain()`, including `.context(...)`) declares `#[error_type("...")]` or `#[openapi(type = "...")]`.
  - `"errors"` for `422` `Valid<T>` / `InvalidInput` failures (even when session middleware is active and `Accept: application/json` is omitted).
  - Non-body headers like `Retry-After` and `X-RateLimit-*` are preserved. Non-error responses, responses already using `application/problem+json`, and routes outside `.openapi()` are untouched.
  - When localization is enabled (see [Localization & Translations](localization.md)), `title` and non-validation `detail` strings are translated via `laravel::lang::get!` while machine-readable `type` codes stay untouched.
- **OpenAPI schemas**: inferred `4xx`/`5xx` errors emit `#/components/schemas/ProblemDetails` (`required: ["title", "status", "detail"]`, optional `type` and `instance`); `422` validation responses emit `#/components/schemas/ValidationError` (`required: ["title", "status", "detail", "errors"]`).

## Deriving `OpenApiErrors`

Add `#[derive(OpenApiErrors)]` alongside `thiserror::Error` and `laravel::errors::Status`. It reuses `#[status(...)]` and `#[error("...")]` automatically.

### Supported Attributes

| Attribute | Effect |
| --- | --- |
| `#[status(401)]` / `#[status(StatusCode::CONFLICT)]` / `#[openapi(status = ...)]` | Sets HTTP status code on a variant or container (defaults to `500`) |
| `#[error("...")]` / `#[openapi(detail = "...")]` | Sets RFC 9457 `detail` in examples (`#[openapi(detail = ...)]` overrides `#[error(...)]`, useful when `thiserror` uses `{0}` placeholders) |
| `#[error_type("...")]` / `#[openapi(type = "...")]` | Sets machine-readable RFC 9457 `type` in OpenAPI `allOf` response schemas (`enum`), examples, and runtime responses (`OpenApiErrors::error_type(&self)`) |
| `///` doc comment / `#[openapi(description = "...")]` | Sets OpenAPI response description (falls back to `detail`, then HTTP reason phrase) |
| `#[openapi(example_name = "...")]` | Overrides the named example key when multiple variants share a status code (defaults to variant name) |
| `#[openapi(internal)]` | Documents a catch-all internal variant as a safe `500` RFC 9457 response (`detail = "Server Error"`, `description = "Internal Server Error"`), ignoring `#[error("...")]` / `#[error(transparent)]` and container-level `#[status]` / `#[error_type]` while still honoring explicit variant-level overrides |
| `#[openapi(skip)]` | Excludes a variant from the spec completely |
| `#[openapi(flatten)]` / `#[error(transparent)]` | Delegates variants & runtime `error_type` to an inner `OpenApiErrors` type; on non-generic enums, `#[error(transparent)]` without `#[status(...)]` auto-discovers registered inner errors via `inventory` |
| `#[openapi(body = CustomDto)]` / `#[openapi(content_type = "...")]` | Overrides body schema and optional media type (mixed schemas under the same status merge via `oneOf`) |

### Example

```rust
use laravel::errors::Status;
use laravel::http::StatusCode;
use laravel_rust_openapi_doc::prelude::*;

#[derive(Debug, thiserror::Error, Status, OpenApiErrors)]
pub enum RunnerPairingError {
    #[error("Invalid pairing poll secret.")]
    #[status(401)]
    #[error_type("INVALID_POLL_SECRET")]
    InvalidPollSecret,

    #[error("This pairing code has expired.")]
    #[status(410)]
    Expired,

    #[error("This pairing request has already been consumed.")]
    #[status(410)]
    AlreadyConsumed,

    #[error("This pairing request has already been approved.")]
    #[status(StatusCode::CONFLICT)]
    #[openapi(type = "ALREADY_APPROVED")]
    AlreadyApproved,

    #[error("{0}")]
    #[openapi(internal)]
    Internal(laravel::Error),
}

#[derive(Debug, thiserror::Error, Status, OpenApiErrors)]
#[error("Quota exceeded for organization.")]
#[status(429)]
#[error_type("QUOTA_EXCEEDED")]
pub struct QuotaExceededError;

#[derive(Debug, thiserror::Error, Status, OpenApiErrors)]
pub enum ServiceError {
    #[error(transparent)]
    #[openapi(flatten)]
    Pairing(#[from] RunnerPairingError),

    /// Auto-inherits `QuotaExceededError` variants without requiring a trait bound.
    #[error(transparent)]
    Quota(#[from] QuotaExceededError),
}
```

## Attaching Errors to Endpoints

Non-generic `#[derive(OpenApiErrors)]` types auto-register via `inventory` and can be attached in four ways:

1. **Concrete return type**: `Result<T, MyError>` infers all variants automatically.
2. **Handler attribute**: `#[openapi(errors(E1, E2))]` or `#[openapi(error = E)]` for type-erased `laravel::Result<T>` or generic error types.
3. **Group level**: `.errors::<E>()` on an `OpenApiGroup` or nested `OpenApiRouter` (also applies to `openapi_resource!`).
4. **Route level**: `.errors::<E>()` on an individual route.

```rust
use laravel::prelude::*;
use laravel_rust_openapi_doc::prelude::*;

// 1. Concrete Result infers 401, 409, and 410 automatically
pub async fn poll_concrete() -> Result<Json<PollStatus>, RunnerPairingError> {
    Err(RunnerPairingError::AlreadyApproved)
}

// 2. Type-erased `laravel::Result<T>` declares errors explicitly
#[openapi(
    summary = "Poll runner pairing status",
    errors(RunnerPairingError), // or `error = QuotaExceededError`
)]
pub async fn poll() -> laravel::Result<Json<PollStatus>> {
    Err(RunnerPairingError::InvalidPollSecret.into())
}

// 3 & 4. Group-level and route-level `.errors::<E>()`
pub fn routes(route: &mut Router) {
    route
        .prefix("/pairing")
        .openapi()
        .errors::<QuotaExceededError>()
        .group(|route| {
            route.post("/poll", poll);
            route.post("/poll/concrete", poll_concrete);
            route.post("/poll/custom", poll_custom).errors::<ServiceError>();
        });
}
```

### Grouping, Deduplication & Precedence

- Variants from return types, groups, handler attributes, and routes are grouped by HTTP status code and deduplicated by `(status, error_type, detail)`.
- When `ProblemDetails` variants for a status declare `#[error_type("...")]` / `#[openapi(type = "...")]`, the response schema extends `#/components/schemas/ProblemDetails` via `allOf` with a deduplicated `enum` for `type` (marking `type` required when every `ProblemDetails` variant for that status declares an `error_type`, and leaving `type` optional when typed and untyped variants share a status). Statuses with no `error_type` emit plain `#/components/schemas/ProblemDetails`.
- A status with **one variant** emits a singular `example`; a status with **multiple distinct variants** emits a bulleted Markdown `description` and named `examples` keyed by variant name.
- Existing inferred headers and links on the same status (e.g., `Throttle`'s `429` `Retry-After` / `X-RateLimit-*` headers) are preserved.
- Explicit `#[openapi(response(status = ..., ...))]` or route `.response(...)` always overrides `OpenApiErrors`.

## Customizing or Opting Out

Change the global spec error schema on `OpenApiConfig`, or opt out of runtime `ProblemJsonMiddleware` on a specific group or route:

```rust
use laravel_rust_openapi_doc::{OpenApiConfig, ProblemJsonMiddleware};

// Spec format options on `OpenApiConfig`:
config.section_mut::<OpenApiConfig>().laravel_json_errors(); // `{ "message": "..." }` (`application/json`)
// .problem_json_errors()                                     // RFC 9457 (default)
// .error_response::<MyError>("application/problem+json")     // Custom media type + schema
// .error_response_json::<MyError>()                          // Custom JSON schema
// .empty_error_responses()                                   // Status + description only

// Opt out of runtime `ProblemJsonMiddleware` on a group or route:
route
    .openapi()
    .without_middleware::<ProblemJsonMiddleware>()
    .group(|route| {
        route.get("/legacy", legacy::show);
    });
```

---

[Back to README](../README.md)
