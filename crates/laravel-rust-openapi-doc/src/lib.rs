//! OpenAPI 3.1.0 generation, validation-aware schema derivation, route introspection, CLI export,
//! and interactive docs for `laravel-rust` 0.5 applications.
//!
//! # Quick Start
//!
//! 1. Register [`LaravelRustOpenApiProvider`] in `src/app.rs`:
//!
//! ```no_run
//! use laravel::Application;
//! use laravel::foundation::ApplicationBuilder;
//! use laravel_rust_openapi_doc::{LaravelRustOpenApiProvider, OpenApiConfig};
//!
//! pub fn configure() -> ApplicationBuilder {
//!     Application::configure()
//!         .with_providers(|providers| {
//!             providers.add(LaravelRustOpenApiProvider);
//!         })
//!         .with_config(|config, _| {
//!             config
//!                 .section_mut::<OpenApiConfig>()
//!                 .title("My API")
//!                 .version("1.0.0")
//!                 .scalar("/docs");
//!         })
//! }
//! ```
//!
//! 2. Collect documented routes directly inside `src/routes/api.rs` with `.openapi()`:
//!
//! ```no_run
//! use laravel::prelude::*;
//! use laravel_rust_openapi_doc::prelude::*;
//!
//! #[derive(serde::Serialize, OpenApiSchema)]
//! pub struct Ping {
//!     pub ok: bool,
//! }
//!
//! /// Health check endpoint.
//! #[openapi(tags("System"))]
//! pub async fn ping() -> Json<Ping> {
//!     Json(Ping { ok: true })
//! }
//!
//! pub fn routes(route: &mut Router) {
//!     route.openapi().group(|route| {
//!         route.get("/ping", ping);
//!     });
//! }
//! ```
//!
//! # Typed Errors & RFC 9457 Problem Details
//!
//! Every `.openapi()` route group automatically attaches [`ProblemJsonMiddleware`] and defaults
//! [`OpenApiConfig::error_response_format`] to [`ErrorResponseFormat::ProblemJson`] so both the
//! OpenAPI spec and live runtime error responses return RFC 9457 `application/problem+json`
//! (`ProblemDetails`, and `ValidationError` with `errors` for `422` validation failures).
//!
//! Derive [`OpenApiErrors`] alongside `thiserror::Error` and `laravel::errors::Status` (with
//! optional `#[error_type("...")]`, `#[openapi(internal)]`, `#[openapi(skip)]`,
//! `#[openapi(flatten)]`, or `#[openapi(body = ...)]`) to document domain errors automatically
//! from concrete `Result<T, MyError>` return types or via `#[openapi(errors(MyError))]` /
//! `.errors::<MyError>()`.

pub mod builder;
pub mod config;
pub mod docs;
pub mod errors;
pub mod handler;
pub mod localization;
pub mod middleware;
pub mod provider;
pub mod registry;
pub mod resource;
pub mod routing;
pub mod schema;
pub mod security;
pub mod spec;

pub use builder::build_openapi_spec;
pub use config::{
    DEFAULT_DOCS_PATH, DEFAULT_OUTPUT_PATH, DEFAULT_SCALAR_SCRIPT_URL, DEFAULT_SCHEMA_PATH, DocsUi,
    ErrorResponseFormat, OpenApiConfig, ScalarConfig, ScalarLayout, ScalarTheme,
};
pub use errors::{
    OpenApiErrorVariant, OpenApiErrors, PROBLEM_JSON_MEDIA_TYPE, ProblemJsonMiddleware,
    build_problem_example, format_problem_json_response,
};
pub use handler::{ModelBinding, OpenApiHandler, OpenApiInput, OpenApiOutput, OperationDraft};
pub use laravel_rust_openapi_doc_macros::{
    OpenApiErrors, OpenApiSchema, openapi, openapi_middleware, openapi_resource,
};
pub use localization::{
    LocalizeMiddleware, PublishTranslationsOutcome, collect_translatable_strings,
    discover_supported_locales, localize_spec, normalize_locale, publish_openapi_translations,
    to_bcp47_locale, translate_text,
};
pub use middleware::{
    MiddlewareDocContext, MiddlewareDocEntry, MiddlewareInstanceDoc, MiddlewareMatcher,
    OpenApiMiddleware,
};
pub use provider::{
    ApplicationExt, LaravelRustOpenApiProvider, OpenApiApplication, OpenApiDocument,
    OpenApiGenerateCommand, OpenApiLangPublishCommand, WriteOutcome, is_serve_invocation,
    openapi_spec, openapi_spec_for_locale, openapi_spec_unlocalized, sync_openapi_file,
    validate_openapi_wired,
};
pub use resource::{OpenApiResource, OpenApiResourceRoutes};
pub use routing::{
    OpenApiCollector, OpenApiGroup, OpenApiRoute, OpenApiRouteGroupExt, OpenApiRouter,
    OpenApiRouterExt,
};
pub use schema::{FieldConstraints, OpenApiSchema, SchemaRegistry};
pub use security::{AuthGuardChain, MiddlewareSecurityRule, SecurityRequirement, SecurityScheme};
pub use spec::{
    ApiKeyLocation, CallbackSpec, Components, Contact, DiscriminatorSpec, EncodingSpec,
    EncodingStyle, ExampleSpec, ExternalDocumentation, HeaderSpec, Info,
    JSON_SCHEMA_DIALECT_2020_12, License, LicenseSource, LinkSpec, MediaTypeSpec, OAuthFlow,
    OAuthFlows, OPENAPI_JSON_SCHEMA_DIALECT, OPENAPI_VERSION, OpenApiSpec, OperationSpec,
    ParameterLocation, ParameterSpec, ParameterStyle, PathItem, RefOr, Reference, RequestBodySpec,
    ResponseSpec, SecuritySchemeSpec, Server, ServerVariable, Tag, XmlSpec,
};

/// Convenient imports for route files, handlers, and DTOs.
pub mod prelude {
    pub use crate::errors::{OpenApiErrorVariant, OpenApiErrors};
    pub use crate::localization::LocalizeMiddleware;
    pub use crate::middleware::{MiddlewareDocContext, MiddlewareInstanceDoc, OpenApiMiddleware};
    pub use crate::register_openapi_middleware;
    pub use crate::resource::OpenApiResource;
    pub use crate::routing::{OpenApiRouteGroupExt, OpenApiRouterExt};
    pub use crate::schema::OpenApiSchema;
    pub use crate::security::{OAuthFlow, OAuthFlows, SecurityRequirement, SecurityScheme};
    pub use crate::spec::{
        CallbackSpec, DiscriminatorSpec, EncodingSpec, EncodingStyle, ExampleSpec,
        ExternalDocumentation, HeaderSpec, LinkSpec, MediaTypeSpec, OperationSpec,
        ParameterLocation, ParameterSpec, ParameterStyle, PathItem, RefOr, Reference,
        RequestBodySpec, ResponseSpec, Server, ServerVariable, Tag, XmlSpec,
    };
    pub use laravel_rust_openapi_doc_macros::{
        OpenApiErrors, OpenApiSchema, openapi, openapi_middleware, openapi_resource,
    };
}

#[doc(hidden)]
pub mod __private {
    pub use crate::errors::{ErrorTypeProbe, FallbackRuntimeErrorType, LookupRuntimeErrorType};
    pub use crate::middleware::{
        FallbackRequestGuard, GuardInspectorProbe, InspectRequestGuard, inspect_middleware_instance,
    };
    pub use crate::resource::{
        __AddResourceAction, __ResourceMissing, __ResourceProbe, __SkipResourceAction,
    };
    pub use indexmap::IndexMap;
    pub use inventory;
    pub use laravel::http::StatusCode;
    pub use laravel::routing::{Action, RouteModel};
    pub use serde_json;

    /// Autoref probe used by `#[derive(OpenApiSchema)]` to serialize `#[serde(default = "...")]`
    /// and `#[laravel::query]` `#[default = ...]` values without requiring a `Serialize` bound.
    pub struct DefaultProbe<'a, T>(pub &'a T);

    pub trait SerializeDefault {
        fn to_json_default(&self) -> Option<serde_json::Value>;
    }

    impl<T: serde::Serialize> SerializeDefault for &DefaultProbe<'_, T> {
        fn to_json_default(&self) -> Option<serde_json::Value> {
            serde_json::to_value(self.0).ok()
        }
    }

    pub trait FallbackDefault {
        fn to_json_default(&self) -> Option<serde_json::Value> {
            None
        }
    }

    impl<T> FallbackDefault for DefaultProbe<'_, T> {}

    /// Apply a `#[serde(rename_all = "...")]` rule at runtime (used for relationship aggregate
    /// keys emitted by `OpenApiSchema::extra_object_properties`).
    pub fn apply_rename_all(name: &str, rule: &str) -> String {
        match rule {
            "lowercase" => name.to_ascii_lowercase(),
            "UPPERCASE" => name.to_ascii_uppercase(),
            "PascalCase" => to_pascal_case(name),
            "camelCase" => to_camel_case(name),
            "snake_case" => to_snake_case(name),
            "SCREAMING_SNAKE_CASE" => to_snake_case(name).to_ascii_uppercase(),
            "kebab-case" => to_snake_case(name).replace('_', "-"),
            "SCREAMING-KEBAB-CASE" => to_snake_case(name).replace('_', "-").to_ascii_uppercase(),
            _ => name.to_owned(),
        }
    }

    fn to_snake_case(input: &str) -> String {
        let mut out = String::with_capacity(input.len() + 4);
        let mut prev_is_lower = false;
        for ch in input.chars() {
            if ch.is_uppercase() {
                if prev_is_lower && !out.is_empty() {
                    out.push('_');
                }
                out.push(ch.to_ascii_lowercase());
                prev_is_lower = false;
            } else if ch == '-' {
                out.push('_');
                prev_is_lower = false;
            } else {
                out.push(ch);
                prev_is_lower = ch.is_lowercase() || ch.is_ascii_digit();
            }
        }
        out
    }

    fn to_pascal_case(input: &str) -> String {
        input
            .split(['_', '-'])
            .filter(|part| !part.is_empty())
            .map(|part| {
                let mut chars = part.chars();
                match chars.next() {
                    Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                    None => String::new(),
                }
            })
            .collect()
    }

    fn to_camel_case(input: &str) -> String {
        let pascal = to_pascal_case(input);
        let mut chars = pascal.chars();
        match chars.next() {
            Some(first) => format!("{}{}", first.to_ascii_lowercase(), chars.as_str()),
            None => String::new(),
        }
    }
}
