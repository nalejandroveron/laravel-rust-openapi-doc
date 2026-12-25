# `laravel-rust-openapi-doc`

OpenAPI **3.1.0** generation, validation-aware schema derivation, route introspection, CLI export, and interactive docs (Scalar / Swagger UI) for [`laravel-rust`](https://crates.io/crates/laravel-rust) 0.5 applications.

- **Zero-boilerplate inference**: derives request bodies, path/query parameters, pagination, middleware headers/errors, and responses directly from handler signatures.
- **Validation & model aware**: translates `#[validate(...)]`, `#[serde(...)]`, `#[model]`, `Sometimes<T>`, and Laravel built-in types into JSON Schema 2020-12, with 2-state OpenAPI 3.1 nullability (`Option<T>` vs `Sometimes<T>` vs `skip_serializing_if = "Option::is_none"` — see [Schemas, Validation & Models](docs/schemas.md#nullability-optionality--wire-semantics)).
- **RFC 9457 Problem Details**: aligns runtime HTTP errors (`ProblemJsonMiddleware`) with `#[derive(OpenApiErrors)]` schemas and examples out of the box.
- **Laravel `lang` localization**: translates OpenAPI specs, Scalar/Swagger UI, and runtime `ProblemJsonMiddleware` errors via `laravel-rust` 0.5's `laravel::lang`, with `LocalizeMiddleware` (`Accept-Language` / `Content-Language`) and `laravel openapi:lang-publish`.
- **Full OpenAPI 3.1.0 coverage**: all 5 security schemes, guard chains, `.domain(...)` servers, webhooks & callbacks, multipart/form encoding, reusable `components`, `links`, and `x-*` extensions.
- **Interactive UI & CI export**: built-in Scalar / Swagger UI routes and `laravel openapi:generate --check` drift verification.

## Installation

Add `laravel-rust-openapi-doc` to your `Cargo.toml` (requires Rust 1.99+ and `laravel-rust` 0.5):

```toml
[dependencies]
laravel-rust-openapi-doc = "0.4.1"
```

Depends on `laravel-rust` with `default-features = false` to keep API applications lean. Database and model relation schemas (`MorphType`, `MorphKey`, `CursorPaginator`, `Joined`, `HasOne`, `HasMany`, `BelongsTo`, `BelongsToMany`, etc.) activate automatically whenever your app enables a `laravel-rust` database feature.

## Quick Start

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

### 2. Wire `.with_openapi()` in `src/main.rs` (required)

Call `.with_openapi()` so `OpenApiDocument` is hydrated with Laravel's compiled `RouteTable` (prefixes, domains, and middleware) before serving `/openapi.json` and `/docs`:

```rust
use std::process::ExitCode;
use laravel_rust_openapi_doc::ApplicationExt;

fn main() -> ExitCode {
    app::configure().with_openapi().run()
}
```

### 3. Derive `OpenApiSchema` & collect routes

```rust
use laravel::auth::Authenticate;
use laravel::prelude::*;
use laravel_rust_openapi_doc::prelude::*;

#[laravel::input]
#[derive(OpenApiSchema)]
#[validate(anyone)]
pub struct CreateProject {
    #[validate(required, min_length(3), max_length(100))]
    pub name: String,
    #[validate(required, email)]
    pub owner_email: String,
}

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

### 4. View docs or export via CLI

Visit `/docs` (Scalar UI) or `/openapi.json` while running your server, or export the spec from the CLI:

```bash
laravel openapi:generate          # Write openapi.json
laravel openapi:generate --check  # Fail in CI on spec drift
```

## Documentation

| Guide | What It Covers |
| --- | --- |
| [Routing & Automatic Inference](docs/routing.md) | `.openapi()` route groups, `openapi_resource!`, return/extractor/middleware inference, optional route params, redirects, and `#[openapi(...)]` |
| [Schemas, Validation & Models](docs/schemas.md) | `#[derive(OpenApiSchema)]`, `#[validate]` & `#[serde]` translation, `#[model]` custom route keys, JSON Schema 2020-12 keywords, and enum `discriminator` |
| [Typed Errors & Problem Details](docs/errors.md) | `#[derive(OpenApiErrors)]`, RFC 9457 `ProblemJsonMiddleware`, variant grouping/deduplication, and customizing or opting out |
| [Self-Documenting Middleware & Guards](docs/middleware.md) | `#[openapi_middleware]`, `OpenApiMiddleware`, instance-level inspection, auto-registered `RequestGuard` chains, and custom headers/responses |
| [Security Schemes & Guard Mapping](docs/security.md) | HTTP, API Key, OAuth 2.0, OIDC & mTLS schemes, automatic guard mapping, `.or()` / `.or_session()` / `.optional()` chains, and overrides |
| [Requests, Responses & Examples](docs/requests-and-responses.md) | Ad-hoc parameters, serialization styles & `content`, non-JSON/multi-media responses, multipart/form `encoding`, `ExampleSpec`, and `request_body(...)` |
| [Servers, Webhooks, Components & Extensions](docs/openapi-features.md) | `ServerVariable` & `.domain(...)` routing, top-level webhooks, operation callbacks, all 10 `components` collections, `$ref`, `links`, `externalDocs`, and `x-*` extensions |
| [Interactive Docs UI & CLI Export](docs/ui-and-cli.md) | Scalar / Swagger UI themes, protected/manual doc routes, and `laravel openapi:generate` flags |
| [Localization & Translations](docs/localization.md) | `laravel::lang` spec & docs translation, localized `ProblemJsonMiddleware`, `LocalizeMiddleware` / `.localized()`, `openapi:lang-publish`, and `--locale` export |
