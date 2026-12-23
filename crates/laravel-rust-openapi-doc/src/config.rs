//! Configuration for `laravel-rust-openapi-doc` (`OpenApiConfig`).

use std::any::type_name;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use indexmap::IndexMap;
use laravel::config::Env;
use laravel::routing::Route;
use serde::Serialize;
use serde_json::Value;

use crate::schema::{OpenApiSchema, SchemaRegistry};
use crate::security::{
    GuardInspector, MiddlewareSecurityRule, SecurityRequirement, SecurityScheme,
    inspect_authenticate_via_any,
};
use crate::spec::{
    CallbackSpec, Contact, ExampleSpec, ExternalDocumentation, HeaderSpec, License, LinkSpec,
    OperationSpec, ParameterSpec, PathItem, RefOr, Reference, RequestBodySpec, ResponseSpec,
    SecuritySchemeSpec, Server, Tag, normalize_extension_key,
};

/// Deferred schema-aware builder for a reusable OpenAPI component or webhook.
pub(crate) struct ComponentFactory<T>(Arc<dyn Fn(&mut SchemaRegistry) -> T + Send + Sync>);

impl<T> Clone for ComponentFactory<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> ComponentFactory<T> {
    pub(crate) fn new(f: impl Fn(&mut SchemaRegistry) -> T + Send + Sync + 'static) -> Self {
        Self(Arc::new(f))
    }

    pub(crate) fn build(&self, registry: &mut SchemaRegistry) -> T {
        (self.0)(registry)
    }
}

impl<T> fmt::Debug for ComponentFactory<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<ComponentFactory>")
    }
}

/// Default output file path for `laravel openapi:generate`.
pub const DEFAULT_OUTPUT_PATH: &str = "openapi.json";

/// Default HTTP path for the OpenAPI JSON schema endpoint.
pub const DEFAULT_SCHEMA_PATH: &str = "/openapi.json";

/// Default HTTP path for the interactive documentation UI.
pub const DEFAULT_DOCS_PATH: &str = "/docs";

/// Interactive documentation UI rendered at [`OpenApiConfig::docs_path`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DocsUi {
    /// Do not serve an interactive documentation UI.
    #[default]
    None,
    /// Serve Scalar API Reference (`@scalar/api-reference`).
    Scalar,
    /// Serve Swagger UI.
    Swagger,
}

/// Default response body format applied to inferred `4xx` / `5xx` error responses that do not
/// already declare a body schema (such as `422 ValidationError`, `OpenApiErrors`, or explicit
/// `body = ...`).
#[derive(Debug, Clone, Default)]
pub enum ErrorResponseFormat {
    /// RFC 7807 / RFC 9457 Problem Details: `application/problem+json`
    /// (`#/components/schemas/ProblemDetails`). This is the default and matches
    /// [`ProblemJsonMiddleware`](crate::ProblemJsonMiddleware) automatically attached to every
    /// `.openapi()` route group.
    #[default]
    ProblemJson,
    /// Laravel's standard JSON error envelope: `application/json` with `{ "message": "..." }`
    /// (`#/components/schemas/ErrorResponse`).
    LaravelJson,
    /// Custom media type and schema builder (configured via [`OpenApiConfig::error_response`]).
    Custom {
        /// Response media type (e.g. `"application/problem+json"` or `"application/json"`).
        media_type: String,
        /// Schema builder invoked against [`SchemaRegistry`].
        schema: fn(&mut SchemaRegistry) -> Value,
    },
    /// Emit empty bodies (description only) on inferred `4xx`/`5xx` error responses.
    Empty,
}

/// Default CDN URL for Scalar's standalone API reference script.
pub const DEFAULT_SCALAR_SCRIPT_URL: &str = "https://cdn.jsdelivr.net/npm/@scalar/api-reference";

/// Built-in Scalar API Reference themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ScalarTheme {
    /// Alternate theme.
    Alternate,
    /// Default theme.
    Default,
    /// Moon theme.
    Moon,
    /// Purple theme.
    Purple,
    /// Solarized theme.
    Solarized,
    /// Blue Planet theme.
    BluePlanet,
    /// Saturn theme.
    Saturn,
    /// Kepler theme.
    Kepler,
    /// Mars theme.
    Mars,
    /// Deep Space theme.
    DeepSpace,
    /// Laserwave theme.
    Laserwave,
    /// Unstyled / none.
    None,
}

/// Scalar API Reference layout mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ScalarLayout {
    /// Modern three-column layout (Scalar default).
    Modern,
    /// Classic Swagger-like layout.
    Classic,
}

/// Customization options for the Scalar API Reference UI (`data-configuration`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScalarConfig {
    /// Optional custom script URL (defaults to [`DEFAULT_SCALAR_SCRIPT_URL`]).
    pub script_url: Option<String>,
    /// Visual theme.
    pub theme: Option<ScalarTheme>,
    /// Layout mode (`modern` or `classic`).
    pub layout: Option<ScalarLayout>,
    /// Whether dark mode is enabled by default.
    pub dark_mode: Option<bool>,
    /// Hide the Models / Schemas section.
    pub hide_models: Option<bool>,
    /// Hide the "Download OpenAPI Document" button.
    pub hide_download_button: Option<bool>,
    /// Hide the "Test Request" client button.
    pub hide_test_request_button: Option<bool>,
    /// Hide the search bar.
    pub hide_search: Option<bool>,
    /// Hide the dark/light mode toggle.
    pub hide_dark_mode_toggle: Option<bool>,
    /// Show or hide the sidebar.
    pub show_sidebar: Option<bool>,
    /// Whether Scalar should load its default web fonts.
    pub with_default_fonts: Option<bool>,
    /// Custom CSS injected into Scalar.
    pub custom_css: Option<String>,
    /// Additional raw Scalar configuration key-value pairs.
    pub extra: IndexMap<String, Value>,
}

impl ScalarConfig {
    /// Create a default [`ScalarConfig`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Override the Scalar JS bundle URL (for pinning a version or self-hosting).
    pub fn script_url(mut self, url: impl Into<String>) -> Self {
        self.script_url = Some(url.into());
        self
    }

    /// Set the Scalar visual theme.
    pub fn theme(mut self, theme: ScalarTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Set the Scalar layout (`Modern` or `Classic`).
    pub fn layout(mut self, layout: ScalarLayout) -> Self {
        self.layout = Some(layout);
        self
    }

    /// Enable or disable dark mode by default.
    pub fn dark_mode(mut self, enabled: bool) -> Self {
        self.dark_mode = Some(enabled);
        self
    }

    /// Hide or show the Schemas/Models section.
    pub fn hide_models(mut self, hide: bool) -> Self {
        self.hide_models = Some(hide);
        self
    }

    /// Hide or show the download spec button.
    pub fn hide_download_button(mut self, hide: bool) -> Self {
        self.hide_download_button = Some(hide);
        self
    }

    /// Hide or show the interactive "Test Request" client button.
    pub fn hide_test_request_button(mut self, hide: bool) -> Self {
        self.hide_test_request_button = Some(hide);
        self
    }

    /// Hide or show the search bar.
    pub fn hide_search(mut self, hide: bool) -> Self {
        self.hide_search = Some(hide);
        self
    }

    /// Hide or show the dark mode toggle.
    pub fn hide_dark_mode_toggle(mut self, hide: bool) -> Self {
        self.hide_dark_mode_toggle = Some(hide);
        self
    }

    /// Show or hide the sidebar.
    pub fn show_sidebar(mut self, show: bool) -> Self {
        self.show_sidebar = Some(show);
        self
    }

    /// Enable or disable Scalar's default web fonts.
    pub fn with_default_fonts(mut self, enabled: bool) -> Self {
        self.with_default_fonts = Some(enabled);
        self
    }

    /// Inject custom CSS into Scalar.
    pub fn custom_css(mut self, css: impl Into<String>) -> Self {
        self.custom_css = Some(css.into());
        self
    }

    /// Set any additional Scalar configuration property directly.
    pub fn option(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extra.insert(key.into(), value);
        self
    }

    /// Effective script URL for `<script src="...">`.
    pub fn effective_script_url(&self) -> &str {
        self.script_url
            .as_deref()
            .unwrap_or(DEFAULT_SCALAR_SCRIPT_URL)
    }

    /// Serialize configured options into a JSON object for `data-configuration`, or `None` if empty.
    pub fn to_data_configuration_json(&self) -> Option<String> {
        let mut map = serde_json::Map::new();
        if let Some(theme) = self.theme
            && let Ok(v) = serde_json::to_value(theme)
        {
            map.insert("theme".to_owned(), v);
        }
        if let Some(layout) = self.layout
            && let Ok(v) = serde_json::to_value(layout)
        {
            map.insert("layout".to_owned(), v);
        }
        if let Some(v) = self.dark_mode {
            map.insert("darkMode".to_owned(), Value::Bool(v));
        }
        if let Some(v) = self.hide_models {
            map.insert("hideModels".to_owned(), Value::Bool(v));
        }
        if let Some(v) = self.hide_download_button {
            map.insert("hideDownloadButton".to_owned(), Value::Bool(v));
        }
        if let Some(v) = self.hide_test_request_button {
            map.insert("hideTestRequestButton".to_owned(), Value::Bool(v));
        }
        if let Some(v) = self.hide_search {
            map.insert("hideSearch".to_owned(), Value::Bool(v));
        }
        if let Some(v) = self.hide_dark_mode_toggle {
            map.insert("hideDarkModeToggle".to_owned(), Value::Bool(v));
        }
        if let Some(v) = self.show_sidebar {
            map.insert("showSidebar".to_owned(), Value::Bool(v));
        }
        if let Some(v) = self.with_default_fonts {
            map.insert("withDefaultFonts".to_owned(), Value::Bool(v));
        }
        if let Some(css) = &self.custom_css {
            map.insert("customCss".to_owned(), Value::String(css.clone()));
        }
        for (k, v) in &self.extra {
            map.insert(k.clone(), v.clone());
        }
        if map.is_empty() {
            None
        } else {
            serde_json::to_string(&Value::Object(map)).ok()
        }
    }
}

/// Configuration section registered by [`LaravelRustOpenApiProvider`](crate::LaravelRustOpenApiProvider).
///
/// Customize via `Application::configure().with_config(...)` or environment variables:
/// - `OPENAPI_TITLE`: API title
/// - `OPENAPI_VERSION`: API version (default `"1.0.0"`)
/// - `OPENAPI_OUTPUT_PATH`: destination file for `laravel openapi:generate` (default `"openapi.json"`)
/// - `OPENAPI_API_PREFIX`: fallback API prefix when building without `RouteTable` (default `"/api"`)
/// - `OPENAPI_SERVE_SCHEMA`: `"true"` / `"false"` (serve `/openapi.json`)
/// - `OPENAPI_SCHEMA_PATH`: schema endpoint path (default `"/openapi.json"`)
/// - `OPENAPI_DOCS_UI`: `"none"` | `"scalar"` | `"swagger"`
/// - `OPENAPI_DOCS_PATH`: interactive docs endpoint path (default `"/docs"`)
/// - `OPENAPI_LOCALIZE`: `"true"` / `"false"` (enable `laravel::lang` translation for specs, docs
///   UI, and `ProblemJsonMiddleware`; auto-enabled when `APP_LOCALE` or `APP_FALLBACK_LOCALE` is
///   set in the environment)
/// - `OPENAPI_ACCEPT_LANGUAGE`: `"true"` / `"false"` (document `Accept-Language` and
///   `Content-Language` headers on every operation even without `LocalizeMiddleware`)
#[derive(Debug, Clone)]
pub struct OpenApiConfig {
    /// OpenAPI `info.title`.
    pub title: String,
    /// OpenAPI `info.version`.
    pub version: String,
    /// Optional `info.summary`.
    pub summary: Option<String>,
    /// Optional `info.description`.
    pub description: Option<String>,
    /// Optional `info.termsOfService`.
    pub terms_of_service: Option<String>,
    /// Optional `info.contact`.
    pub contact: Option<Contact>,
    /// Optional `info.license`.
    pub license: Option<License>,
    /// Specification extensions (`x-*` fields) attached to `info`.
    pub info_extensions: IndexMap<String, Value>,
    /// Default JSON Schema dialect URI (`jsonSchemaDialect`, OpenAPI 3.1.0).
    pub json_schema_dialect: Option<String>,
    /// OpenAPI `servers` list.
    pub servers: Vec<Server>,
    /// Top-level `tags` metadata.
    pub tags: Vec<Tag>,
    /// Top-level `externalDocs` metadata.
    pub external_docs: Option<ExternalDocumentation>,
    /// Top-level specification extensions (`x-*` fields) attached to the root document.
    pub extensions: IndexMap<String, Value>,
    /// Specification extensions (`x-*` fields) attached to `components`.
    pub component_extensions: IndexMap<String, Value>,
    /// Destination path for `laravel openapi:generate`.
    pub output_path: PathBuf,
    /// Fallback prefix applied to `.openapi()` routes if built without `RouteTable`.
    pub api_prefix: String,
    /// Whether to expose the JSON schema endpoint at `schema_path`.
    pub serve_schema: bool,
    /// HTTP path serving the OpenAPI JSON schema.
    pub schema_path: String,
    /// Interactive documentation UI to serve at `docs_path`.
    pub docs_ui: DocsUi,
    /// HTTP path serving the interactive documentation UI.
    pub docs_path: String,
    /// Customization options for Scalar API Reference.
    pub scalar_config: ScalarConfig,
    /// Optional hook to attach middleware or route settings to the served docs & schema routes.
    pub protect_docs: Option<fn(&mut Route)>,
    /// Whether booting `serve` without calling [`ApplicationExt::with_openapi`](crate::ApplicationExt::with_openapi)
    /// returns a startup error. Defaults to `true`.
    pub require_wired: bool,
    /// Named security schemes emitted under `components.securitySchemes`.
    pub security_schemes: IndexMap<String, RefOr<SecuritySchemeSpec>>,
    /// Global security requirements emitted at the top level of the OpenAPI document.
    pub global_security: Vec<SecurityRequirement>,
    /// Middleware-to-security mapping rules.
    pub middleware_security: Vec<MiddlewareSecurityRule>,
    /// Fallback security requirement applied when a route uses `Authenticated<U>` or
    /// `Authenticate` middleware and no more-specific middleware rule matched.
    pub default_auth_security: Option<Vec<SecurityRequirement>>,
    /// Default body format attached to inferred `4xx` / `5xx` error responses without an explicit
    /// body schema. Defaults to [`ErrorResponseFormat::ProblemJson`] (`application/problem+json`).
    pub error_response_format: ErrorResponseFormat,
    /// Translate OpenAPI spec prose, docs UI, and [`ProblemJsonMiddleware`](crate::ProblemJsonMiddleware)
    /// responses via `laravel-rust` 0.5's `laravel::lang` system.
    ///
    /// Automatically enabled by [`OpenApiConfig::from_env`] when `APP_LOCALE` or
    /// `APP_FALLBACK_LOCALE` is present in the environment (or when `OPENAPI_LOCALIZE=true`), and
    /// configurable explicitly via [`Self::localize`].
    pub localize: bool,
    /// Document the `Accept-Language` request header and `Content-Language` response header on
    /// every OpenAPI operation (useful when localization is handled globally or by custom
    /// middleware instead of [`LocalizeMiddleware`](crate::LocalizeMiddleware)).
    pub accept_language: bool,
    /// Explicit list of supported locales documented for `Accept-Language` / `Content-Language`
    /// headers (e.g. `["en", "es", "pt_BR"]`). When empty, locales are auto-discovered from
    /// `APP_LOCALE` and `lang/*.json`.
    pub supported_locales: Vec<String>,
    /// Auto-discovered locales populated from Laravel's `app` config (`APP_LOCALE` + `lang/*.json`)
    /// during provider registration.
    pub(crate) discovered_locales: Vec<String>,
    /// Explicit path-level [`PathItem`] metadata merged onto `paths.<path>` (`$ref`, `summary`,
    /// `description`, `servers`, `parameters`, `extensions`, or manual operations).
    pub(crate) path_items: IndexMap<String, ComponentFactory<PathItem>>,
    /// Top-level incoming webhooks (`webhooks.<name>`, OpenAPI 3.1.0).
    pub(crate) webhooks: IndexMap<String, ComponentFactory<PathItem>>,
    /// Reusable raw or custom schemas (`components.schemas.<name>`).
    pub(crate) component_schemas: IndexMap<String, ComponentFactory<Value>>,
    /// Reusable responses (`components.responses.<name>`).
    pub(crate) component_responses: IndexMap<String, ComponentFactory<RefOr<ResponseSpec>>>,
    /// Reusable parameters (`components.parameters.<name>`).
    pub(crate) component_parameters: IndexMap<String, ComponentFactory<RefOr<ParameterSpec>>>,
    /// Reusable examples (`components.examples.<name>`).
    pub component_examples: IndexMap<String, RefOr<ExampleSpec>>,
    /// Reusable request bodies (`components.requestBodies.<name>`).
    pub(crate) component_request_bodies: IndexMap<String, ComponentFactory<RefOr<RequestBodySpec>>>,
    /// Reusable headers (`components.headers.<name>`).
    pub(crate) component_headers: IndexMap<String, ComponentFactory<RefOr<HeaderSpec>>>,
    /// Reusable links (`components.links.<name>`).
    pub(crate) component_links: IndexMap<String, ComponentFactory<RefOr<LinkSpec>>>,
    /// Reusable callbacks (`components.callbacks.<name>`).
    pub(crate) component_callbacks: IndexMap<String, ComponentFactory<RefOr<CallbackSpec>>>,
    /// Reusable path items (`components.pathItems.<name>`, OpenAPI 3.1.0).
    pub(crate) component_path_items: IndexMap<String, ComponentFactory<PathItem>>,
    /// Registered `AuthenticateVia<G>` inspectors populated by [`Self::guard_security`],
    /// [`Self::security_for_guard`], and [`Self::register_guard`].
    pub(crate) guard_inspectors: Vec<GuardInspector>,
}

impl Default for OpenApiConfig {
    fn default() -> Self {
        Self {
            title: "API Documentation".to_owned(),
            version: "1.0.0".to_owned(),
            summary: None,
            description: None,
            terms_of_service: None,
            contact: None,
            license: None,
            info_extensions: IndexMap::new(),
            json_schema_dialect: None,
            servers: Vec::new(),
            tags: Vec::new(),
            external_docs: None,
            extensions: IndexMap::new(),
            component_extensions: IndexMap::new(),
            output_path: PathBuf::from(DEFAULT_OUTPUT_PATH),
            api_prefix: "/api".to_owned(),
            serve_schema: false,
            schema_path: DEFAULT_SCHEMA_PATH.to_owned(),
            docs_ui: DocsUi::None,
            docs_path: DEFAULT_DOCS_PATH.to_owned(),
            scalar_config: ScalarConfig::default(),
            protect_docs: None,
            require_wired: true,
            security_schemes: IndexMap::new(),
            global_security: Vec::new(),
            middleware_security: Vec::new(),
            default_auth_security: None,
            error_response_format: ErrorResponseFormat::default(),
            localize: false,
            accept_language: false,
            supported_locales: Vec::new(),
            discovered_locales: Vec::new(),
            path_items: IndexMap::new(),
            webhooks: IndexMap::new(),
            component_schemas: IndexMap::new(),
            component_responses: IndexMap::new(),
            component_parameters: IndexMap::new(),
            component_examples: IndexMap::new(),
            component_request_bodies: IndexMap::new(),
            component_headers: IndexMap::new(),
            component_links: IndexMap::new(),
            component_callbacks: IndexMap::new(),
            component_path_items: IndexMap::new(),
            guard_inspectors: Vec::new(),
        }
    }
}

impl OpenApiConfig {
    /// Create a default configuration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build configuration from environment variables, falling back to defaults.
    pub fn from_env(env: &Env) -> Self {
        let mut config = Self::default();

        if let Some(title) = env.get::<String>("OPENAPI_TITLE")
            && !title.trim().is_empty()
        {
            config.title = title;
        } else if let Some(app_name) = env.get::<String>("APP_NAME")
            && !app_name.trim().is_empty()
        {
            config.title = app_name;
        }

        if let Some(version) = env.get::<String>("OPENAPI_VERSION")
            && !version.trim().is_empty()
        {
            config.version = version;
        }

        if let Some(output) = env.get::<String>("OPENAPI_OUTPUT_PATH")
            && !output.trim().is_empty()
        {
            config.output_path = PathBuf::from(output);
        }

        if let Some(prefix) = env.get::<String>("OPENAPI_API_PREFIX") {
            config.api_prefix = prefix;
        }

        if let Some(serve) = env.get::<String>("OPENAPI_SERVE_SCHEMA") {
            config.serve_schema = matches!(
                serve.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            );
        }

        if let Some(path) = env.get::<String>("OPENAPI_SCHEMA_PATH")
            && !path.trim().is_empty()
        {
            config.schema_path = normalize_local_path(&path);
        }

        if let Some(ui) = env.get::<String>("OPENAPI_DOCS_UI") {
            match ui.trim().to_ascii_lowercase().as_str() {
                "scalar" => {
                    config.docs_ui = DocsUi::Scalar;
                    config.serve_schema = true;
                }
                "swagger" => {
                    config.docs_ui = DocsUi::Swagger;
                    config.serve_schema = true;
                }
                "none" | "false" | "0" => config.docs_ui = DocsUi::None,
                _ => {}
            }
        }

        if let Some(path) = env.get::<String>("OPENAPI_DOCS_PATH")
            && !path.trim().is_empty()
        {
            config.docs_path = normalize_local_path(&path);
        }

        if let Some(localize) = env.get::<String>("OPENAPI_LOCALIZE") {
            match localize.trim().to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => config.localize = true,
                "0" | "false" | "no" | "off" => config.localize = false,
                _ => {}
            }
        } else if env
            .get::<String>("APP_LOCALE")
            .is_some_and(|v| !v.trim().is_empty())
            || env
                .get::<String>("APP_FALLBACK_LOCALE")
                .is_some_and(|v| !v.trim().is_empty())
        {
            config.localize = true;
        }

        if let Some(accept_lang) = env.get::<String>("OPENAPI_ACCEPT_LANGUAGE") {
            config.accept_language = matches!(
                accept_lang.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            );
        }

        config
    }

    /// Set `info.title`.
    pub fn title(&mut self, title: impl Into<String>) -> &mut Self {
        self.title = title.into();
        self
    }

    /// Set `info.version`.
    pub fn version(&mut self, version: impl Into<String>) -> &mut Self {
        self.version = version.into();
        self
    }

    /// Set `info.summary`.
    pub fn summary(&mut self, summary: impl Into<String>) -> &mut Self {
        self.summary = Some(summary.into());
        self
    }

    /// Set `info.description`.
    pub fn description(&mut self, description: impl Into<String>) -> &mut Self {
        self.description = Some(description.into());
        self
    }

    /// Set `info.termsOfService`.
    pub fn terms_of_service(&mut self, url: impl Into<String>) -> &mut Self {
        self.terms_of_service = Some(url.into());
        self
    }

    /// Set `info.contact`.
    pub fn contact(&mut self, contact: Contact) -> &mut Self {
        self.contact = Some(contact);
        self
    }

    /// Set `info.license`.
    pub fn license(&mut self, license: License) -> &mut Self {
        self.license = Some(license);
        self
    }

    /// Attach a specification extension (`x-*` field) onto `info`.
    pub fn info_extension(&mut self, key: impl Into<String>, value: Value) -> &mut Self {
        self.info_extensions
            .insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields) onto `info`.
    pub fn info_extensions<I, K>(&mut self, extensions: I) -> &mut Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.info_extensions
                .insert(normalize_extension_key(key), value);
        }
        self
    }

    /// Set the top-level `jsonSchemaDialect` URI (OpenAPI 3.1.0, e.g.
    /// [`JSON_SCHEMA_DIALECT_2020_12`](crate::JSON_SCHEMA_DIALECT_2020_12)).
    pub fn json_schema_dialect(&mut self, dialect: impl Into<String>) -> &mut Self {
        self.json_schema_dialect = Some(dialect.into());
        self
    }

    /// Add a target server entry.
    pub fn server(&mut self, server: Server) -> &mut Self {
        self.servers.push(server);
        self
    }

    /// Add a top-level tag definition.
    pub fn tag(&mut self, tag: Tag) -> &mut Self {
        self.tags.push(tag);
        self
    }

    /// Set top-level `externalDocs` metadata.
    pub fn external_docs(&mut self, docs: ExternalDocumentation) -> &mut Self {
        self.external_docs = Some(docs);
        self
    }

    /// Attach a specification extension (`x-*` field) at the root of the OpenAPI document.
    pub fn extension(&mut self, key: impl Into<String>, value: Value) -> &mut Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields) at the root of the OpenAPI document.
    pub fn extensions<I, K>(&mut self, extensions: I) -> &mut Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }

    /// Attach a specification extension (`x-*` field) onto `components`.
    pub fn component_extension(&mut self, key: impl Into<String>, value: Value) -> &mut Self {
        self.component_extensions
            .insert(normalize_extension_key(key), value);
        self
    }

    /// Set the output file path used by `laravel openapi:generate`.
    pub fn output_path(&mut self, path: impl Into<PathBuf>) -> &mut Self {
        self.output_path = path.into();
        self
    }

    /// Set the fallback API prefix used when generating without `RouteTable`.
    pub fn api_prefix(&mut self, prefix: impl Into<String>) -> &mut Self {
        self.api_prefix = prefix.into();
        self
    }

    /// Enable or disable serving the JSON schema endpoint (`schema_path`).
    pub fn serve_schema(&mut self, enabled: bool) -> &mut Self {
        self.serve_schema = enabled;
        self
    }

    /// Set the HTTP path for the OpenAPI JSON schema endpoint.
    pub fn schema_path(&mut self, path: impl Into<String>) -> &mut Self {
        self.schema_path = normalize_local_path(&path.into());
        self
    }

    /// Serve the interactive Scalar API Reference UI at `path` (and enable the schema endpoint).
    pub fn scalar(&mut self, path: impl Into<String>) -> &mut Self {
        self.docs_ui = DocsUi::Scalar;
        self.docs_path = normalize_local_path(&path.into());
        self.serve_schema = true;
        self
    }

    /// Serve Scalar API Reference at `path` with explicit [`ScalarConfig`] customization.
    pub fn scalar_with(&mut self, path: impl Into<String>, config: ScalarConfig) -> &mut Self {
        self.scalar(path);
        self.scalar_config = config;
        self
    }

    /// Configure [`ScalarConfig`] options for the Scalar UI.
    pub fn scalar_config(&mut self, config: ScalarConfig) -> &mut Self {
        self.scalar_config = config;
        self
    }

    /// Attach middleware or route settings to the served `/openapi.json` and `/docs` routes.
    ///
    /// ```no_run
    /// # use laravel::auth::Authenticate;
    /// # use laravel_rust_openapi_doc::OpenApiConfig;
    /// # let mut cfg = OpenApiConfig::new();
    /// cfg.scalar("/docs").protect_docs(|route| {
    ///     route.middleware(Authenticate);
    /// });
    /// ```
    pub fn protect_docs(&mut self, configure: fn(&mut Route)) -> &mut Self {
        self.protect_docs = Some(configure);
        self
    }

    /// Control whether booting `serve` fails when [`ApplicationExt::with_openapi`](crate::ApplicationExt::with_openapi)
    /// was not called in `src/main.rs`. Defaults to `true`.
    pub fn require_wired(&mut self, required: bool) -> &mut Self {
        self.require_wired = required;
        self
    }

    /// Serve Swagger UI (and enable the schema endpoint).
    pub fn swagger(&mut self, path: impl Into<String>) -> &mut Self {
        self.docs_ui = DocsUi::Swagger;
        self.docs_path = normalize_local_path(&path.into());
        self.serve_schema = true;
        self
    }

    /// Set the interactive docs UI mode directly.
    pub fn docs_ui(&mut self, ui: DocsUi) -> &mut Self {
        self.docs_ui = ui;
        if ui != DocsUi::None {
            self.serve_schema = true;
        }
        self
    }

    /// Set the HTTP path for the interactive documentation UI.
    pub fn docs_path(&mut self, path: impl Into<String>) -> &mut Self {
        self.docs_path = normalize_local_path(&path.into());
        self
    }

    /// Register a named security scheme under `components.securitySchemes` (accepts
    /// [`SecurityScheme`], [`SecuritySchemeSpec`], [`Reference`], or [`RefOr<SecuritySchemeSpec>`]).
    pub fn security_scheme(
        &mut self,
        name: impl Into<String>,
        scheme: impl Into<RefOr<SecuritySchemeSpec>>,
    ) -> &mut Self {
        self.security_schemes.insert(name.into(), scheme.into());
        self
    }

    /// Register a `$ref` [`Reference`] under `components.securitySchemes`.
    pub fn security_scheme_ref(
        &mut self,
        name: impl Into<String>,
        reference: Reference,
    ) -> &mut Self {
        self.security_schemes
            .insert(name.into(), RefOr::Ref(reference));
        self
    }

    /// Add a global security requirement applied to all operations unless overridden.
    pub fn global_security(&mut self, requirement: impl Into<SecurityRequirement>) -> &mut Self {
        self.global_security.push(requirement.into());
        self
    }

    /// Set the fallback security requirement used when a route has `Authenticated<U>` or
    /// `Authenticate` middleware and no more-specific middleware rule matched.
    pub fn default_auth_security(
        &mut self,
        requirement: impl Into<SecurityRequirement>,
    ) -> &mut Self {
        self.default_auth_security
            .get_or_insert_with(Vec::new)
            .push(requirement.into());
        self
    }

    /// Map a Laravel middleware type `M` (for example `Authenticate`) to one or
    /// more OpenAPI security requirements.
    pub fn middleware_security<M: 'static>(
        &mut self,
        requirement: impl Into<SecurityRequirement>,
    ) -> &mut Self {
        self.middleware_security.push(MiddlewareSecurityRule {
            middleware_pattern: type_name::<M>().to_owned(),
            requirements: vec![requirement.into()],
            adds_unauthorized_response: true,
        });
        self
    }

    /// Map a middleware name or suffix (as shown in `RouteInfo::middleware`) to an OpenAPI
    /// security requirement.
    pub fn middleware_security_by_name(
        &mut self,
        middleware_pattern: impl Into<String>,
        requirement: impl Into<SecurityRequirement>,
    ) -> &mut Self {
        self.middleware_security.push(MiddlewareSecurityRule {
            middleware_pattern: middleware_pattern.into(),
            requirements: vec![requirement.into()],
            adds_unauthorized_response: true,
        });
        self
    }

    /// Register a security scheme AND bind middleware `M` to require it in one call.
    pub fn security_for_middleware<M: 'static>(
        &mut self,
        scheme_name: impl Into<String>,
        scheme: SecurityScheme,
    ) -> &mut Self {
        let name = scheme_name.into();
        self.security_scheme(name.clone(), scheme);
        self.middleware_security::<M>(SecurityRequirement::scheme(name))
    }

    /// Register a [`RequestGuard`](laravel::auth::RequestGuard) type `G` so
    /// `.openapi().middleware(Authenticate::via::<G>()...)` can inspect runtime guard chains
    /// (`.or::<G2>()`, `.or_session()`, `.optional()`) even when relying on
    /// [`Self::default_auth_security`] without an explicit per-guard rule.
    ///
    /// Called automatically by [`Self::guard_security`] and [`Self::security_for_guard`].
    pub fn register_guard<G: laravel::auth::RequestGuard>(&mut self) -> &mut Self {
        let inspector: GuardInspector = inspect_authenticate_via_any::<G>;
        if !self
            .guard_inspectors
            .iter()
            .any(|existing| std::ptr::fn_addr_eq(*existing, inspector))
        {
            self.guard_inspectors.push(inspector);
        }
        self
    }

    /// Map a Laravel [`RequestGuard`](laravel::auth::RequestGuard) (`Authenticate::via::<G>()`,
    /// including `.or::<G>()`, `.or_session()`, and `.optional()` chains) to an OpenAPI security
    /// requirement.
    pub fn guard_security<G: laravel::auth::RequestGuard>(
        &mut self,
        requirement: impl Into<SecurityRequirement>,
    ) -> &mut Self {
        self.register_guard::<G>();
        self.middleware_security_by_name(type_name::<G>(), requirement)
    }

    /// Register a security scheme AND bind `Authenticate::via::<G>()` (including guard chains) to
    /// require it in one call.
    pub fn security_for_guard<G: laravel::auth::RequestGuard>(
        &mut self,
        scheme_name: impl Into<String>,
        scheme: SecurityScheme,
    ) -> &mut Self {
        let name = scheme_name.into();
        self.security_scheme(name.clone(), scheme);
        self.guard_security::<G>(SecurityRequirement::scheme(name))
    }

    /// Map Laravel's session guard (`Authenticate` middleware and `.or_session()` on
    /// `Authenticate::via::<G>()`) to an OpenAPI security requirement.
    pub fn session_security(&mut self, requirement: impl Into<SecurityRequirement>) -> &mut Self {
        self.middleware_security::<laravel::auth::Authenticate>(requirement)
    }

    /// Register a security scheme AND bind Laravel's session guard (`Authenticate` and
    /// `.or_session()`) to it in one call.
    pub fn security_for_session(
        &mut self,
        scheme_name: impl Into<String>,
        scheme: SecurityScheme,
    ) -> &mut Self {
        let name = scheme_name.into();
        self.security_scheme(name.clone(), scheme);
        self.session_security(SecurityRequirement::scheme(name))
    }

    /// Document inferred `4xx` / `5xx` error responses using RFC 7807 / RFC 9457
    /// `application/problem+json` (`#/components/schemas/ProblemDetails`).
    ///
    /// This is already the default for all OpenAPI endpoints.
    pub fn problem_json_errors(&mut self) -> &mut Self {
        self.error_response_format = ErrorResponseFormat::ProblemJson;
        self
    }

    /// Document inferred `4xx` / `5xx` error responses using Laravel's `{ "message": "..." }`
    /// JSON envelope (`application/json`, `#/components/schemas/ErrorResponse`).
    ///
    /// Note that `.openapi()` route groups still attach
    /// [`ProblemJsonMiddleware`](crate::ProblemJsonMiddleware) at runtime unless removed with
    /// `.without_middleware::<ProblemJsonMiddleware>()`.
    pub fn laravel_json_errors(&mut self) -> &mut Self {
        self.error_response_format = ErrorResponseFormat::LaravelJson;
        self
    }

    /// Document inferred `4xx` / `5xx` error responses using a custom `OpenApiSchema` type `T`
    /// and media type (for example `"application/problem+json"` or `"application/json"`).
    pub fn error_response<T: OpenApiSchema>(&mut self, media_type: impl Into<String>) -> &mut Self {
        self.error_response_format = ErrorResponseFormat::Custom {
            media_type: media_type.into(),
            schema: T::schema_ref,
        };
        self
    }

    /// Document inferred `4xx` / `5xx` error responses using `application/json` and custom
    /// `OpenApiSchema` type `T`.
    pub fn error_response_json<T: OpenApiSchema>(&mut self) -> &mut Self {
        self.error_response::<T>("application/json")
    }

    /// Emit empty bodies (description only) on inferred `4xx` / `5xx` error responses instead of
    /// the default RFC 9457 `application/problem+json` error schema.
    pub fn empty_error_responses(&mut self) -> &mut Self {
        self.error_response_format = ErrorResponseFormat::Empty;
        self
    }

    /// Enable or disable `laravel::lang` localization for OpenAPI specs, live docs UI, and
    /// [`ProblemJsonMiddleware`](crate::ProblemJsonMiddleware) responses.
    ///
    /// Automatically enabled by [`Self::from_env`] whenever `APP_LOCALE` or `APP_FALLBACK_LOCALE`
    /// is set in the environment (or `OPENAPI_LOCALIZE=true`).
    pub fn localize(&mut self, enabled: bool) -> &mut Self {
        self.localize = enabled;
        self
    }

    /// Document the `Accept-Language` request header and `Content-Language` response header on
    /// every OpenAPI operation.
    ///
    /// Routes using [`LocalizeMiddleware`](crate::LocalizeMiddleware) or `.localized()` already
    /// document these headers automatically; enable this when using your own custom or global
    /// localization middleware.
    pub fn accept_language(&mut self, enabled: bool) -> &mut Self {
        self.accept_language = enabled;
        self
    }

    /// Explicitly set the supported locales documented for `Accept-Language` and
    /// `Content-Language` headers (e.g. `["en", "es", "pt_BR"]`).
    ///
    /// When left empty, supported locales are discovered automatically from `APP_LOCALE` and
    /// `lang/*.json`.
    pub fn supported_locales<I, S>(&mut self, locales: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.supported_locales = locales.into_iter().map(Into::into).collect();
        self
    }

    /// Configure path-level metadata (`$ref`, `summary`, `description`, `servers`, shared
    /// `parameters`, `extensions`, or manual operations) merged onto `paths.<path>`.
    pub fn path_item(&mut self, path: impl Into<String>, path_item: PathItem) -> &mut Self {
        self.path_items.insert(
            path.into(),
            ComponentFactory::new(move |_| path_item.clone()),
        );
        self
    }

    /// Configure path-level metadata merged onto `paths.<path>` with access to the shared
    /// [`SchemaRegistry`].
    pub fn path_item_with(
        &mut self,
        path: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> PathItem + Send + Sync + 'static,
    ) -> &mut Self {
        self.path_items
            .insert(path.into(), ComponentFactory::new(build));
        self
    }

    /// Register a top-level OpenAPI 3.1.0 webhook (`webhooks.<name>`).
    ///
    /// Pass a [`PathItem`] directly (including [`PathItem::component`] for a `$ref` into
    /// `components.pathItems`), or use [`Self::webhook_with`] / [`Self::json_webhook`] when the
    /// webhook payload references [`OpenApiSchema`] DTOs.
    pub fn webhook(&mut self, name: impl Into<String>, path_item: PathItem) -> &mut Self {
        self.webhooks.insert(
            name.into(),
            ComponentFactory::new(move |_| path_item.clone()),
        );
        self
    }

    /// Register a top-level OpenAPI 3.1.0 webhook (`webhooks.<name>`) built with access to the
    /// shared [`SchemaRegistry`] so referenced [`OpenApiSchema`] types are automatically emitted
    /// under `components.schemas`.
    pub fn webhook_with(
        &mut self,
        name: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> PathItem + Send + Sync + 'static,
    ) -> &mut Self {
        self.webhooks
            .insert(name.into(), ComponentFactory::new(build));
        self
    }

    /// Register a top-level `POST` JSON webhook (`webhooks.<name>`) whose request body is derived
    /// from `T: OpenApiSchema` and whose default acknowledgement response is `200 Webhook received`.
    pub fn json_webhook<T: OpenApiSchema>(
        &mut self,
        name: impl Into<String>,
        summary: impl Into<String>,
    ) -> &mut Self {
        let summary = summary.into();
        self.webhook_with(name, move |registry| {
            let schema = T::schema_ref(registry);
            PathItem::new().post(
                OperationSpec::new()
                    .summary(summary.clone())
                    .request_body(RequestBodySpec::json(schema))
                    .response("200", ResponseSpec::empty("Webhook received")),
            )
        })
    }

    /// Register a raw JSON Schema under `components.schemas.<name>`.
    pub fn schema_component(&mut self, name: impl Into<String>, schema: Value) -> &mut Self {
        self.component_schemas
            .insert(name.into(), ComponentFactory::new(move |_| schema.clone()));
        self
    }

    /// Register a schema built with access to [`SchemaRegistry`] under `components.schemas.<name>`.
    pub fn schema_component_with(
        &mut self,
        name: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> Value + Send + Sync + 'static,
    ) -> &mut Self {
        self.component_schemas
            .insert(name.into(), ComponentFactory::new(build));
        self
    }

    /// Register a reusable response under `components.responses.<name>`.
    ///
    /// Operations can reference it with [`Reference::response`].
    pub fn response_component(
        &mut self,
        name: impl Into<String>,
        response: impl Into<RefOr<ResponseSpec>>,
    ) -> &mut Self {
        let response = response.into();
        self.component_responses.insert(
            name.into(),
            ComponentFactory::new(move |_| response.clone()),
        );
        self
    }

    /// Register a reusable response under `components.responses.<name>` built with access to the
    /// shared [`SchemaRegistry`].
    pub fn response_component_with<R>(
        &mut self,
        name: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> R + Send + Sync + 'static,
    ) -> &mut Self
    where
        R: Into<RefOr<ResponseSpec>>,
    {
        self.component_responses.insert(
            name.into(),
            ComponentFactory::new(move |registry| build(registry).into()),
        );
        self
    }

    /// Register a reusable parameter under `components.parameters.<name>`.
    ///
    /// Operations and path items can reference it with [`Reference::parameter`].
    pub fn parameter_component(
        &mut self,
        name: impl Into<String>,
        parameter: impl Into<RefOr<ParameterSpec>>,
    ) -> &mut Self {
        let parameter = parameter.into();
        self.component_parameters.insert(
            name.into(),
            ComponentFactory::new(move |_| parameter.clone()),
        );
        self
    }

    /// Register a reusable parameter under `components.parameters.<name>` built with access to the
    /// shared [`SchemaRegistry`].
    pub fn parameter_component_with<P>(
        &mut self,
        name: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> P + Send + Sync + 'static,
    ) -> &mut Self
    where
        P: Into<RefOr<ParameterSpec>>,
    {
        self.component_parameters.insert(
            name.into(),
            ComponentFactory::new(move |registry| build(registry).into()),
        );
        self
    }

    /// Register a reusable example under `components.examples.<name>`.
    ///
    /// Parameters, headers, request bodies, and responses can reference it with
    /// [`ExampleSpec::component`], [`Reference::example`], or
    /// `example(name = "...", component = "<name>")` inside `#[openapi(...)]`.
    pub fn example_component(
        &mut self,
        name: impl Into<String>,
        example: impl Into<RefOr<ExampleSpec>>,
    ) -> &mut Self {
        self.component_examples.insert(name.into(), example.into());
        self
    }

    /// Register multiple reusable examples under `components.examples` from an iterator of
    /// `(name, example)` pairs.
    pub fn example_components<I, K, E>(&mut self, examples: I) -> &mut Self
    where
        I: IntoIterator<Item = (K, E)>,
        K: Into<String>,
        E: Into<RefOr<ExampleSpec>>,
    {
        for (name, example) in examples {
            self.component_examples.insert(name.into(), example.into());
        }
        self
    }

    /// Register a reusable request body under `components.requestBodies.<name>`.
    ///
    /// Operations can reference it with [`Reference::request_body`].
    pub fn request_body_component(
        &mut self,
        name: impl Into<String>,
        body: impl Into<RefOr<RequestBodySpec>>,
    ) -> &mut Self {
        let body = body.into();
        self.component_request_bodies
            .insert(name.into(), ComponentFactory::new(move |_| body.clone()));
        self
    }

    /// Register a reusable request body under `components.requestBodies.<name>` built with access
    /// to the shared [`SchemaRegistry`].
    pub fn request_body_component_with<B>(
        &mut self,
        name: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> B + Send + Sync + 'static,
    ) -> &mut Self
    where
        B: Into<RefOr<RequestBodySpec>>,
    {
        self.component_request_bodies.insert(
            name.into(),
            ComponentFactory::new(move |registry| build(registry).into()),
        );
        self
    }

    /// Register a reusable header under `components.headers.<name>`.
    ///
    /// Responses and encodings can reference it with [`Reference::header`].
    pub fn header_component(
        &mut self,
        name: impl Into<String>,
        header: impl Into<RefOr<HeaderSpec>>,
    ) -> &mut Self {
        let header = header.into();
        self.component_headers
            .insert(name.into(), ComponentFactory::new(move |_| header.clone()));
        self
    }

    /// Register a reusable header under `components.headers.<name>` built with access to the
    /// shared [`SchemaRegistry`].
    pub fn header_component_with<H>(
        &mut self,
        name: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> H + Send + Sync + 'static,
    ) -> &mut Self
    where
        H: Into<RefOr<HeaderSpec>>,
    {
        self.component_headers.insert(
            name.into(),
            ComponentFactory::new(move |registry| build(registry).into()),
        );
        self
    }

    /// Register a reusable link under `components.links.<name>`.
    ///
    /// Responses can reference it with [`Reference::link`].
    pub fn link_component(
        &mut self,
        name: impl Into<String>,
        link: impl Into<RefOr<LinkSpec>>,
    ) -> &mut Self {
        let link = link.into();
        self.component_links
            .insert(name.into(), ComponentFactory::new(move |_| link.clone()));
        self
    }

    /// Register a reusable link under `components.links.<name>` built with access to the shared
    /// [`SchemaRegistry`].
    pub fn link_component_with<L>(
        &mut self,
        name: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> L + Send + Sync + 'static,
    ) -> &mut Self
    where
        L: Into<RefOr<LinkSpec>>,
    {
        self.component_links.insert(
            name.into(),
            ComponentFactory::new(move |registry| build(registry).into()),
        );
        self
    }

    /// Register a reusable callback under `components.callbacks.<name>`.
    ///
    /// Operations can reference it with [`CallbackSpec::component`] or [`Reference::callback`].
    pub fn callback_component(
        &mut self,
        name: impl Into<String>,
        callback: impl Into<RefOr<CallbackSpec>>,
    ) -> &mut Self {
        let callback = callback.into();
        self.component_callbacks.insert(
            name.into(),
            ComponentFactory::new(move |_| callback.clone()),
        );
        self
    }

    /// Register a reusable callback under `components.callbacks.<name>` built with access to the
    /// shared [`SchemaRegistry`].
    pub fn callback_component_with<C>(
        &mut self,
        name: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> C + Send + Sync + 'static,
    ) -> &mut Self
    where
        C: Into<RefOr<CallbackSpec>>,
    {
        self.component_callbacks.insert(
            name.into(),
            ComponentFactory::new(move |registry| build(registry).into()),
        );
        self
    }

    /// Register a reusable path item under `components.pathItems.<name>` (OpenAPI 3.1.0).
    ///
    /// Webhooks, paths, or callbacks can reference it with [`PathItem::component`].
    pub fn path_item_component(
        &mut self,
        name: impl Into<String>,
        path_item: PathItem,
    ) -> &mut Self {
        self.component_path_items.insert(
            name.into(),
            ComponentFactory::new(move |_| path_item.clone()),
        );
        self
    }

    /// Register a reusable path item under `components.pathItems.<name>` (OpenAPI 3.1.0) built
    /// with access to the shared [`SchemaRegistry`].
    pub fn path_item_component_with(
        &mut self,
        name: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> PathItem + Send + Sync + 'static,
    ) -> &mut Self {
        self.component_path_items
            .insert(name.into(), ComponentFactory::new(build));
        self
    }
}

fn normalize_local_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "/" {
        "/".to_owned()
    } else if trimmed.starts_with('/') {
        trimmed.trim_end_matches('/').to_owned()
    } else {
        format!("/{}", trimmed.trim_end_matches('/'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_from(pairs: &[(&str, &str)]) -> Env {
        pairs.iter().copied().collect()
    }

    #[test]
    fn from_env_auto_enables_localize_from_app_locale_or_fallback_locale() {
        let empty = OpenApiConfig::from_env(&Env::default());
        assert!(!empty.localize);
        assert!(!empty.accept_language);

        let from_app_locale = OpenApiConfig::from_env(&env_from(&[("APP_LOCALE", "en")]));
        assert!(from_app_locale.localize);

        let from_fallback = OpenApiConfig::from_env(&env_from(&[("APP_FALLBACK_LOCALE", "en")]));
        assert!(from_fallback.localize);

        let explicitly_disabled = OpenApiConfig::from_env(&env_from(&[
            ("APP_LOCALE", "en"),
            ("OPENAPI_LOCALIZE", "false"),
        ]));
        assert!(!explicitly_disabled.localize);

        let explicitly_enabled = OpenApiConfig::from_env(&env_from(&[
            ("OPENAPI_LOCALIZE", "true"),
            ("OPENAPI_ACCEPT_LANGUAGE", "true"),
        ]));
        assert!(explicitly_enabled.localize);
        assert!(explicitly_enabled.accept_language);
    }
}
