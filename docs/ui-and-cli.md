# Interactive Docs UI & CLI Export

Serve interactive API documentation (Scalar or Swagger UI) alongside your JSON specification, and export or drift-check `openapi.json` from the command line.

## Configuring Scalar UI & Schema Paths

Configure the JSON schema path, Scalar appearance (`ScalarConfig`), and route protection directly on `OpenApiConfig`:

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

## Mounting Doc Routes Manually

You can also mount the OpenAPI JSON schema, Scalar UI, or Swagger UI inside any route group (including inside `.openapi().group(...)`) in `routes/web.rs` or `routes/api.rs`:

```rust
route.prefix("/admin").middleware(Authenticate).group(|route| {
    route.openapi_schema("/openapi.json");
    route.openapi_scalar("/docs");
});
```

## CLI Export (`laravel openapi:generate`)

Generate the OpenAPI JSON file or verify it stays in sync in CI:

```bash
# Write to the configured output_path (e.g. openapi.json)
laravel openapi:generate

# Fail with exit code 1 if the committed spec has drifted (ideal for CI)
laravel openapi:generate --check

# Write to a custom path
laravel openapi:generate --output docs/openapi.json

# Export a localized spec for a specific `lang/<locale>.json` language
laravel openapi:generate --locale es --output openapi.es.json

# Publish all translatable OpenAPI strings and error status titles into `lang/<locale>.json`
laravel openapi:lang-publish es
```

See [Localization & Translations](localization.md) for configuring localized `/openapi.json`, `/docs`, and `Accept-Language` negotiation.

---

[Back to README](../README.md)
