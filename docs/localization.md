# Localization & Translations (`laravel::lang`)

`laravel-rust-openapi-doc` integrates directly with [`laravel-rust` 0.5's `laravel::lang`](https://github.com/laravel/rust-framework/blob/0.x/docs/localization.md) translation system (`lang/<locale>.json` files keyed by English strings):

- **Localized RFC 9457 errors**: `ProblemJsonMiddleware` translates HTTP status `title` phrases and domain `detail` messages alongside Laravel's built-in localized `422` validation errors.
- **Localized OpenAPI specs & docs UI**: translates human-readable OpenAPI prose, caches per-locale `/openapi.json` snapshots with locale-aware `ETag`, `Content-Language`, and `Vary: Accept-Language`, and renders `<html lang="...">` + translated titles in Scalar / Swagger UI.
- **Translation key publishing (`openapi:lang-publish`)**: extracts every translatable OpenAPI string and error status title into `lang/<locale>.json` without overwriting existing translations.
- **`Accept-Language` & `Content-Language` middleware + inference**: `LocalizeMiddleware` (and `.localized()`) negotiates `Accept-Language` at runtime via `Request::preferred_locale()` and automatically documents both headers in the OpenAPI spec.

## Enabling Localization

Localization is **opt-in** via `OpenApiConfig`, and **automatically enabled** whenever your environment defines `APP_LOCALE` or `APP_FALLBACK_LOCALE` (or `OPENAPI_LOCALIZE=true`):

```dotenv
# Setting either of these automatically enables OpenAPI localization:
APP_LOCALE=en
APP_FALLBACK_LOCALE=en

# Optional explicit overrides:
# OPENAPI_LOCALIZE=true|false
# OPENAPI_ACCEPT_LANGUAGE=true|false
```

Or configure it explicitly in `src/app.rs`:

```rust
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use laravel_rust_openapi_doc::{LaravelRustOpenApiProvider, OpenApiConfig};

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
                .scalar("/docs")
                .localize(true); // or `.localize(false)` to disable even if APP_LOCALE is set
        })
}
```

> Missing translation keys fall back to the original English wording unchanged, matching `laravel::lang::get!`.

## Localized Runtime Error Responses (`ProblemJsonMiddleware`)

Laravel 0.5's `InvalidInput` already translates `422` validation messages and `"The given data was invalid."` via `laravel::lang`. When localization is active (or `LocalizeMiddleware` ran on the request), `ProblemJsonMiddleware` also translates:

- **`title`**: HTTP status reason phrases (e.g. `"Unauthorized"`, `"Forbidden"`, `"Not Found"`, `"Unprocessable Entity"`, `"Too Many Requests"`).
- **`detail`**: non-validation error messages from `thiserror::Error` / `#[derive(OpenApiErrors)]` variants and `abort(...)` / `abort_with(...)`.

Machine-readable `type` identifiers (such as `"INVALID_POLL_SECRET"`) and `status` codes are **never** translated:

```json
{
  "type": "INVALID_POLL_SECRET",
  "title": "No autorizado",
  "status": 401,
  "detail": "Secreto de emparejamiento inválido."
}
```

## `LocalizeMiddleware`, `.localized()`, and `Accept-Language` Inference

Attach `LocalizeMiddleware` with `.localized()` on any `.openapi()` group, nested router, or individual route (or via `.middleware(LocalizeMiddleware)`):

```rust
use laravel::prelude::*;
use laravel_rust_openapi_doc::prelude::*;

pub fn routes(route: &mut Router) {
    route
        .prefix("/projects")
        .openapi()
        .localized()
        .group(|route| {
            route.get("/", projects::index);
            route.post("/", projects::store).summary("Create a project");
        });
}
```

At runtime, `LocalizeMiddleware`:
1. Negotiates the locale from `Accept-Language` via `request.preferred_locale()` (against `APP_LOCALE` and `lang/*.json`).
2. Calls `laravel::lang::set_locale(&locale)` for the request (and any jobs/notifications it dispatches).
3. Sets `Content-Language` (formatted as a BCP 47 tag, e.g. `pt_BR` → `pt-BR`) and `Vary: Accept-Language` on the response.

In the generated OpenAPI spec, any route carrying `LocalizeMiddleware` automatically documents:
- An optional `Accept-Language` request header parameter (`default` set to `APP_LOCALE` and `examples` listing discovered locales from `APP_LOCALE` + `lang/*.json`).
- A `Content-Language` response header on every response (`enum` listing the supported BCP 47 locales).

### Using Your Own Localization Middleware

If you already negotiate locales in a custom or global Laravel middleware instead of `LocalizeMiddleware`, opt into global header documentation on `OpenApiConfig`:

```rust
config
    .section_mut::<OpenApiConfig>()
    .localize(true)
    .accept_language(true)
    // Optional: override auto-discovery from `APP_LOCALE` + `lang/*.json`:
    .supported_locales(["en", "es", "pt_BR"]);
```

## Localized OpenAPI Specs & Interactive Docs

### What Gets Translated

`localize_spec` translates human-readable documentation strings using `laravel::lang::get!`:

- `info.title`, `info.summary`, `info.description`, `externalDocs.description`
- `tags[*].description`, `servers[*].description`, `servers[*].variables[*].description`
- `paths`, `webhooks`, and `callbacks`: `summary`, `description`, parameter/header/link/requestBody/response/example descriptions
- JSON Schema `title` (from `#[validate(label = "...")]`, reusing the exact same keys Laravel's validator translates) and `description` (from doc comments and `#[openapi(description = "...")]`)
- `OpenApiErrors` bulleted status descriptions and `application/problem+json` example `title` and `detail`
- Built-in inferred response/header descriptions (`"Unauthenticated"`, `"Validation failed"`, `"Preferred response language."`, etc.)

Machine-readable identifiers (`operationId`, schema component names, JSON property names, `$ref`, parameter names, `enum` wire values, `type` error codes, URLs, and versions) are **never** modified.

### Live `/openapi.json` and `/docs` Endpoints

When localization is enabled:
- **`GET /openapi.json`** resolves the locale in order:
  1. Explicit `?locale=<code>` (or `?lang=<code>`) query parameter, e.g. `/openapi.json?locale=es`.
  2. Active `laravel::lang::locale()` if an earlier middleware already switched it away from `APP_LOCALE`.
  3. `request.preferred_locale()` negotiated from `Accept-Language`.
- Each locale's serialized JSON and SHA-256 `ETag` are cached independently inside `OpenApiDocument`, and responses include `Content-Language` and `Vary: Accept-Language` (including on `304 Not Modified`).
- **`GET /docs`** (Scalar / Swagger UI) sets `<html lang="<bcp47>">`, translates the page title and `"API Reference"`, emits `Content-Language` and `Vary: Accept-Language`, and forwards `?locale=...` to the schema URL when explicitly requested (`/docs?locale=es` → `data-url="/openapi.json?locale=es"`).

### Programmatic Helpers

```rust
use laravel_rust_openapi_doc::{openapi_spec, openapi_spec_for_locale, openapi_spec_unlocalized};

// Respects `OpenApiConfig::localize` and the active locale (or `APP_LOCALE`):
let spec = openapi_spec(&app).await;

// Always build the spec translated into a specific locale:
let es_spec = openapi_spec_for_locale(&app, "es").await;

// Always build the raw canonical English spec:
let raw_spec = openapi_spec_unlocalized(&app).await;
```

## CLI Commands

### Publishing Translation Keys (`laravel openapi:lang-publish`)

Mirroring Laravel's built-in `lang:publish <locale>`, extract all translatable OpenAPI strings, `OpenApiErrors` details, HTTP status titles, and `"API Reference"` into `lang/<locale>.json`:

```bash
# Publish Laravel's built-in validation/auth messages:
laravel lang:publish es

# Merge all OpenAPI spec & Problem Details keys into lang/es.json:
laravel openapi:lang-publish es
```

Existing translations and plural objects are preserved; missing keys are inserted with `""` values and sorted alphabetically in 4-space pretty JSON.

### Exporting Localized Specs (`laravel openapi:generate --locale`)

```bash
# Export using APP_LOCALE (translated when localization is enabled):
laravel openapi:generate

# Export an explicit locale to a dedicated file:
laravel openapi:generate --locale es --output openapi.es.json

# Verify CI drift for a localized spec:
laravel openapi:generate --locale es --check --output openapi.es.json
```

---

[Back to README](../README.md)
