//! Procedural macros for `laravel-rust-openapi-doc`.

mod attrs;
mod errors_derive;
mod operation_attr;
mod resource_macro;
mod schema_derive;

use proc_macro::TokenStream;
use syn::{DeriveInput, ItemFn, parse_macro_input};

/// Derive `OpenApiSchema` for structs and enums.
///
/// Works directly below `#[laravel::input]`, `#[laravel::query]`, `#[model]`, or on any plain
/// DTO or enum:
/// - Translates `#[validate(...)]` rules into OpenAPI 3.1 / JSON Schema 2020-12 constraints and
///   validation notes: text/formats/digits (`email`, `url(...)`, `uuid(...)`, `ulid`, `ip`/`ipv4`/`ipv6`,
///   `mac_address`, `json`, `base64`, `hex_color`, `min_length`/`max_length`, `digits*`, `one_of`,
///   `not_one_of`, `regex` with `\A`/`\z` normalization, `not_regex`, `alpha*` + `ascii`,
///   `starts_with`/`ends_with`/`doesnt_start_with`/`doesnt_end_with`, `same`/`different`,
///   `password*`/`current_password`), numbers & dates (`min_value`/`max_value`/`between`/`multiple_of`,
///   `decimal`, `gt`/`gte`/`lt`/`lte`, `date*`, `timezone`, `after*`/`before*`), files (`file`,
///   `image`, `mimes`, `extensions`, `min_kilobytes`/`max_kilobytes`), lists & maps (`min_items`,
///   `max_items`, `distinct`, `list`, `contains`, `doesnt_contain`, `allowed_keys`, `required_keys`,
///   and recursive `each(...)`), presence/conditionals (`required*`, `filled`, `present*`, `missing*`,
///   `prohibited*`, `prohibits`, `accepted*`, `declined*`, `confirmed`, `unique`, `exists`), plus
///   `label = "..."` (`title`) and `#[transform(lowercase | uppercase)]` notes. Chained
///   `.message(...)`, `ignore = ...`, `filter = ...`, and custom rules are tolerated cleanly.
/// - Propagates container-level `#[validate(authenticated)]` (`REQUIRES_AUTH`) and
///   `#[validate(authorize(...))]` (`REQUIRES_AUTHORIZATION`) so `Valid<T>` / `ValidRequest<T>`
///   automatically infer `401` + authentication and `403 Forbidden`.
/// - Keeps `Sometimes<T>` fields omissible (not in JSON Schema `required`) even when paired with
///   `#[validate(required)]`.
/// - Respects `#[serde(...)]` (`rename`, `rename_all` — including relationship aggregate keys —
///   `skip`, `skip_serializing`, `skip_deserializing`, `skip_serializing_if`, `default`,
///   `flatten`, `transparent`, and tagged/untagged enums) plus `#[default]` / `#[default = ...]`
///   from `#[laravel::query]`.
/// - Emits OpenAPI 3.1.0 `discriminator` objects (`propertyName`, plus automatic `mapping` entries
///   for internally tagged newtype variants referencing `$ref` component schemas) on `oneOf`
///   schemas derived from internally tagged (`#[serde(tag = "...")]`) and adjacently tagged
///   (`#[serde(tag = "...", content = "...")]`) enums.
/// - Automatically implements `OpenApiInput` for `#[model]` structs (and structs marked with
///   `#[openapi(model)]`) so handlers can extract `post: Post` directly, and registers field
///   schemas so `{post:slug}` / `{post:uuid}` route-key overrides resolve to that field's schema.
/// - Reads `///` doc comments into `description` (on structs, enums, struct/newtype/tuple fields,
///   enum variants, and enum struct-variant fields) and accepts `#[openapi(...)]` overrides on
///   structs, enums, variants (`skip`, `description`, `deprecated`), and fields (`example`/`examples`
///   emit JSON Schema 2020-12 `examples`, `base64` emits `contentEncoding: "base64"`, and nullable
///   `one_of(...)` fields include `null` in `enum`).
#[proc_macro_derive(
    OpenApiSchema,
    attributes(openapi, serde, validate, default, transform)
)]
pub fn derive_openapi_schema(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match schema_derive::expand(&input) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Derive `OpenApiErrors` for error enums and structs.
///
/// Works directly alongside `thiserror::Error` and `laravel::errors::Status`, reading:
/// - `#[status(401)]` / `#[status(StatusCode::CONFLICT)]` (or `#[openapi(status = ...)]`) on
///   variants or containers (defaults to `500` if omitted)
/// - `#[error("...")]` from `thiserror` as the RFC 9457 `detail` message (or `#[error(transparent)]`
///   without an explicit `#[status(...)]` on non-generic enums to inherit registered inner
///   `OpenApiErrors` variants automatically)
/// - `#[error_type("INVALID_POLL_SECRET")]` (or `#[openapi(type = "INVALID_POLL_SECRET")]`) as
///   the RFC 9457 `type` field (emitted in both OpenAPI examples and runtime `application/problem+json`
///   responses)
/// - `///` doc comments and `#[openapi(description = "...", detail = "...", example_name = "...", body = CustomDto, content_type = "...", skip, flatten)]`
///
/// Non-generic types automatically register themselves via `inventory` so concrete
/// `Result<T, MyError>` return types infer all error responses without handler annotations, and
/// runtime `ProblemJsonMiddleware` resolves `#[error_type("...")]` on live `laravel::Error`
/// values (including `.context(...)`-wrapped error chains) automatically.
#[proc_macro_derive(OpenApiErrors, attributes(openapi, status, error, error_type))]
pub fn derive_openapi_errors(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match errors_derive::expand(&input) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Annotate a Laravel handler function with OpenAPI operation metadata.
///
/// Automatically extracts `///` doc comments (first paragraph as `summary`, rest as `description`)
/// and registers the metadata via `inventory` keyed by the handler function's `TypeId`.
///
/// Supported arguments:
/// - `operation_id = "..."`
/// - `summary = "..."`
/// - `description = "..."`
/// - `tag = "..."` / `tags("A", "B")`
/// - `deprecated`
/// - `public` (emits `security: []`)
/// - `security("BearerAuth")` or `security("BearerAuth+ApiKey")`
/// - `parameter(name = "...", in = "header" | "cookie" | "query" | "path", ...)` — declare an
///   ad-hoc parameter (or override an inferred one) with optional `description`, `required`,
///   `deprecated`, `schema = Type`, `content_type = "..."` (OpenAPI 3.1.0 `content` alternative to
///   `schema`), `style = "form" | "simple" | "matrix" | "label" | "spaceDelimited" | "pipeDelimited" | "deepObject"`,
///   `explode`, `allow_reserved`, `allow_empty_value`, `example = ...`, or repeatable named
///   `example(name = "...", value = ... | external_value = "..." | ref_path = "..." | component = "...")`.
///   Shorthands `header(...)`, `cookie(...)`, and `query(...)` pre-set `in`.
/// - `request_body(...)` — augment an inferred request body (from `Valid<T>`, `Json<T>`, or
///   `Form<T>`) with `description = "..."`, `required` / `required = bool`, `example = ...`, or
///   repeatable named `example(name = "...", summary = "...", description = "...", value = ... | external_value = "..." | ref_path = "..." | component = "...")`,
///   or declare an explicit request body via `body = Type`, `content_type = "..."`, or repeatable
///   `content(content_type = "...", body = Type, example = ..., example(...))`.
/// - `response(status = 403, description = "Forbidden")` — add an extra response (such as a domain
///   error) or override an inferred response; supports `body = Type`, `content_type = "..."` (for
///   non-JSON media types), repeatable `content(content_type = "...", body = Type, example = ...)`
///   for multi-media-type responses, `example = ...` / `example(...)`, and repeatable
///   `header(name = "...", description = "...", schema = Type, required, deprecated, example = ...)`
/// - `errors(MyError, OtherError)` / `error = MyError` — document all variants from one or more
///   `OpenApiErrors` types (grouped by HTTP status code and deduplicated by `(status, type, detail)`),
///   useful when returning type-erased `laravel::Result<T>`
/// - `callback(name = "...", expression = "...", ...)` or `callback(name = "...", component = "...")`
#[proc_macro_attribute]
pub fn openapi(args: TokenStream, input: TokenStream) -> TokenStream {
    let func = parse_macro_input!(input as ItemFn);
    match operation_attr::expand(args.into(), &func) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Register a module of conventional resource handlers inside `route.openapi().group(|route| ...)`.
///
/// Mirrors `laravel::routing::resource!` while preserving compile-time OpenAPI introspection for
/// every registered action (`index`, `create`, `store`, `show`, `edit`, `update`, `destroy`):
///
/// - `openapi_resource!(photos)` — auto-discovers every conventional action handler in `photos`.
/// - `openapi_resource!(photos::comments)` — registers a nested resource `photos.comments`.
/// - `openapi_resource!(invoices::{index, show})` — registers only the listed actions.
/// - `openapi_resource!(api, photos)` — uses an explicit `OpenApiRouter` identifier instead of
///   the default `route`.
///
/// Returns an `OpenApiResourceRoutes` handle supporting `.shallow()`, `.single()`, `.except(...)`,
/// `.only(...)`, `.name(...)`, `.parameters(...)`, `.middleware(...)`, `.middleware_for(...)`,
/// `.authenticate(...)`, `.authenticate_for(...)`, `.without_middleware::<M>()`,
/// `.without_middleware_for::<M>(...)`, `.scope_bindings()`, `.without_scoped_bindings()`,
/// `.with_head(...)`, `.tag(...)` / `.tags(...)`, `.security(...)` / `.security_for(...)`,
/// `.public()` / `.public_for(...)`, and `.deprecated()` / `.deprecated_for(...)`.
#[proc_macro]
pub fn openapi_resource(input: TokenStream) -> TokenStream {
    let parsed = parse_macro_input!(input as resource_macro::ResourceInput);
    match resource_macro::expand(parsed) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}
