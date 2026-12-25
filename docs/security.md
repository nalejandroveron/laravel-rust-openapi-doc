# Security Schemes & Guard Mapping

Security schemes are registered once under `components.securitySchemes` on `OpenApiConfig`, while each route group or route receives its own `security` requirements automatically from Laravel auth middleware or via explicit overrides.

## Supported OpenAPI 3.1.0 Security Schemes

| Scheme Type | Constructors |
| --- | --- |
| **HTTP** (`http`) | `SecurityScheme::bearer(...)`, `::bearer_jwt(...)`, `::basic(...)`, `::http(scheme, desc)` (with optional `.bearer_format(...)`) |
| **API Key** (`apiKey`) | `SecurityScheme::api_key_header(...)`, `::api_key_query(...)`, `::api_key_cookie(...)` |
| **OAuth 2.0** (`oauth2`) | `SecurityScheme::oauth2(OAuthFlows::new()..., desc)` (`implicit`, `password`, `client_credentials`, `authorization_code`, `.refresh_url(...)`, `.scope(...)` / `.scopes(...)`) |
| **OpenID Connect** (`openIdConnect`) | `SecurityScheme::open_id_connect(discovery_url, desc)` |
| **Mutual TLS** (`mutualTLS`) | `SecurityScheme::mutual_tls(desc)` |

```rust
use laravel_rust_openapi_doc::{
    OAuthFlow, OAuthFlows, OpenApiConfig, SecurityRequirement, SecurityScheme,
};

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

// Scoped OAuth2, or combined mTLS + scoped OAuth2 (AND semantics)
route
    .get("/projects", projects::index)
    .security(SecurityRequirement::scoped("OAuth2", ["read:projects"]));
route
    .post("/sync", internal::sync)
    .security(SecurityRequirement::scheme("ClientCert").and_scoped("OAuth2", ["service:sync"]));
```

## Self-Documenting Guards & Middleware (`#[openapi_middleware]`)

Instead of wiring every custom middleware or `RequestGuard` in `OpenApiConfig`, annotate it directly at its definition site with `#[openapi_middleware(...)]` (compatible with `#[singleton]` in either order):

```rust
use laravel::auth::RequestGuard;
use laravel::container::singleton;
use laravel_rust_openapi_doc::prelude::*;

#[singleton]
#[openapi_middleware(
    security_scheme(name = "RunnerAuth", bearer_jwt, description = "Runner JWT"),
    security("RunnerAuth"),
    header(name = "X-Runner-Version", description = "Runner agent version"),
    errors(RunnerAuthError),
)]
pub struct RunnerTokens {
    // ...
}
```

- **Unused schemes are omitted**: security schemes declared via `#[openapi_middleware]` are emitted into `components.securitySchemes` only when at least one documented route actually uses that middleware or guard.
- **Automatic guard chains**: `RequestGuard` types annotated with `#[openapi_middleware]` (or registered via `register_openapi_middleware!`) automatically register their `AuthenticateVia<G>` guard inspector, so `.or::<G2>()`, `.or_session()`, and `.optional()` chains work in `.openapi().middleware(...)` without calling `config.register_guard::<G>()` or `config.guard_security::<G>()` in `src/app.rs`.
- **Global / outer-router middleware**: works even when the middleware or guard is attached outside `.openapi()` and discovered via Laravel's `RouteTable`.
- **Dynamic & instance-level docs**: for dynamic logic (reading `ctx.config()` or inspecting middleware instance fields like `RequireHeader::new("X-Tenant-Id")`), implement `OpenApiMiddleware` manually and annotate the `impl` block with `#[openapi_middleware]` (or call `register_openapi_middleware!(MyMiddleware)`).
- **Opt-out**: `.without_middleware::<M>()` suppresses `M`'s self-documented security, parameters, responses, errors, and headers.

See [Self-Documenting Middleware & Request Guards](middleware.md) for the full `#[openapi_middleware]` attribute reference, manual `OpenApiMiddleware` implementations, instance-level inspection, and foreign/generic middleware registration.

## Automatic Guard Mapping (`OpenApiConfig`)

Bind guards to security schemes in `OpenApiConfig`. Every route using `Authenticate::via::<G>()` automatically gets the matching `security` requirement and a `401` response:

```rust
// Single scheme shorthand:
config
    .section_mut::<OpenApiConfig>()
    .security_for_guard::<UserTokens>("BearerAuth", SecurityScheme::bearer("User token"));

// Multi-credential guard (AND semantics):
config
    .section_mut::<OpenApiConfig>()
    .security_scheme("BearerAuth", SecurityScheme::bearer("User token"))
    .security_scheme("ApiKey", SecurityScheme::api_key_header("x-api-key", "Service key"))
    .guard_security::<UserTokens>(SecurityRequirement::scheme("BearerAuth"))
    .guard_security::<ServiceTokens>(SecurityRequirement::all(["BearerAuth", "ApiKey"]));
```

```rust
route.prefix("/users").middleware(Authenticate::via::<UserTokens>()).openapi().group(|route| {
    route.get("/me", users::show); // [{ "BearerAuth": [] }]
});

route.prefix("/internal").middleware(Authenticate::via::<ServiceTokens>()).openapi().group(|route| {
    route.post("/sync", internal::sync); // [{ "BearerAuth": [], "ApiKey": [] }]
});
```

## Stateless Guard Chains (`.or()`, `.or_session()`, `.optional()`)

Laravel stores `.or::<G2>()`, `.or_session()`, and `.optional()` as runtime fields on `AuthenticateVia<G>`. Attach chained guards via `.openapi().middleware(...)` (or `.authenticate(...)`) so `laravel-rust-openapi-doc` inspects the full chain before Laravel erases it:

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
        // No mandatory `401` is added when `.optional()` is paired with `Option<Authenticated<User>>`.
        route.get("/", feed::index);
    });
```

- Guards registered via `guard_security::<G>()` / `security_for_guard::<G>()` (or `register_guard::<G>()` when using only `default_auth_security`) are inspected automatically in `.openapi().middleware(...)` and `OpenApiRoute::middleware(...)`.
- For unregistered guards, use `.authenticate(Authenticate::via::<G>()...)` directly.
- `.optional()` appends `{}` (anonymous access) and skips the automatic `401` unless the handler extracts non-optional `Authenticated<U>` or another required auth middleware is active.

## Explicit Overrides & Precedence

Override security on a group, route, or handler:

```rust
// Group / route fluent API
route.openapi().security("BearerAuth+ApiKey").group(|route| { ... });               // AND
route.openapi().security("BearerAuth").security("ApiKey").group(|route| { ... });   // OR
route.openapi().security("BearerAuth").security(SecurityRequirement::anonymous());  // Optional
route.openapi().public().group(|route| { ... });                                    // Public (`security: []`)

// Handler attribute
#[openapi(security("BearerAuth+ApiKey"))] // AND
#[openapi(security("BearerAuth", "ApiKey"))] // OR
#[openapi(public)] // security: []
```

**Precedence (highest to lowest):**
1. Route `.public()` or `.security(...)`
2. Handler `#[openapi(public)]` or `#[openapi(security(...))]`
3. Group `.public()` or `.security(...)`
4. Matched `OpenApiConfig` rules (`guard_security` / `middleware_security` / `session_security`)
5. Self-documented `#[openapi_middleware]` / `OpenApiMiddleware` descriptors
6. `default_auth_security` (triggered only by `Authenticated<U>`, `Authenticate`, or `Authenticate::via::<G>()`, never by guest-only middleware like `RedirectIfAuthenticated`)

---

[Back to README](../README.md)
