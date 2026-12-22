# laravel-rust-openapi-doc

OpenAPI **3.1.0** generation, validation-aware schema derivation, route introspection, CLI export, and interactive docs (Scalar / Swagger UI) for [`laravel-rust`](https://crates.io/crates/laravel-rust) 0.4 applications. Depends on `laravel-rust` with `default-features = false` so API-only applications don't pull in Inertia or MiniJinja; enable the optional `inertia` Cargo feature if your routes use `Inertia` or `Page`.

## Installation

Add `laravel-rust-openapi-doc` to your `Cargo.toml` (requires Rust 1.99+ and `laravel-rust` 0.4):

```toml
[dependencies]
laravel-rust-openapi-doc = "0.2.0"
```

If your application uses `laravel::inertia::Inertia` or `Page`, enable the optional `inertia` feature:

```toml
[dependencies]
laravel-rust-openapi-doc = { version = "0.2.0", features = ["inertia"] }
```

Database and model relation schemas (`MorphType`, `MorphKey`, `CursorPaginator`, `Joined`, `HasOne`, `HasMany`, `BelongsTo`, `BelongsToMany`, etc.) activate automatically whenever your application enables a `laravel-rust` database feature — no extra feature flag is required.

## Setup

### 1. Register `LaravelRustOpenApiProvider` in `src/app.rs`

```rust
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use laravel_rust_openapi_doc::{
    LaravelRustOpenApiProvider, OpenApiConfig, SecurityScheme,
};

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("My API")
                .version("1.0.0")
                .output_path("openapi.json")
                .scalar("/docs")
                .security_for_guard::<ApiTokens>(
                    "BearerAuth",
                    SecurityScheme::bearer("API bearer token"),
                );
        })
}
```

For guards requiring multiple credentials (e.g. a bearer token plus a custom header), register each scheme and combine them with `SecurityRequirement::all(...)`:

```rust
config
    .section_mut::<OpenApiConfig>()
    .security_scheme("BearerAuth", SecurityScheme::bearer("API bearer token"))
    .security_scheme("ApiKey", SecurityScheme::api_key_header("x-api-key", "Client API key"))
    .guard_security::<ApiTokens>(SecurityRequirement::all(["BearerAuth", "ApiKey"]));
```

### 2. Wire `.with_openapi()` in `src/main.rs` (required)

Call `.with_openapi()` in `src/main.rs` so `OpenApiDocument` is hydrated with Laravel's compiled `RouteTable` (full outer prefixes, domains, and middleware) before serving `/openapi.json` and `/docs`. Booting `serve` with `LaravelRustOpenApiProvider` registered but without `.with_openapi()` fails fast with a startup error:

```rust
use std::process::ExitCode;
use laravel_rust_openapi_doc::ApplicationExt;

fn main() -> ExitCode {
    app::configure().with_openapi().run()
}
```

### 3. Collect routes in `src/routes/api.rs`

`.openapi()` works both directly on `Router` and chained after Laravel's `.prefix()` / `.middleware()` (`RouteGroup`):

```rust
use laravel::auth::Authenticate;
use laravel::prelude::*;
use laravel_rust_openapi_doc::prelude::*;

pub fn routes(route: &mut Router) {
    route
        .prefix("/projects")
        .middleware(Authenticate::via::<ApiTokens>())
        .openapi()
        .tags(["Projects"])
        .group(|route| {
            route.get("/", projects::index);
            route.get("/{project}", projects::show);
            route.post("/", projects::store).summary("Create a project");
        });
}
```

#### Resource routes (`openapi_resource!`)

Inside `route.openapi().group(|route| ...)`, use `openapi_resource!` (the OpenAPI-aware counterpart to Laravel's `resource!`) or `route.resource("...", OpenApiResource::new()...)` to document conventional CRUD modules (`index`, `create`, `store`, `show`, `edit`, `update`, `destroy`) with full support for `.shallow()`, `.single()`, `.except(...)`, `.only(...)`, `.name(...)`, `.parameters(...)`, `.middleware_for(...)`, `.authenticate_for(...)`, `.without_middleware_for::<M>(...)`, `.tag(...)`, `.security_for(...)`, `.public_for(...)`, `.server(...)` / `.server_for(...)`, `.parameter(...)` / `.parameter_for(...)` / `.parameter_with_for(...)`, and `.callback_for(...)` / `.callback_with_for(...)` / `.json_callback_for::<T>(...)`:

```rust
use laravel::auth::Authenticate;
use laravel::routing::Action;
use laravel_rust_openapi_doc::prelude::*;

route.openapi().group(|route| {
    // Auto-discovers all conventional action functions in `photos`
    openapi_resource!(photos)
        .tag("Photos")
        .middleware_for([Action::Store, Action::Update, Action::Destroy], Authenticate::via::<ApiTokens>());

    // Explicit action subset
    openapi_resource!(invoices::{index, show}).tag("Invoices");

    // Shallow nested resource & single resource
    openapi_resource!(photos::comments).shallow().except(Action::Edit);
    openapi_resource!(profile).single();
});
```

If your router variable isn't named `route`, pass it explicitly as the first argument: `openapi_resource!(api, photos)`.

### 4. Derive `OpenApiSchema` & optionally annotate handlers with `#[openapi(...)]`

`#[derive(OpenApiSchema)]` works directly below `#[laravel::input]`, `#[laravel::query]`, `#[model]`, or on plain DTOs and enums — automatically translating `#[validate(...)]`, `#[serde(...)]`, `#[default]`, Laravel types (`Uuid`, `Timestamp`, `ExactDuration`, `Password`, `Sometimes<T>`, `UploadedFile`, `Paginator<T>`, `SimplePaginator<T>`, `CursorPaginator<T>`, `MorphType<E>` / `MorphKey<E>` with exact `#[morph]` name enums, model relations), and `///` doc comments into OpenAPI 3.1.0 schemas.

- **`#[validate(...)]` rules, `#[transform(...)]`, & container auth/authz**: translates Laravel's full validation rule set into JSON Schema 2020-12 keywords and readable validation notes:
  - *Text / formats / digits*: `email`, `url` / `url("https", ...)`, `uuid` / `uuid(7)`, `ulid`, `ip`/`ipv4`/`ipv6`, `mac_address`, `json` (`contentMediaType: "application/json"`), `base64` (`contentEncoding: "base64"`), `hex_color`, `min_length`/`max_length`, `digits`/`digits_between`/`min_digits`/`max_digits`, `one_of([...])` (`enum`, automatically appending `null` on nullable fields such as `Option<String>` so JSON Schema 2020-12 accepts `null`), `not_one_of([...])` (`not.enum`), `regex(...)` (normalizing Rust `\A`/`\z` anchors to ECMA-262 `^`/`$`), `not_regex(...)` (`not.pattern`), `alpha`/`alpha_num`/`alpha_dash` (Unicode-aware by default; ASCII regex when paired with `ascii`), `starts_with`/`ends_with`/`doesnt_start_with`/`doesnt_end_with`, `same`/`different`, `lowercase`/`uppercase`, `password` / `password(...)` / `current_password`.
  - *Numbers & dates*: `min_value`/`max_value`/`between`/`multiple_of`, `decimal(n)` / `decimal(min, max)`, `gt`/`gte`/`lt`/`lte`, `date`/`datetime`/`date_format(...)`/`timezone`, `after*`/`before*`/`date_equals`, `after_today`/`today_or_after`/`before_today`/`today_or_before`.
  - *Files*: `file`, `image` (`contentMediaType: "image/*"`), `mimes(...)`, `extensions(...)`, `min_kilobytes(n)`, `max_kilobytes(n)`.
  - *Lists & maps*: `min_items`/`max_items`/`distinct`/`list`, `contains([...])`, `doesnt_contain([...])`, `allowed_keys(...)` (`propertyNames`), `required_keys(...)` (`required`), and recursive `each(...)` (applying constraints and `.label(...)` onto `items` or `additionalProperties`).
  - *Presence, conditionals & metadata*: `required`, `confirmed`, `filled`/`present`/`missing`/`prohibited`, `accepted`/`declined`/`accepted_if`/`declined_if`, `required_if*`/`required_unless`/`required_with*`/`required_without*`, `prohibited_if*`/`prohibited_unless`/`prohibits`, `present_if*`/`present_unless`/`present_with*`, `missing_if*`/`missing_unless`/`missing_with*`, `unique`/`exists`, `label = "..."` (`title`), and `#[transform(lowercase | uppercase)]` normalization notes. Chained `.message(...)`, `ignore = ...`, `filter = ...`, and custom rule expressions are tolerated without dropping sibling rules.
  - *Container auth/authz*: `#[validate(authenticated)]` sets `OpenApiSchema::REQUIRES_AUTH` (`Valid<T>` / `ValidRequest<T>` marks the operation authenticated + `401`), and `#[validate(authorize(...))]` sets `OpenApiSchema::REQUIRES_AUTHORIZATION` (`403 Forbidden`).
- **`Sometimes<T>` (`PATCH` inputs)**: stays omissible (not in JSON Schema `required`) even when combined with `#[validate(required)]`, matching Laravel Rust's "non-empty if present" semantics.
- **`#[serde(...)]` & model relations**: respects `rename`, `rename_all` (also applied to relationship aggregate fields like `blogPostsCount` / `blogPostsExists`), `skip`, `skip_serializing`, `skip_deserializing` (`readOnly: true`), `skip_serializing_if` (optional), `default`, `deny_unknown_fields` (`"additionalProperties": false` on structs and enum struct variants), `flatten`, `transparent`, and tagged/untagged enums.
- **OpenAPI 3.1.0 schema metadata & JSON Schema 2020-12 keywords**: `#[derive(OpenApiSchema)]` (both container-level — on structs and enums, including `#[openapi(deprecated)]` — and field-level `#[openapi(...)]`) and `FieldConstraints` support OpenAPI's `xml` (`XmlSpec`), `externalDocs` (`ExternalDocumentation`), `discriminator` (`DiscriminatorSpec`), `x-*` schema extensions, and JSON Schema 2020-12 keywords: `examples` (array; both `#[openapi(example = ...)]` and `#[openapi(examples = [...])]` emit `"examples": [...]` rather than deprecated OpenAPI 3.0 `"example"`), `exclusiveMinimum`, `exclusiveMaximum`, `contentEncoding` (inferred as `"base64"` from `#[validate(base64)]` without deprecated `"format": "byte"`), `contentMediaType` (used for `UploadedFile` and binary responses without deprecated `"format": "binary"`), `contentSchema`, `minProperties`, `maxProperties`, `additionalProperties` (`bool` or schema type; automatically `false` for `#[serde(deny_unknown_fields)]`), `patternProperties`, `dependentRequired`, and `dependentSchemas`:

```rust
#[derive(serde::Serialize, serde::Deserialize, OpenApiSchema)]
#[serde(deny_unknown_fields)]
#[openapi(
    xml(name = "Checkout", namespace = "https://example.com/ns/checkout", prefix = "chk"),
    external_docs(url = "https://docs.example.com/checkout", description = "Checkout schema"),
    examples = [{ "amount": 25.5, "encoded_config": "e30=" }],
    min_properties = 2,
    max_properties = 10,
    pattern_property(pattern = "^x_meta_", schema = String),
    dependent_required(field = "credit_card", requires = ["billing_zip"]),
    dependent_schema(field = "credit_card", schema = BillingRequirement),
    extension(key = "x-schema-tier", value = "pci"),
)]
pub struct StrictCheckout {
    #[openapi(exclusive_minimum = 0, exclusive_maximum = 10000.0, examples = [9.99, 49.99], xml(attribute))]
    pub amount: f64,
    #[openapi(content_encoding = "base64url", content_media_type = "application/json", content_schema = EmbeddedConfig)]
    pub encoded_config: String,
    pub credit_card: Option<String>,
    pub billing_zip: Option<String>,
}
```
- **Tagged enum `discriminator` (OpenAPI 3.1.0)**: internally tagged (`#[serde(tag = "...")]`) and adjacently tagged (`#[serde(tag = "...", content = "...")]`) enums emit `oneOf` alongside an OpenAPI `discriminator` object with `propertyName` set to the serde tag field. For internally tagged enums, any newtype variant whose payload resolves to a component `$ref` (including through `Box<T>`, `Arc<T>`, `#[serde(transparent)]`, or generic type parameters) also wraps the variant in `allOf` with the tag `const` and populates `discriminator.mapping` using each variant's serialized wire name (respecting `#[serde(rename_all)]` and `#[serde(rename)]`). Inline variants and adjacently tagged enums emit `discriminator.propertyName` without `mapping`, while plain unit, externally tagged, and `#[serde(untagged)]` enums omit `discriminator`:

```rust
#[derive(serde::Serialize, OpenApiSchema)]
pub struct CardPayment { pub last4: String }

#[derive(serde::Serialize, OpenApiSchema)]
pub struct BankPayment { pub iban: String }

#[derive(serde::Serialize, OpenApiSchema)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum PaymentMethod {
    Card(CardPayment),
    Bank(BankPayment),
}
// Generates `oneOf` + `"discriminator": { "propertyName": "method", "mapping": { "card": "#/components/schemas/CardPayment", "bank": "#/components/schemas/BankPayment" } }`
```
- **`#[model]` direct route-model binding & custom keys**: placing `#[derive(OpenApiSchema)]` below `#[model]` automatically implements `OpenApiInput` on the model so handlers can extract `post: Post` directly (not only `Bound<Post>`), inferring the typed path parameter and `404` response. Custom `{param:column}` route keys (such as `/blog/{post:slug}` or `/posts/{post:uuid}`) automatically resolve their OpenAPI schema from the named field on the model instead of `RouteModel::Key`. For manual `RouteModel` types without `#[model]`, add `#[openapi(model)]`.

```rust
use laravel::prelude::*;
use laravel_rust_openapi_doc::prelude::*;

/// Create a new project.
#[laravel::input]
#[derive(OpenApiSchema)]
#[validate(anyone)]
pub struct CreateProject {
    #[validate(required, min_length(3), max_length(100))]
    pub name: String,
    #[validate(required, email)]
    pub owner_email: String,
}

/// Fetch the currently authenticated user.
///
/// The `200` (`Json<User>`) and `401` (`Authenticated<User>`) responses are inferred
/// automatically from the handler signature; `response(...)` adds extra status codes
/// (such as domain errors) or overrides an inferred response.
#[openapi(
    operation_id = "users.me",
    response(status = 403, description = "Account suspended"),
)]
pub async fn show(Authenticated(user): Authenticated<User>) -> Json<User> {
    Json(user)
}
```

#### What is inferred automatically vs. `response(...)`

From the handler's Rust signature alone, `laravel-rust-openapi-doc` infers:
- **Success responses & pagination parameters**: `Json<T>` (`200`), `Created<T>` (`201`), `NoContent` (`204`), `laravel::Result<T>` (unwraps `T`), `Html`, `View`, `String`, `&'static str`, `File`, `Download`, `laravel::storage::FileResponse`, `Streamed` (emitting OpenAPI 3.1.0 `contentMediaType: "application/octet-stream"` without deprecated `format: "binary"`), `EventStream`, `JsonStream`, `Redirect`, `Page` (with the `inertia` feature), plus status/header tuple responses such as `(StatusCode, T)`, `([(K, V); N], T)`, `(StatusCode, [(K, V); N], T)`, `(HeaderMap, T)`, `(StatusCode, HeaderMap, T)`, `(AppendHeaders<I>, T)`, and `(StatusCode, AppendHeaders<I>, T)`. Returning `Paginator<T>` / `SimplePaginator<T>` automatically adds the optional `?page` query parameter, and `CursorPaginator<T>` adds `?cursor` (deduplicated if an explicit `Query<T>` already defines it).
- **Optional route parameters & redirects**: trailing optional segments such as `/archive/{year?}/{month?}` automatically expand into concrete OpenAPI paths (`/archive`, `/archive/{year}`, `/archive/{year}/{month}`) matching Laravel's matcher, and `route.redirect(...)` / `route.permanent_redirect(...)` document `302` / `301` responses with `Location` headers inside `.openapi().group(...)`.
- **RFC 9457 Problem Details (`application/problem+json`) & `#[derive(OpenApiErrors)]`**: every `.openapi()` route group automatically attaches `ProblemJsonMiddleware` and defaults `OpenApiConfig::error_response_format` to `ErrorResponseFormat::ProblemJson`, emitting `#/components/schemas/ProblemDetails` (and `#/components/schemas/ValidationError` for `422` validation failures) both in the spec and at runtime. Derive `#[derive(OpenApiErrors)]` on domain error enums/structs to auto-document grouped & deduplicated error responses and emit live RFC 9457 `type` fields (see [Typed Errors & RFC 9457 Problem Details](#5-typed-errors-deriveopenapierrors--rfc-9457-problem-details)).
- **Built-in extractors & standard errors**: `Valid<T>` / `ValidRequest<T>` (`400`, `422` `application/problem+json` with `ValidationError` schema, plus `401` + authentication when `T` has `#[validate(authenticated)]` and `403` when `T` has `#[validate(authorize(...))]`, switching automatically to `multipart/form-data` with inferred `encoding` when `T` contains `UploadedFile`), `Json<T>` (`400`, `415`, `422`), `laravel::axum::Form<T>` (`application/x-www-form-urlencoded` with `encoding`, `400`, `415`, `422`), `Query<T>` (`400` when any field is required), `Params<T>` / direct `#[model]` extractors (`post: Post`) / `Bound<M>` (`404`; resolves custom `{param:column}` keys like `{post:slug}` from the model's field schema, strips `.domain("{account}.example.com")` variables from URI path parameters, and emits operation-level `servers` with `ServerVariable` entries), `Authenticated<U>` (`401`), plus non-documenting/optional extractors `Option<Authenticated<U>>` (does not force `401` or security), `Auth<U>`, `EmailVerification<U>`, `Passwords<U>`, `Inject<T>`, `Section<T>`, `RequestId`, `Session`, `Request`, and `Inertia` / `Option<Inertia>` (with the `inertia` feature).
- **Built-in middleware & Precognition**:
  - `Throttle` → `429 Too Many Requests` (with `Retry-After`) plus `X-RateLimit-Limit` / `X-RateLimit-Remaining` headers on every response.
  - `RequireVerifiedEmail` → `403` (`Email address is not verified`).
  - `ValidateSignature` / `ValidateSignature::ignore(...)` → `signature` (required) & `expires` (optional) query parameters + `403`.
  - `LimitBody` / `LimitUploads` → `413 Content Too Large` (suppressed when explicitly disabled via `LimitBody::none()` / `LimitUploads::none()`).
  - `Timeout` → `503 Service Unavailable` (suppressed when explicitly disabled via `Timeout::none()`).
  - `RequireFeature` → `400` (`Required feature is not active`).
  - `.precognitive()` → optional `Precognition` and `Precognition-Validate-Only` request headers + `204` Precognition response (with `Precognition-Success` header).

Use `response(status = ..., description = "...", body = ..., content_type = "...", content(...), header(...))` (on `#[openapi(...)]`) or `.response(...)` / `.response_with(...)` / `.json_response::<T>(...)` / `.media_response::<T>(...)` / `.response_header(...)` (on a route) to:
- **Add extra responses** the signature cannot express (e.g. `403`, `409`, `429`, `304`, or custom error payloads via `body = ErrorDto` / `content_type = "application/problem+json"`).
- **Document non-JSON media types & response headers** (e.g. `text/csv`, `application/pdf`, multi-media content negotiation via `content(...)`, or `ETag` / `Content-Disposition` headers).
- **Override an inferred response** (e.g. customizing the `200` description or documenting a handler returning a dynamic `Response`).

### 5. Typed Errors (`#[derive(OpenApiErrors)]`) & RFC 9457 Problem Details

Every `.openapi()` route group automatically attaches `ProblemJsonMiddleware` and defaults `OpenApiConfig::error_response_format` to `ErrorResponseFormat::ProblemJson`, keeping the generated OpenAPI specification and live runtime HTTP error responses aligned on RFC 9457 `application/problem+json`:

- **Runtime error formatting (`ProblemJsonMiddleware`)**: errors returned from any `.openapi()` endpoint render with `Content-Type: application/problem+json` and `{ "title", "status", "detail" }`, plus:
  - `"type"` whenever the error (or any cause in its `error.chain()`, including `.context(...)`-wrapped errors) declares `#[error_type("...")]` or `#[openapi(type = "...")]` via `#[derive(OpenApiErrors)]` (omitted when not declared).
  - `"errors"` for `422` `Valid<T>` / `InvalidInput` validation failures (even when session middleware is active and `Accept: application/json` is omitted).
  - Non-body headers such as `Retry-After` and `X-RateLimit-*` are preserved; non-error responses, responses already returning `application/problem+json`, and routes outside `.openapi()` are left untouched.
- **OpenAPI error schemas**: inferred `4xx`/`5xx` error responses default to `application/problem+json` with `#/components/schemas/ProblemDetails` (`required: ["title", "status", "detail"]`, optional `type` and `instance`), while `422` validation responses emit `#/components/schemas/ValidationError` (`required: ["title", "status", "detail", "errors"]`).

#### Deriving `OpenApiErrors` on domain error enums and structs

Place `#[derive(OpenApiErrors)]` directly alongside `thiserror::Error` and `laravel::errors::Status`. It reuses `#[status(...)]` and `#[error("...")]` and supports container- and variant-level customization:

- **`#[status(401)]` / `#[status(StatusCode::CONFLICT)]`** (or `#[openapi(status = ...)]`): sets the HTTP status code on a variant or container (defaults to `500` if omitted on both).
- **`#[error("...")]` / `#[openapi(detail = "...")]`**: populates the RFC 9457 `detail` in OpenAPI examples (`#[openapi(detail = "...")]` overrides `#[error("...")]`, useful when `thiserror` uses format placeholders like `"{0}"`).
- **`#[error_type("...")]` / `#[openapi(type = "...")]`**: sets the machine-readable RFC 9457 `type` field for both OpenAPI examples and live runtime responses (`OpenApiErrors::error_type(&self)`).
- **`///` doc comments / `#[openapi(description = "...")]`**: sets the OpenAPI response description (falling back to `detail`, then the HTTP reason phrase).
- **`#[openapi(example_name = "...")]`**: overrides the named example key when multiple variants share a status code (defaults to the Rust variant name).
- **`#[openapi(skip)]`**: excludes internal/non-public variants from the OpenAPI spec.
- **`#[openapi(flatten)]` & `#[error(transparent)]`**: `#[openapi(flatten)]` on a single-field variant delegates both documented variants and runtime `error_type(&self)` to the inner `OpenApiErrors` type. On non-generic enums, `#[error(transparent)]` without an explicit `#[status(...)]` automatically looks up registered inner `OpenApiErrors` variants via `inventory` without requiring an `OpenApiErrors` bound on the inner type.
- **`#[openapi(body = CustomDto)]` & `#[openapi(content_type = "...")]`**: overrides the response body schema (and optional media type, defaulting to `application/problem+json`) on a container or variant; mixed schemas under the same status code merge via `oneOf`.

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

    #[error("Internal database failure")]
    #[openapi(skip)]
    Internal,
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

    /// Automatically inherits `QuotaExceededError` variants without requiring a trait bound.
    #[error(transparent)]
    Quota(#[from] QuotaExceededError),
}
```

#### Attaching errors to handlers, routes & groups

Non-generic `#[derive(OpenApiErrors)]` types auto-register via `inventory`, so errors can be attached in four ways:

1. **Automatic inference from concrete return types**: handlers returning `Result<T, MyError>` automatically document all variants of `MyError` without any extra attribute.
2. **Handler attribute (`#[openapi(errors(...))]` / `#[openapi(error = ...)]`)**: attach one or more error types when the handler returns type-erased `laravel::Result<T>` (or for generic error types).
3. **Group level (`.errors::<E>()`)**: apply shared errors to every route (and `openapi_resource!`) inside an `OpenApiGroup` or nested `OpenApiRouter`.
4. **Route level (`.errors::<E>()`)**: attach errors fluently on an individual `OpenApiRoute`.

```rust
use laravel::prelude::*;
use laravel_rust_openapi_doc::prelude::*;

// 1. Concrete `Result<T, RunnerPairingError>` infers 401, 409, and 410 automatically
pub async fn poll_concrete() -> Result<Json<PollStatus>, RunnerPairingError> {
    Err(RunnerPairingError::AlreadyApproved)
}

// 2. Type-erased `laravel::Result<T>` declares error enums explicitly via `#[openapi(errors(...))]`
#[openapi(
    summary = "Poll runner pairing status",
    errors(RunnerPairingError),
    // Or single-type shorthand: `error = QuotaExceededError`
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

- **Grouping & deduplication**: variants collected from the return type, enclosing groups, handler `#[openapi(errors(...))]`, and route `.errors::<E>()` are grouped by HTTP status code and deduplicated by `(status, error_type, detail)`. A status with one variant emits a singular `example` (e.g. `401` → `{ "type": "INVALID_POLL_SECRET", "title": "Unauthorized", "status": 401, "detail": "Invalid pairing poll secret." }`); a status with multiple distinct variants emits a bulleted Markdown `description` and named `examples` keyed by variant name (e.g. `410` → `Expired` and `AlreadyConsumed`).
- **Precedence**: `OpenApiErrors` responses preserve headers/links already inferred on the same status (such as `Throttle`'s `429` `Retry-After` / `X-RateLimit-*` headers), and explicit `#[openapi(response(status = ..., ...))]` or route `.response(...)` overrides them.

#### Customizing or opting out of Problem Details

Override the default inferred error schema globally on `OpenApiConfig` — and optionally remove `ProblemJsonMiddleware` on a group or route with `.without_middleware::<ProblemJsonMiddleware>()` if you want Laravel's default runtime error rendering:

```rust
use laravel_rust_openapi_doc::{OpenApiConfig, ProblemJsonMiddleware};

// Spec configuration options on `OpenApiConfig`:
config.section_mut::<OpenApiConfig>().laravel_json_errors(); // `{ "message": "..." }` (`application/json`)
// config.section_mut::<OpenApiConfig>().problem_json_errors(); // RFC 9457 `application/problem+json` (default)
// config.section_mut::<OpenApiConfig>().error_response::<MyError>("application/problem+json");
// config.section_mut::<OpenApiConfig>().error_response_json::<MyError>();
// config.section_mut::<OpenApiConfig>().empty_error_responses();

// Opt out of runtime `ProblemJsonMiddleware` on a specific OpenAPI group or route:
route
    .openapi()
    .without_middleware::<ProblemJsonMiddleware>()
    .group(|route| {
        route.get("/legacy", legacy::show);
    });
```

### 6. Per-Group & Per-Route Security

OpenAPI declares all security schemes once under `components.securitySchemes`, while each group or route gets its own `security` array.

#### Supported OpenAPI 3.1.0 security schemes

`SecurityScheme` supports all five OpenAPI 3.1.0 scheme types:

- **HTTP** (`type: "http"`): `SecurityScheme::bearer(...)`, `SecurityScheme::bearer_jwt(...)`, `SecurityScheme::basic(...)`, or `SecurityScheme::http(scheme, description)` for any RFC 7235 / IANA scheme (such as `"digest"` or `"dpop"`), optionally chained with `.bearer_format(...)`.
- **API Key** (`type: "apiKey"`): `SecurityScheme::api_key_header(...)`, `SecurityScheme::api_key_query(...)`, `SecurityScheme::api_key_cookie(...)`.
- **OAuth 2.0** (`type: "oauth2"`): `SecurityScheme::oauth2(flows, description)` using `OAuthFlows` (`implicit`, `password`, `client_credentials`, `authorization_code`) and `OAuthFlow` (`.refresh_url(...)`, `.scope(...)`, `.scopes(...)`), paired with `SecurityRequirement::scoped(...)` / `.and_scoped(...)` on routes or guards.
- **OpenID Connect** (`type: "openIdConnect"`): `SecurityScheme::open_id_connect(discovery_url, description)`.
- **Mutual TLS** (`type: "mutualTLS"`, OpenAPI 3.1.0): `SecurityScheme::mutual_tls(description)`.

```rust
use laravel_rust_openapi_doc::{OAuthFlow, OAuthFlows, OpenApiConfig, SecurityRequirement, SecurityScheme};

config
    .section_mut::<OpenApiConfig>()
    .security_scheme(
        "OAuth2",
        SecurityScheme::oauth2(
            OAuthFlows::new()
                .authorization_code(
                    OAuthFlow::authorization_code(
                        "https://auth.example.com/oauth/authorize",
                        "https://auth.example.com/oauth/token",
                    )
                    .refresh_url("https://auth.example.com/oauth/refresh")
                    .scope("read:projects", "Read projects")
                    .scope("write:projects", "Create and update projects"),
                )
                .client_credentials(
                    OAuthFlow::client_credentials("https://auth.example.com/oauth/token")
                        .scopes([("service:sync", "Internal sync access")]),
                ),
            "OAuth 2.0 authentication",
        ),
    )
    .security_scheme("ClientCert", SecurityScheme::mutual_tls("Client TLS certificate"))
    .security_scheme("DigestAuth", SecurityScheme::http("digest", "HTTP Digest auth"));

// Require OAuth2 scopes (or combine mTLS + scoped OAuth2 with AND semantics)
route.get("/projects", projects::index)
    .security(SecurityRequirement::scoped("OAuth2", ["read:projects"]));
route.post("/sync", internal::sync)
    .security(SecurityRequirement::scheme("ClientCert").and_scoped("OAuth2", ["service:sync"]));
```

#### Automatic mapping by guard or middleware

```rust
config
    .section_mut::<OpenApiConfig>()
    .security_scheme("BearerAuth", SecurityScheme::bearer("User token"))
    .security_scheme("ApiKey", SecurityScheme::api_key_header("x-api-key", "Service key"))
    .guard_security::<UserTokens>(SecurityRequirement::scheme("BearerAuth"))
    .guard_security::<ServiceTokens>(SecurityRequirement::all(["BearerAuth", "ApiKey"]));
```

Each route group with a different `Authenticate::via::<...>()` automatically receives its matching security requirement and a `401` response:

```rust
route.prefix("/users").middleware(Authenticate::via::<UserTokens>()).openapi().group(|route| {
    route.get("/me", users::show); // [{ "BearerAuth": [] }]
});

route.prefix("/internal").middleware(Authenticate::via::<ServiceTokens>()).openapi().group(|route| {
    route.post("/sync", internal::sync); // [{ "BearerAuth": [], "ApiKey": [] }]
});
```

#### Stateless guard chains (`.or::<G2>()`, `.or_session()`, `.optional()`)

Because Laravel stores `.or::<G2>()`, `.or_session()`, and `.optional()` as runtime fields on `AuthenticateVia<G>`, attach chained guards through `.openapi().middleware(...)` (or `.authenticate(...)` on an OpenAPI group/route) so `laravel-rust-openapi-doc` inspects the full chain before Laravel erases it:

```rust
config
    .section_mut::<OpenApiConfig>()
    .security_for_guard::<ApiTokens>("BearerAuth", SecurityScheme::bearer("API token"))
    .security_for_guard::<DeviceTokens>("DeviceKey", SecurityScheme::api_key_header("x-device-key", "Device key"))
    .security_for_session("SessionCookie", SecurityScheme::api_key_cookie("laravel_session", "Session cookie"));

route
    .prefix("/feed")
    .openapi()
    .middleware(
        Authenticate::via::<ApiTokens>()
            .or::<DeviceTokens>()
            .or_session()
            .optional(),
    )
    .group(|route| {
        // security: [{ "BearerAuth": [] }, { "DeviceKey": [] }, { "SessionCookie": [] }, {}]
        // No mandatory `401` response is added when `.optional()` is used with `Option<Authenticated<User>>`.
        route.get("/", feed::index);
    });
```

- Every guard registered with `guard_security::<G>()` / `security_for_guard::<G>()` (or `register_guard::<G>()` when using only `default_auth_security`) is inspected automatically in `.openapi().middleware(...)` and `OpenApiRoute::middleware(...)`.
- For unregistered guards, `.authenticate(Authenticate::via::<G>()...)` inspects any `AuthenticateVia<G>` chain directly.
- `.optional()` appends `{}` (OpenAPI's anonymous security requirement) and omits the automatic `401` response unless the handler extracts non-optional `Authenticated<U>` or another required auth middleware is active.

#### Explicit overrides on groups, routes, or handlers

```rust
// AND semantics (both required together)
route.openapi().security("BearerAuth+ApiKey").group(|route| { ... });

// OR semantics (either scheme accepted)
route.openapi().security("BearerAuth").security("ApiKey").group(|route| { ... });

// Optional auth manually (emits `[{ "BearerAuth": [] }, {}]` with no mandatory 401)
route.openapi().security("BearerAuth").security(SecurityRequirement::anonymous()).group(|route| { ... });

// Explicitly public (emits `security: []`)
route.openapi().public().group(|route| { ... });

// On a handler via `#[openapi(...)]`
#[openapi(security("BearerAuth+ApiKey"))] // AND
// #[openapi(security("BearerAuth", "ApiKey"))] // OR
// #[openapi(public)] // security: []
```

**Precedence** (highest to lowest): route/group `.public()` / `.security(...)` → handler `#[openapi(public / security(...))]` → matched `guard_security` / `middleware_security` rules → `default_auth_security` (triggered only by `Authenticated<U>`, `Authenticate`, or `Authenticate::via::<G>()`, never by guest-only middleware like `RedirectIfAuthenticated`).

### 7. Servers, Server Variables & Domain Routing

OpenAPI 3.1.0 `servers` and `ServerVariable` (`enum`, `default`, `description`) are supported at the document root (`OpenApiSpec.servers`), path level (`PathItem.servers`), and operation level (`OperationSpec.servers`).

#### Top-level servers with URL template variables

```rust
use laravel_rust_openapi_doc::{OpenApiConfig, Server, ServerVariable};

config.section_mut::<OpenApiConfig>().server(
    Server::new("https://{env}.api.example.com:{port}")
        .description("Primary API")
        .variable(
            "env",
            ServerVariable::new("prod")
                .enum_values(["prod", "staging"])
                .description("Deployment environment"),
        )
        .variable(
            "port",
            ServerVariable::new("443").enum_values(["443", "8443"]),
        ),
);
```

#### Automatic operation `servers` for `.domain(...)` routes

Routes registered under Laravel's `.domain("{account}.example.com")` (or multi-variable / static hosts like `.domain("{region}.{account}.example.com")` or `.domain("admin.example.com")`) keep URI path parameters clean while emitting operation-level `servers` with `Server.variables` so subdomain parameters are preserved in the generated spec:

- **Schema-backed inference**: when a handler extracts domain parameters via `Params<T>` (struct or tuple), `enum` values, `default` values, and doc-comment descriptions are inferred onto the corresponding `ServerVariable` (defaulting to the first enum value or the variable name when omitted).
- **Config server matching**: if a top-level `OpenApiConfig::server(...)` already matches the domain host template, the operation reuses its scheme, description, and custom variable metadata.
- **Explicit overrides**: override group, route, or resource-action servers directly via `.server(...)` / `.servers(...)` (and `.server_for(...)` on resources):

```rust
use laravel_rust_openapi_doc::prelude::*;

// Automatically emits `servers: [{ url: "https://{account}.example.com", variables: { account: { default: "account" } } }]`
route.domain("{account}.example.com").openapi().group(|route| {
    route.get("/users/{user}", tenant_user);
});

// Explicit group-level and route-level overrides
route
    .openapi()
    .server(Server::new("https://edge.example.com").description("Edge cluster"))
    .group(|route| {
        route.get("/status", status);
        route.post("/upload", upload).server(
            Server::new("https://{bucket}.uploads.example.com")
                .description("Direct upload endpoint")
                .variable("bucket", ServerVariable::new("primary").enum_values(["primary", "archive"])),
        );
    });
```

### 8. Webhooks & Callbacks (OpenAPI 3.1.0)

`laravel-rust-openapi-doc` models OpenAPI 3.1.0 top-level `webhooks`, operation-level `callbacks` (`CallbackSpec`), and reusable `components.callbacks` / `components.pathItems` — automatically registering every referenced `OpenApiSchema` payload and response DTO into `components.schemas`.

#### Top-level `webhooks` and reusable `components.pathItems`

Register incoming webhooks on `OpenApiConfig` with `.json_webhook::<T>(...)`, `.webhook_with(...)` (schema-aware), or `.webhook(...)` (including `PathItem::component(...)` references into `components.pathItems`):

```rust
use laravel_rust_openapi_doc::{
    OpenApiConfig, OperationSpec, ParameterSpec, PathItem, RequestBodySpec, ResponseSpec,
};
use serde_json::json;

config
    .section_mut::<OpenApiConfig>()
    // Quick JSON POST webhook (registers `OrderCreatedEvent` in `components.schemas`)
    .json_webhook::<OrderCreatedEvent>(
        "order.created",
        "Dispatched when a new order is created",
    )
    // Custom PathItem with headers, operationId, tags, and typed ack response
    .webhook_with("order.fulfilled", |registry| {
        let payload = OrderCreatedEvent::schema_ref(registry);
        let ack = WebhookAck::schema_ref(registry);
        PathItem::new()
            .summary("Order fulfillment webhook")
            .parameter(
                ParameterSpec::header("X-Webhook-Signature", json!({ "type": "string" }))
                    .description("HMAC-SHA256 webhook signature")
                    .required(true),
            )
            .post(
                OperationSpec::new()
                    .operation_id("webhooks.order_fulfilled")
                    .tag("Webhooks")
                    .request_body(RequestBodySpec::json(payload))
                    .response("200", ResponseSpec::json("Acknowledged", ack)),
            )
    })
    // Reusable path item under `components.pathItems` referenced by `$ref`
    .path_item_component_with("OrderCancelledHook", |registry| {
        PathItem::new().post(
            OperationSpec::new()
                .summary("Order cancelled")
                .request_body(RequestBodySpec::json(OrderCancelledEvent::schema_ref(registry)))
                .response("200", ResponseSpec::empty("Webhook received")),
        )
    })
    .webhook("order.cancelled", PathItem::component("OrderCancelledHook"));
```

#### Operation `callbacks` and reusable `components.callbacks`

Attach out-of-band callbacks on routes (`.json_callback::<T>(...)`, `.callback_with(...)`, `.callback(...)`), on resource actions (`.json_callback_for::<T>(...)`, `.callback_for(...)`), or directly on handlers with `#[openapi(callback(...))]`:

```rust
use laravel_rust_openapi_doc::prelude::*;

// Reusable callback registered on `OpenApiConfig` -> `components.callbacks.AuditCallback`
config.section_mut::<OpenApiConfig>().callback_component_with("AuditCallback", |registry| {
    CallbackSpec::post(
        "{$request.header.X-Audit-Url}",
        OperationSpec::new()
            .summary("Audit notification")
            .request_body(RequestBodySpec::json(AuditEvent::schema_ref(registry)))
            .response("204", ResponseSpec::empty("No Content")),
    )
});

// Handler-level callbacks via `#[openapi(callback(...))]` (same `name` merges expressions)
#[openapi(
    summary = "Start background export",
    callback(
        name = "jobLifecycle",
        expression = "{$request.body#/successUrl}",
        summary = "Export completed",
        body = JobCompletedEvent,
        response_status = 202,
        response_description = "Callback accepted",
        response_body = WebhookAck
    ),
    callback(
        name = "jobLifecycle",
        expression = "{$request.body#/failureUrl}",
        method = "put",
        summary = "Export failed",
        body = JobFailedEvent
    ),
    callback(name = "audit", component = "AuditCallback")
)]
pub async fn start_export(Valid(input): Valid<StartExport>) -> Created<ExportJob> { ... }

// Route-level & resource-level fluent callbacks (override handler callbacks of the same name)
route.openapi().group(|route| {
    route
        .post("/payments", payments::store)
        .json_callback::<PaymentUpdateEvent>(
            "onPaymentStatus",
            "{$request.body#/webhookUrl}",
            "Payment status changed",
        )
        .callback("audit", CallbackSpec::component("AuditCallback"));

    openapi_resource!(exports)
        .json_callback_for::<JobProgressEvent>(
            Action::Store,
            "onProgress",
            "{$request.body#/callbackUrl}",
            "Export progress update",
        );
});
```

### 9. Multipart & Form Encoding (OpenAPI 3.1.0)

`MediaTypeSpec` supports OpenAPI 3.1.0's `encoding` map (`EncodingSpec`: `contentType`, `headers`, `style` via `EncodingStyle`, `explode`, and `allowReserved`) for `multipart/*` and `application/x-www-form-urlencoded` request bodies (`application/json` bodies always omit `encoding`).

- **Automatic inference from `#[validate(...)]`**: whenever a `Valid<T>` / `ValidRequest<T>` input contains `UploadedFile`, the request body switches to `multipart/form-data` and infers `encoding.<property>.contentType` from `#[validate(mimes("image/png", "image/jpeg"))]` (joining MIME types with `", "`), `#[validate(image)]` (`"image/*"`), `#[validate(json)]` (`"application/json"`), and `#[validate(each(image | mimes(...)))]` on `Vec<UploadedFile>` — using each field's serialized serde wire name.
- **Declarative field overrides (`#[openapi(encoding(...))]`)**: declare `content_type`, `style` (`"form"`, `"spaceDelimited"`, `"pipeDelimited"`, `"deepObject"`), `explode`, `allow_reserved`, and repeatable part `header(name = "...", description = "...", schema = Type)` directly on `#[derive(OpenApiSchema)]` fields (for both `multipart/form-data` uploads and `laravel::axum::Form<T>` `application/x-www-form-urlencoded` payloads):

```rust
use laravel::axum::Form;
use laravel::prelude::*;
use laravel_rust_openapi_doc::prelude::*;

#[laravel::input]
#[derive(OpenApiSchema)]
#[validate(anyone)]
pub struct UploadProfileMedia {
    /// Automatically emits `encoding.avatar.contentType = "image/png, image/jpeg"`
    #[validate(file, image, mimes("image/png", "image/jpeg"))]
    pub avatar: UploadedFile,
    /// Explicit part contentType and custom multipart part headers
    #[validate(file, image)]
    #[openapi(encoding(
        content_type = "image/webp",
        header(name = "X-File-Checksum", description = "SHA-256 hex digest"),
    ))]
    pub banner: UploadedFile,
    #[openapi(encoding(content_type = "application/json"))]
    pub metadata: MediaMetadata,
}

#[derive(serde::Deserialize, OpenApiSchema)]
pub struct SearchForm {
    #[openapi(encoding(style = "pipeDelimited", explode = false, allow_reserved = true))]
    pub tags: Vec<String>,
}

// Route-level overrides: `.encoding(...)`, `.encodings(...)`, or `.request_body_with(...)`
route.openapi().group(|route| {
    route.post("/profile/media", upload_media);
    route.post("/search", |Form(form): Form<SearchForm>| async { NoContent });
    route
        .post("/avatars", upload_avatar)
        .encoding(
            "avatar",
            EncodingSpec::new()
                .content_type("image/png, image/jpeg")
                .header(
                    "X-Upload-Token",
                    HeaderSpec::new(serde_json::json!({ "type": "string" }))
                        .description("Upload verification token"),
                ),
        );
});
```

- **Typed `spec.rs` builders**: build encoded request bodies programmatically with `RequestBodySpec::multipart(schema)`, `RequestBodySpec::form_urlencoded(schema)`, `RequestBodySpec::from_media(...)`, `MediaTypeSpec::new(schema).encoding(...)`, `EncodingSpec`, `EncodingStyle`, and `HeaderSpec::new(schema).description(...)`.

### 10. Parameter Serialization, `content`, Ad-Hoc Parameters & Non-JSON Responses

`ParameterSpec` supports the full OpenAPI 3.1.0 Parameter Object: `style` (`ParameterStyle`: `Matrix`, `Label`, `Form`, `Simple`, `SpaceDelimited`, `PipeDelimited`, `DeepObject`), `explode`, `allowReserved`, `allowEmptyValue`, `content` (mutually exclusive alternative to `schema`, e.g. for JSON-encoded query parameters), `example`, and named `examples` (`ExampleSpec`: inline `value`, `externalValue`, or `$ref` via `ExampleSpec::component(...)`).

#### Handler declarations via `#[openapi(...)]`

Declare ad-hoc `header`, `cookie`, `query`, or `path` parameters (or override inferred `Query<T>` / path parameters), non-JSON response media types, multi-media content negotiation, and response headers directly on handlers:

```rust
use laravel::prelude::*;
use laravel_rust_openapi_doc::prelude::*;

#[openapi(
    summary = "Search and export reports",
    // Full `parameter(...)` form with OpenAPI 3.1.0 serialization + named examples
    parameter(
        name = "tags",
        in = "query",
        description = "Pipe-delimited tags",
        schema = Vec<String>,
        style = "pipeDelimited",
        explode = false,
        allow_reserved = true,
        example(name = "single", summary = "One tag", value = ["rust"]),
        example(name = "multi", summary = "Multiple tags", value = ["rust", "openapi"]),
    ),
    // OpenAPI 3.1.0 `content`-backed parameter (omits `schema`, registers `FilterCriteria`)
    parameter(
        name = "filter",
        in = "query",
        description = "JSON-encoded filter object",
        content_type = "application/json",
        schema = FilterCriteria,
    ),
    // Concise location shorthands (`header`, `cookie`, `query`)
    header(name = "X-Request-Id", description = "Correlation ID", required, schema = Uuid),
    cookie(name = "preferred_locale", description = "Locale preference", example = "en-US"),
    query(name = "include_archived", allow_empty_value, schema = bool),
    // Multi-media response + response headers (or single non-JSON `content_type = "application/pdf"`)
    response(
        status = 200,
        description = "Report in JSON or CSV",
        content(content_type = "application/json", body = ReportDto),
        content(content_type = "text/csv", body = String, example = "id,total\n1,42"),
        header(name = "X-Report-Version", description = "Report schema version", required),
        header(name = "X-Row-Count", schema = u64),
    ),
    response(
        status = 304,
        description = "Not Modified",
        header(name = "ETag", required),
    ),
)]
pub async fn export_reports(Query(q): Query<SearchQuery>) -> laravel::http::Response { ... }
```

#### Group, route & resource fluent API

Attach ad-hoc parameters, non-JSON responses, and response headers fluently on `OpenApiGroup`, `OpenApiRoute`, or `OpenApiResourceRoutes` (precedence: route > handler `#[openapi(...)]` > group > inferred extractors, matching headers case-insensitively):

```rust
use laravel_rust_openapi_doc::prelude::*;
use serde_json::json;

route
    .openapi()
    // Group-level header inherited by every route in this group
    .parameter(
        ParameterSpec::header("X-Api-Version", json!({ "type": "string" }))
            .description("API version date")
            .example(json!("2026-01")),
    )
    .group(|route| {
        route
            .get("/reports/current", reports::current)
            // Ad-hoc typed parameters
            .header_param::<Uuid>("X-Idempotency-Key", "Retry token", false)
            .cookie_param::<String>("session_region", "Sticky routing region", false)
            .query_param::<u32>("limit", "Max rows to return", false)
            // Schema-aware `content`-backed parameter
            .parameter_with(|registry| {
                ParameterSpec::with_content(
                    "filter",
                    ParameterLocation::Query,
                    "application/json",
                    MediaTypeSpec::new(FilterCriteria::schema_ref(registry)),
                )
            })
            // Non-JSON response media type
            .media_response::<ProblemDto>("400", "application/problem+json", "Invalid filter")
            // Schema-aware response with headers & multiple media types
            .response_with("406", |registry| {
                ResponseSpec::media("Not Acceptable", "application/problem+json", ProblemDto::schema_ref(registry))
                    .header("Vary", HeaderSpec::new(json!({ "type": "string" })).example(json!("Accept")))
            })
            // Attach response headers onto an inferred `200` response without replacing its body
            .response_header("200", "ETag", HeaderSpec::new(json!({ "type": "string" })).required(true))
            .response_header_with("200", "X-Trace-Id", |registry| {
                HeaderSpec::new(Uuid::schema_ref(registry)).description("Distributed trace ID")
            });
    });
```

### 11. Examples (`ExampleSpec`, `components.examples`) & Request Body Metadata

`laravel-rust-openapi-doc` supports OpenAPI 3.1.0 **Example Objects** (`ExampleSpec`: `summary`, `description`, inline `value`, `externalValue`, or `$ref`), named `examples` maps on `MediaTypeSpec`, `ParameterSpec`, `HeaderSpec`, and `Components` (`components.examples`), plus macro and fluent builder APIs for `RequestBodySpec.description`, `RequestBodySpec.required`, and request/response `MediaTypeSpec.example` / `examples` (enforcing OpenAPI 3.1.0 mutual exclusivity between singular `example` and named `examples`).

#### Reusable `components.examples`

Register shared examples once on `OpenApiConfig` and reference them from parameters, headers, request bodies, or responses via `ExampleSpec::component(...)` or `example(name = "...", component = "...")`:

```rust
use laravel_rust_openapi_doc::{ExampleSpec, OpenApiConfig};
use serde_json::json;

config
    .section_mut::<OpenApiConfig>()
    .example_component(
        "DefaultProject",
        ExampleSpec::new(json!({
            "name": "Starter",
            "owner_email": "starter@example.com"
        }))
        .summary("Starter project")
        .description("Minimal valid project payload"),
    )
    .example_components([(
        "ExternalProject",
        ExampleSpec::external("https://example.com/examples/project.json")
            .summary("Loaded from external URL"),
    )]);
```

#### Handler `#[openapi(request_body(...))]` & JSON literal examples

Augment an inferred `Valid<T>` / `Json<T>` / `Form<T>` request body with `description`, `required`, singular `example = ...` (supporting JSON object/array literals directly), or repeatable named `example(...)` entries — or declare an explicit / multi-media request body via `body = Type`, `content_type = "..."`, or repeatable `content(...)`:

```rust
use laravel::prelude::*;
use laravel_rust_openapi_doc::prelude::*;

#[openapi(
    summary = "Create a project",
    request_body(
        description = "Project creation payload",
        example(
            name = "minimal",
            summary = "Minimal project",
            description = "Only required fields",
            value = { "name": "Acme", "owner_email": "alice@example.com" },
        ),
        example(
            name = "external",
            summary = "External payload",
            external_value = "https://example.com/examples/project.json",
        ),
        example(name = "shared", component = "DefaultProject"),
    ),
    response(
        status = 201,
        description = "Project created",
        body = ProjectDto,
        example(name = "created", summary = "Created project", value = { "id": 1, "name": "Acme" }),
        header(
            name = "X-Request-Id",
            description = "Correlation ID",
            example(name = "sample", summary = "UUID example", value = "550e8400-e29b-41d4-a716-446655440000"),
        ),
    ),
)]
pub async fn store(Valid(input): Valid<CreateProject>) -> Created<ProjectDto> { ... }
```

#### Route-level fluent API & `spec.rs` builders

Attach `RequestBodySpec.description`, `required`, and request/response examples onto inferred (or explicit) bodies and responses directly on `OpenApiRoute`, or build them programmatically with `RequestBodySpec`, `ResponseSpec`, `MediaTypeSpec`, `ParameterSpec`, `HeaderSpec`, and `ExampleSpec`:

```rust
use laravel_rust_openapi_doc::prelude::*;
use serde_json::json;

route.openapi().group(|route| {
    route
        .post("/projects", projects::store)
        .request_body_description("Project creation payload")
        .request_body_example(json!({ "name": "Acme", "owner_email": "alice@example.com" }))
        .response_example("201", json!({ "id": 1, "name": "Acme" }))
        .response_named_example(
            "422",
            "missing_name",
            ExampleSpec::new(json!({
                "title": "Unprocessable Entity",
                "status": 422,
                "detail": "The name field is required.",
                "errors": { "name": ["The name field is required."] }
            }))
            .summary("Validation failure"),
        );

    route
        .post("/projects/bulk", projects::bulk_store)
        .request_body_description("Bulk project creation payload")
        .request_body_examples([
            ("default", ExampleSpec::component("DefaultProject")),
            ("external", ExampleSpec::component("ExternalProject")),
        ]);
});
```

### 12. Reusable Components, `$ref` Objects, Links, Rich Headers, `externalDocs` & `x-*` Extensions

`laravel-rust-openapi-doc` implements the full OpenAPI 3.1.0 document model:

- **Strict OpenAPI 3.1.0 `License` exclusivity**: `License` models `identifier` (SPDX expression) and `url` via the mutually exclusive `LicenseSource` enum (`License::with_identifier(...)`, `License::with_url(...)`, `.identifier(...)`, `.url(...)`), making it impossible to emit both `license.identifier` and `license.url` simultaneously.
- **Specification Extensions (`x-*`)**: every extensible OpenAPI object (`OpenApiSpec`, `Info`, `Contact`, `License`, `Server`, `ServerVariable`, `Tag`, `ExternalDocumentation`, `PathItem`, `OperationSpec`, `ParameterSpec`, `RequestBodySpec`, `MediaTypeSpec`, `EncodingSpec`, `ResponseSpec`, `LinkSpec`, `HeaderSpec`, `ExampleSpec`, `CallbackSpec`, `Components`, `SecurityScheme` / `SecuritySchemeSpec`, `OAuthFlows`, `OAuthFlow`, `XmlSpec`, `DiscriminatorSpec`, and schemas) supports `.extension(key, value)` / `.extensions(...)` (automatically normalizing keys to start with `x-`), plus `#[openapi(extension(key = "x-...", value = ...))]` on handlers, structs, and fields.
- **Root, Tag & Operation `externalDocs` + `jsonSchemaDialect`**: configure `jsonSchemaDialect` (e.g. `JSON_SCHEMA_DIALECT_2020_12` or `OPENAPI_JSON_SCHEMA_DIALECT`) and `ExternalDocumentation` on `OpenApiConfig`, `Tag`, `OperationSpec`, `OpenApiRoute`, or via `#[openapi(external_docs(url = "...", description = "..."))]`.
- **All 10 `components` collections & OpenAPI 3.1.0 `Reference` (`RefOr<T>`)**: register reusable `schemas`, `responses`, `parameters`, `examples`, `requestBodies`, `headers`, `securitySchemes`, `links`, `callbacks`, and `pathItems` on `OpenApiConfig` (or `Components`), and reference any non-schema component with `Reference` (supporting OpenAPI 3.1.0 sibling `summary` and `description`) from fluent routes or `#[openapi(...)]` handler attributes.
- **Path-level `PathItem` metadata**: configure path-level `$ref`, `summary`, `description`, `servers`, shared `parameters`, and `x-*` extensions via `OpenApiConfig::path_item(...)` / `.path_item_with(...)` (automatically merged onto generated routes for that path).
- **Response `links` (`LinkSpec`)**: connect response payloads to follow-up operations with `operationId` or `operationRef`, `parameters`, `requestBody`, `description`, `server`, or `Reference::link(...)` via `ResponseSpec::link(...)`, `OpenApiRoute::response_link(...)`, or `#[openapi(response(..., link(...)))]`.
- **Full `HeaderSpec`**: supports `required`, `deprecated`, `style` (`ParameterStyle`), `explode`, mutually exclusive `schema` or `content` (`HeaderSpec::with_content(...)`), singular `example`, named `examples` (including `Reference::example(...)`), and `x-*` extensions.

```rust
use laravel_rust_openapi_doc::{
    ExternalDocumentation, HeaderSpec, JSON_SCHEMA_DIALECT_2020_12, LinkSpec, OpenApiConfig,
    ParameterSpec, ParameterStyle, PathItem, Reference, RequestBodySpec, ResponseSpec, Server, Tag,
};
use serde_json::json;

config
    .section_mut::<OpenApiConfig>()
    .json_schema_dialect(JSON_SCHEMA_DIALECT_2020_12)
    .external_docs(
        ExternalDocumentation::new("https://docs.example.com")
            .description("API reference portal"),
    )
    .extension("x-api-family", json!("commerce"))
    .info_extension("x-logo", json!({ "url": "https://example.com/logo.svg" }))
    .tag(
        Tag::new("Orders")
            .description("Order lifecycle")
            .external_docs(ExternalDocumentation::new("https://docs.example.com/orders"))
            .extension("x-displayName", json!("Orders & Fulfillment")),
    )
    .parameter_component(
        "TenantHeader",
        ParameterSpec::header("X-Tenant-Id", json!({ "type": "string" })).required(true),
    )
    .response_component("NotFound", ResponseSpec::empty("Resource not found"))
    .request_body_component_with("OrderPayload", |registry| {
        RequestBodySpec::json(OrderDto::schema_ref(registry))
    })
    .header_component(
        "RatePolicy",
        HeaderSpec::new(json!({ "type": "string" }))
            .style(ParameterStyle::Simple)
            .explode(false),
    )
    .link_component(
        "GetOrder",
        LinkSpec::operation_id("orders.show")
            .parameter("order", json!("$response.body#/id"))
            .description("Fetch the created order"),
    )
    .path_item(
        "/api/orders/{order}",
        PathItem::new()
            .summary("Order resource")
            .server(Server::new("https://orders.api.example.com"))
            .parameter(Reference::parameter("TenantHeader").summary("Tenant header")),
    );

#[openapi(
    operation_id = "orders.store",
    external_docs(url = "https://docs.example.com/orders/create", description = "Creation guide"),
    extension(key = "x-stability", value = "stable"),
    parameter(component = "TenantHeader", summary = "Tenant ID"),
    request_body(component = "OrderPayload", description = "Order creation body"),
    response(
        status = 201,
        description = "Order created",
        body = OrderDto,
        header(name = "X-Rate-Policy", component = "RatePolicy"),
        header(name = "X-Meta", content_type = "application/json", schema = HeaderMetaDto),
        link(name = "Self", component = "GetOrder", summary = "Fetch created order"),
    ),
    response(status = 404, component = "NotFound", summary = "Item not found"),
)]
pub async fn store_order() -> Created<OrderDto> { ... }
```

### 13. Scalar UI & Custom Routes

Configure the Scalar UI route, schema path, appearance (`ScalarConfig`), and middleware directly in `OpenApiConfig`:

```rust
use laravel::auth::Authenticate;
use laravel_rust_openapi_doc::{OpenApiConfig, ScalarConfig, ScalarLayout, ScalarTheme};

config
    .section_mut::<OpenApiConfig>()
    .schema_path("/docs/openapi.json")
    .scalar_with(
        "/docs",
        ScalarConfig::new()
            .theme(ScalarTheme::Kepler)
            .layout(ScalarLayout::Modern)
            .dark_mode(true),
    )
    .protect_docs(|route| {
        route.middleware(Authenticate);
    });
```

Or mount Scalar, Swagger, and the JSON schema explicitly inside any route group (including inside `.openapi().group(...)`) in `routes/web.rs` or `routes/api.rs`:

```rust
route.prefix("/admin").middleware(Authenticate).group(|route| {
    route.openapi_schema("/openapi.json");
    route.openapi_scalar("/docs");
});
```

### 14. Export via CLI

```bash
# Write openapi.json
laravel openapi:generate

# Verify openapi.json is up to date in CI (exits 1 on drift)
laravel openapi:generate --check

# Write to a custom path
laravel openapi:generate --output docs/openapi.json
```
