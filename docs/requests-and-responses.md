# Requests, Responses & Examples

Go beyond automatic signature inference to document ad-hoc parameters, serialization styles, non-JSON and multi-media responses, multipart/form encoding, and inline or reusable OpenAPI 3.1.0 examples.

## Parameters & Non-JSON Responses

`ParameterSpec` supports the full OpenAPI 3.1.0 Parameter Object: `style` (`Matrix`, `Label`, `Form`, `Simple`, `SpaceDelimited`, `PipeDelimited`, `DeepObject`), `explode`, `allowReserved`, `allowEmptyValue`, `content` (mutually exclusive with `schema`, e.g. for JSON-encoded query parameters), `example`, and named `examples` (`ExampleSpec`).

### On Handlers (`#[openapi(...)]`)

Declare ad-hoc `header`, `cookie`, `query`, or `path` parameters, multi-media responses, and response headers directly on handlers:

```rust
use laravel::prelude::*;
use laravel_rust_openapi_doc::prelude::*;

#[openapi(
    summary = "Search and export reports",
    // Full parameter declaration with serialization style + named examples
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
    // `content`-backed parameter (omits `schema`, registers `FilterCriteria`)
    parameter(
        name = "filter",
        in = "query",
        description = "JSON-encoded filter object",
        content_type = "application/json",
        schema = FilterCriteria,
    ),
    // Concise location shorthands
    header(name = "X-Request-Id", description = "Correlation ID", required, schema = Uuid),
    cookie(name = "preferred_locale", description = "Locale preference", example = "en-US"),
    query(name = "include_archived", allow_empty_value, schema = bool),
    // Multi-media response + response headers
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

### On Groups, Routes & Resources

Attach shared parameters, custom responses, and headers fluently. Precedence is **route > handler `#[openapi(...)]` > group > inferred extractors** (headers are matched case-insensitively):

```rust
use laravel_rust_openapi_doc::prelude::*;
use serde_json::json;

route
    .openapi()
    .parameter(
        ParameterSpec::header("X-Api-Version", json!({ "type": "string" }))
            .description("API version date")
            .example(json!("2026-01")),
    )
    .group(|route| {
        route
            .get("/reports/current", reports::current)
            .header_param::<Uuid>("X-Idempotency-Key", "Retry token", false)
            .cookie_param::<String>("session_region", "Sticky routing region", false)
            .query_param::<u32>("limit", "Max rows to return", false)
            .parameter_with(|registry| {
                ParameterSpec::with_content(
                    "filter",
                    ParameterLocation::Query,
                    "application/json",
                    MediaTypeSpec::new(FilterCriteria::schema_ref(registry)),
                )
            })
            .media_response::<ProblemDto>("400", "application/problem+json", "Invalid filter")
            .response_with("406", |registry| {
                ResponseSpec::media("Not Acceptable", "application/problem+json", ProblemDto::schema_ref(registry))
                    .header("Vary", HeaderSpec::new(json!({ "type": "string" })).example(json!("Accept")))
            })
            // Add headers onto an inferred `200` response without replacing its body
            .response_header("200", "ETag", HeaderSpec::new(json!({ "type": "string" })).required(true))
            .response_header_with("200", "X-Trace-Id", |registry| {
                HeaderSpec::new(Uuid::schema_ref(registry)).description("Distributed trace ID")
            });
    });
```

## Multipart & Form Encoding

OpenAPI 3.1.0 `encoding` (`EncodingSpec`: `contentType`, `headers`, `style` via `EncodingStyle`, `explode`, `allowReserved`) is supported for `multipart/*` and `application/x-www-form-urlencoded` bodies (`application/json` bodies omit `encoding`).

- **Automatic inference**: when a `Valid<T>` / `ValidRequest<T>` input contains `UploadedFile`, the body switches to `multipart/form-data` and infers `encoding.<wire_name>.contentType` from `#[validate(mimes(...))]`, `#[validate(image)]`, `#[validate(json)]`, and `#[validate(each(image | mimes(...)))]` on `Vec<UploadedFile>`.
- **Field & route overrides**: use `#[openapi(encoding(...))]` on fields, or `.encoding(...)` / `.encodings(...)` / `.request_body_with(...)` on routes.

```rust
use laravel::axum::Form;
use laravel::prelude::*;
use laravel_rust_openapi_doc::prelude::*;

#[laravel::input]
#[derive(OpenApiSchema)]
#[validate(anyone)]
pub struct UploadProfileMedia {
    /// Infers `encoding.avatar.contentType = "image/png, image/jpeg"`
    #[validate(file, image, mimes("image/png", "image/jpeg"))]
    pub avatar: UploadedFile,

    /// Explicit contentType and part header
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

route.openapi().group(|route| {
    route.post("/profile/media", upload_media);
    route.post("/search", |Form(form): Form<SearchForm>| async { NoContent });
    route.post("/avatars", upload_avatar).encoding(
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

Programmatic builders are also available via `RequestBodySpec::multipart`, `RequestBodySpec::form_urlencoded`, `RequestBodySpec::from_media`, `MediaTypeSpec::new(...).encoding(...)`, `EncodingSpec`, `EncodingStyle`, and `HeaderSpec`.

## Examples & Request Body Metadata

OpenAPI 3.1.0 **Example Objects** (`ExampleSpec`: `summary`, `description`, inline `value`, `externalValue`, or `$ref`) work on `MediaTypeSpec`, `ParameterSpec`, `HeaderSpec`, and `components.examples`, enforcing mutual exclusivity between singular `example` and named `examples`.

### Reusable `components.examples`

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

### On Handlers (`#[openapi(request_body(...))]`)

Augment an inferred `Valid<T>` / `Json<T>` / `Form<T>` body with `description`, `required`, singular `example = ...` (JSON literals supported directly), or named `example(...)` entries — or declare an explicit / multi-media body via `body = Type`, `content_type = "..."`, or `content(...)`:

```rust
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

### On Routes (Fluent API)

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

---

[Back to README](../README.md)
