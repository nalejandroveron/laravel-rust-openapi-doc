# Self-Documenting Middleware & Request Guards

Annotate custom Laravel middlewares (`impl Middleware` / `IntoMiddleware`) and `RequestGuard` types (`Authenticate::via::<G>()`) directly at their definition site so their security schemes, required headers, query/cookie parameters, responses, typed errors, and response headers appear automatically on every route that uses them—without wiring separate rules in `src/app.rs`.

## Quick Start (`#[openapi_middleware]`)

Place `#[openapi_middleware(...)]` directly on a middleware or `RequestGuard` struct (or enum). It generates both `impl OpenApiMiddleware` and a compile-time `inventory` registration:

```rust
use laravel::errors::Status;
use laravel::http::{Middleware, Next, Request, Response};
use laravel_rust_openapi_doc::prelude::*;

#[derive(Debug, thiserror::Error, Status, OpenApiErrors)]
pub enum TenantError {
    #[error("Invalid tenant credentials.")]
    #[status(401)]
    #[error_type("INVALID_TENANT_TOKEN")]
    InvalidToken,

    #[error("Tenant account is suspended.")]
    #[status(403)]
    #[error_type("TENANT_SUSPENDED")]
    Suspended,
}

#[openapi_middleware(
    security_scheme(name = "TenantBearer", bearer, description = "Tenant bearer token"),
    security_scheme(name = "TenantKey", api_key_header("X-Tenant-Key"), description = "Tenant API key"),
    security("TenantBearer+TenantKey"),
    header(name = "X-Tenant-Id", required, description = "Target tenant identifier"),
    response(status = 423, description = "Tenant resource locked"),
    response_header(name = "X-Trace-Id", description = "Distributed trace ID"),
    response_header(status = 200, name = "X-Tenant-Cache", description = "Cache hit status"),
    errors(TenantError),
)]
#[derive(Debug, Clone, Copy, Default)]
pub struct TenantContextMiddleware;

impl Middleware for TenantContextMiddleware {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        Ok(next.run(request).await)
    }
}
```

Then attach the middleware anywhere—inside `.openapi()`, on an outer `Router` group, or globally—and every matching operation inherits its OpenAPI documentation automatically:

```rust
pub fn routes(route: &mut Router) {
    route
        .middleware(TenantContextMiddleware)
        .openapi()
        .group(|route| {
            route.get("/projects", projects::index);
            // Opt a specific route out of both runtime middleware and its OpenAPI docs:
            route.get("/health", health::show).without_middleware::<TenantContextMiddleware>();
        });
}
```

## Self-Documenting `RequestGuard`s & Guard Chains

`#[openapi_middleware(...)]` works cleanly with `#[singleton]` in **either order** and automatically registers the `AuthenticateVia<G>` guard-chain inspector whenever the struct implements `RequestGuard`:

```rust
use laravel::auth::{Authenticate, RequestGuard};
use laravel::container::singleton;
use laravel::http::Request;
use laravel_rust_openapi_doc::prelude::*;

#[singleton]
#[openapi_middleware(
    security_scheme(name = "RunnerAuth", bearer_jwt, description = "Runner JWT"),
    security("RunnerAuth"),
    header(name = "X-Runner-Version", description = "Runner agent version"),
)]
pub struct RunnerTokens {
    #[inject]
    db: Database,
}

impl RequestGuard for RunnerTokens {
    type User = Runner;

    async fn user(&self, request: &mut Request) -> laravel::Result<Option<Runner>> {
        // ...
        Ok(None)
    }
}

#[openapi_middleware(
    security_scheme(name = "DeviceKey", api_key_header("X-Device-Key"), description = "Device API key"),
    security("DeviceKey"),
)]
#[singleton]
pub struct DeviceTokens;

impl RequestGuard for DeviceTokens {
    type User = Runner;

    async fn user(&self, request: &mut Request) -> laravel::Result<Option<Runner>> {
        // ...
        Ok(None)
    }
}
```

With zero `OpenApiConfig` setup, single guards and full guard chains work out of the box:

```rust
route
    .prefix("/feed")
    .openapi()
    .middleware(
        Authenticate::via::<RunnerTokens>()
            .or::<DeviceTokens>()
            .or_session()
            .optional(),
    )
    .group(|route| {
        // security: [{ "RunnerAuth": [] }, { "DeviceKey": [] }, { "SessionCookie": [] }, {}]
        // plus `X-Runner-Version` header parameter, with no forced `401` because of `.optional()`
        route.get("/", feed::index);
    });
```

- Single guards attached **outside** `.openapi()` (`route.middleware(Authenticate::via::<RunnerTokens>()).openapi()...`) are resolved automatically from Laravel's `RouteTable`.
- Guard chains using `.or::<G2>()`, `.or_session()`, or `.optional()` should be attached via `.openapi().middleware(...)` (or `.authenticate(...)`) so the runtime chain is captured before Laravel erases it.

## `#[openapi_middleware(...)]` Attribute Reference

The syntax mirrors [`#[openapi(...)]`](requests-and-responses.md) for parameters, responses, headers, and errors, plus security-scheme declarations:

| Option | Description |
| --- | --- |
| `security_scheme(name = "...", <kind>, ...)` | Repeatable. Declares a named scheme under `components.securitySchemes` (emitted only when used). Supported kinds: `bearer` (optional `bearer_format = "..."`), `bearer_jwt`, `basic`, `http("digest")` (optional `bearer_format = "..."`), `api_key_header("X-Api-Key")`, `api_key_query("api_key")`, `api_key_cookie("session")`, `open_id_connect("https://...")`, `mutual_tls`, or `component = "SharedScheme"` / `ref_path = "..."`. Accepts `description = "..."` (and `summary = "..."` on refs). |
| `security("Scheme")` / `security("A+B")` / `security("A", "B")` | Repeatable. Declares operation `security` requirements (`+` = AND, multiple entries = OR). Adds a `401 Unauthenticated` response automatically unless suppressed or already declared via `errors(...)` / `response(status = 401, ...)`. |
| `no_unauthorized_response` / `unauthorized_response = false` | Prevents adding a default `401 Unauthenticated` response when `security(...)` is declared (useful for middleware that returns `403` instead, such as HMAC webhook verifiers). |
| `header(...)`, `query(...)`, `cookie(...)`, `parameter(...)` | Repeatable. Declares request parameters using the exact same options as `#[openapi(...)]` (`name`, `description`, `required`, `deprecated`, `schema = Type`, `content_type`, `style`, `explode`, `allow_reserved`, `allow_empty_value`, `example`, named `example(...)`, `component` / `ref_path`). |
| `response(...)` | Repeatable. Declares an additional response (`status`, `description`, `body = Type`, `content_type`, `content(...)`, `header(...)`, `link(...)`, `example`, `component` / `ref_path`). |
| `response_header(name = "...", ...)` | Repeatable. Without `status`, attaches the header to **every** inline response on the operation (including `2xx`, `401`, `429`, etc.). With `status = 200` (or `status = "429"`), attaches only to that status when present. |
| `errors(E1, E2)` / `error = E` | Repeatable. Merges all variants from [`OpenApiErrors`](errors.md) types (deduplicated alongside handler/group/route errors). If a `401` variant is included, it takes precedence over the generic `401 Unauthenticated` fallback. |

## Manual Implementation (Dynamic Config & Instance-Level Inspection)

For middleware that needs dynamic logic—reading [`OpenApiConfig`], registering complex schemas via `SchemaRegistry`, or documenting per-instance arguments—implement `OpenApiMiddleware` manually and put bare `#[openapi_middleware]` on the `impl` block:

```rust
use laravel::http::{Middleware, Next, Request, Response};
use laravel_rust_openapi_doc::prelude::*;
use serde_json::json;

#[derive(Debug, Clone)]
pub struct RequireHeader {
    pub name: &'static str,
    pub description: &'static str,
}

impl RequireHeader {
    pub const fn new(name: &'static str, description: &'static str) -> Self {
        Self { name, description }
    }
}

impl Middleware for RequireHeader {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        Ok(next.run(request).await)
    }
}

#[openapi_middleware]
impl OpenApiMiddleware for RequireHeader {
    // Type-level fallback used when attached outside `.openapi()` (resolved from `RouteTable`)
    // or when `describe_instance` returns `None`.
    fn describe_openapi(ctx: &mut MiddlewareDocContext<'_>) {
        let title = ctx.config().title.clone();
        ctx.parameter(
            ParameterSpec::header("X-Custom-Header", json!({ "type": "string" }))
                .required(true)
                .description(format!("Required header for {title}")),
        );
    }

    // Instance-level hook invoked when passed directly to `.openapi().middleware(m)` /
    // `OpenApiRoute::middleware(m)` / `OpenApiResourceRoutes::middleware(m)`.
    fn describe_instance(&self) -> Option<MiddlewareInstanceDoc> {
        let name = self.name;
        let description = self.description;
        Some(MiddlewareInstanceDoc::new(move |ctx| {
            ctx.parameter(
                ParameterSpec::header(name, json!({ "type": "string" }))
                    .required(true)
                    .description(description),
            );
        }))
    }
}
```

Passing multiple instances on the same route captures each instance in order:

```rust
route
    .get("/items", items::index)
    .middleware(RequireHeader::new("X-Region", "Deployment region"))
    .middleware(RequireHeader::new("X-Workspace", "Workspace slug"));
```

### Suppressing Documentation on Specific Instances

Return `Some(MiddlewareInstanceDoc::suppress())` from `describe_instance(&self)` when a specific middleware configuration disables the behavior documented by `describe_openapi` (this is how built-in `LimitBody::none()`, `LimitUploads::none()`, and `Timeout::none()` suppress `413` / `503`):

```rust
#[openapi_middleware]
impl OpenApiMiddleware for MaxRetries {
    fn describe_openapi(ctx: &mut MiddlewareDocContext<'_>) {
        ctx.response("503", ResponseSpec::empty("Retry budget exhausted"));
    }

    fn describe_instance(&self) -> Option<MiddlewareInstanceDoc> {
        self.disabled.then(MiddlewareInstanceDoc::suppress)
    }
}
```

Suppression follows closest-instance-wins semantics: an inner `MaxRetries::none()` suppresses an outer group's `MaxRetries::limit(3)`, and an inner `MaxRetries::limit(5)` re-enables it over an outer `MaxRetries::none()`.

### `MiddlewareDocContext` Methods

| Method | Purpose |
| --- | --- |
| `ctx.config()` | Read `&OpenApiConfig` (title, supported locales, custom settings) |
| `ctx.schemas()` | Access `&mut SchemaRegistry` to register `OpenApiSchema` types |
| `ctx.security_scheme(name, scheme)` | Declare a named `SecurityScheme` / `SecuritySchemeSpec` / `Reference` |
| `ctx.security(requirement)` | Add a `SecurityRequirement` (accepts `"BearerAuth"`, `"A+B"`, or `SecurityRequirement`) |
| `ctx.unauthorized_response(bool)` | Control whether a fallback `401 Unauthenticated` response is added |
| `ctx.parameter(param)` | Add any `ParameterSpec` or `Reference` |
| `ctx.header_param::<T>(name, desc, required)` | Shorthand for a typed `OpenApiSchema` header parameter |
| `ctx.query_param::<T>(name, desc, required)` | Shorthand for a typed `OpenApiSchema` query parameter |
| `ctx.cookie_param::<T>(name, desc, required)` | Shorthand for a typed `OpenApiSchema` cookie parameter |
| `ctx.response(status, response)` | Add a `ResponseSpec` or `Reference` |
| `ctx.json_response::<T>(status, desc)` | Shorthand for a typed `application/json` response |
| `ctx.errors::<E>()` / `ctx.error_variants(...)` | Merge `OpenApiErrors` variants |
| `ctx.all_response_header(name, header)` | Attach a header to every inline response on the operation |
| `ctx.response_header(status, name, header)` | Attach a header to a specific status code when present |

### Registering Outside the `impl` Block (Foreign & Generic Middleware)

- **Concrete types** (including foreign middleware types from another crate): implement `OpenApiMiddleware` and call `register_openapi_middleware!(OtherCrateMiddleware);`.
- **Generic middleware** (such as `RequireFeature<F>` where Rust's `inventory` cannot register an uninstantiated generic): submit a pattern-based `MiddlewareDocEntry` using `MiddlewareDocEntry::for_generic_prefix("MyGenericMw", describe_fn)`, `MiddlewareDocEntry::for_short_name(...)`, or `MiddlewareDocEntry::for_predicate(...)`.

## Precedence, Opt-Out, Error Formatting & Localization

- **Security precedence (highest to lowest)**:
  1. Route `.public()` / `.security(...)`
  2. Handler `#[openapi(public)]` / `#[openapi(security(...))]`
  3. Group `.public()` / `.security(...)`
  4. `OpenApiConfig` explicit rules (`guard_security` / `middleware_security` / `session_security`)
  5. Self-documented `#[openapi_middleware]` / `OpenApiMiddleware` descriptors
  6. `OpenApiConfig::default_auth_security`
- **Parameters, responses & headers**: explicit route, handler, group, and extractor declarations always take precedence over middleware defaults (middleware descriptors never overwrite an explicit parameter, response, or header).
- **Unused schemes are pruned**: a `security_scheme(...)` declared by a middleware is omitted from `components.securitySchemes` if no documented route uses it (or if every route using it overrode security to something else or `#[openapi(public)]`). If `OpenApiConfig::security_scheme` defines the same scheme name, `OpenApiConfig` wins.
- **Opt-out**: `.without_middleware::<M>()` removes `M` at runtime and suppresses its self-documented security, parameters, responses, errors, and headers.
- **RFC 9457 error formatting**: empty `4xx`/`5xx` responses added by self-documented middlewares automatically receive the configured `ErrorResponseFormat` (`ProblemDetails` by default).
- **Localization**: descriptions on self-documented security schemes, parameters, responses, error details, and headers are automatically collected by `laravel openapi:lang-publish` and translated by `localize_spec`.

---

[Back to README](../README.md)
