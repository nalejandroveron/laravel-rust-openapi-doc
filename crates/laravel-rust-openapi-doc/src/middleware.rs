//! Self-documenting middleware and [`RequestGuard`] contracts
//! ([`OpenApiMiddleware`], [`MiddlewareDocContext`], [`MiddlewareDocEntry`]) plus built-in
//! descriptors for Laravel's standard middleware.

use std::any::{Any, TypeId, type_name};
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use indexmap::IndexMap;
use laravel::auth::RequestGuard;
use serde_json::{Value, json};

use crate::config::OpenApiConfig;
use crate::errors::{OpenApiErrorVariant, OpenApiErrors};
use crate::localization::LocalizeMiddleware;
use crate::schema::{OpenApiSchema, SchemaRegistry};
use crate::security::{
    AuthGuardChain, GuardInspector, SecurityRequirement, inspect_authenticate_via_any,
};
use crate::spec::{
    HeaderSpec, ParameterLocation, ParameterSpec, RefOr, ResponseSpec, SecuritySchemeSpec,
};

/// Context passed to [`OpenApiMiddleware::describe_openapi`] and instance-level documentation
/// hooks to declare the OpenAPI security schemes, security requirements, request parameters,
/// responses, error types, and response headers contributed by a middleware or
/// [`RequestGuard`].
pub struct MiddlewareDocContext<'a> {
    config: &'a OpenApiConfig,
    schemas: &'a mut SchemaRegistry,
    pub(crate) security_schemes: IndexMap<String, RefOr<SecuritySchemeSpec>>,
    pub(crate) security: Vec<SecurityRequirement>,
    pub(crate) adds_unauthorized_response: Option<bool>,
    pub(crate) parameters: Vec<RefOr<ParameterSpec>>,
    pub(crate) responses: IndexMap<String, RefOr<ResponseSpec>>,
    pub(crate) errors: Vec<OpenApiErrorVariant>,
    pub(crate) all_response_headers: IndexMap<String, RefOr<HeaderSpec>>,
    pub(crate) status_response_headers: Vec<(String, String, RefOr<HeaderSpec>)>,
}

impl<'a> MiddlewareDocContext<'a> {
    /// Create a fresh middleware documentation context for an operation.
    pub(crate) fn new(config: &'a OpenApiConfig, schemas: &'a mut SchemaRegistry) -> Self {
        Self {
            config,
            schemas,
            security_schemes: IndexMap::new(),
            security: Vec::new(),
            adds_unauthorized_response: None,
            parameters: Vec::new(),
            responses: IndexMap::new(),
            errors: Vec::new(),
            all_response_headers: IndexMap::new(),
            status_response_headers: Vec::new(),
        }
    }

    /// Read-only access to the application's [`OpenApiConfig`].
    pub fn config(&self) -> &OpenApiConfig {
        self.config
    }

    /// Mutable access to the shared [`SchemaRegistry`] for registering referenced
    /// [`OpenApiSchema`] types.
    pub fn schemas(&mut self) -> &mut SchemaRegistry {
        self.schemas
    }

    /// Declare a named OpenAPI security scheme (`components.securitySchemes.<name>`).
    ///
    /// Schemes declared here are emitted only when at least one documented route actually uses
    /// this middleware or guard (and are overridden by any same-named scheme configured on
    /// [`OpenApiConfig`]).
    pub fn security_scheme(
        &mut self,
        name: impl Into<String>,
        scheme: impl Into<RefOr<SecuritySchemeSpec>>,
    ) -> &mut Self {
        self.security_schemes.insert(name.into(), scheme.into());
        self
    }

    /// Declare an operation-level OpenAPI `security` requirement (e.g. `"BearerAuth"` or
    /// `"BearerAuth+RunnerId"`, or a [`SecurityRequirement`] built programmatically).
    ///
    /// Calling this multiple times adds OR alternatives.
    pub fn security(&mut self, requirement: impl Into<SecurityRequirement>) -> &mut Self {
        self.security.push(requirement.into());
        self
    }

    /// Explicitly control whether declaring security requirements on this middleware also adds a
    /// default `401 Unauthenticated` response (defaults to `true` whenever a non-anonymous
    /// security requirement is declared).
    pub fn unauthorized_response(&mut self, enabled: bool) -> &mut Self {
        self.adds_unauthorized_response = Some(enabled);
        self
    }

    /// Declare a request parameter (`header`, `query`, `cookie`, `path`, or
    /// [`Reference`](crate::Reference)).
    pub fn parameter(&mut self, parameter: impl Into<RefOr<ParameterSpec>>) -> &mut Self {
        self.parameters.push(parameter.into());
        self
    }

    /// Declare a typed HTTP header request parameter derived from `T: OpenApiSchema`.
    pub fn header_param<T: OpenApiSchema>(
        &mut self,
        name: impl Into<String>,
        description: impl Into<String>,
        required: bool,
    ) -> &mut Self {
        self.typed_param::<T>(ParameterLocation::Header, name, description, required)
    }

    /// Declare a typed query request parameter derived from `T: OpenApiSchema`.
    pub fn query_param<T: OpenApiSchema>(
        &mut self,
        name: impl Into<String>,
        description: impl Into<String>,
        required: bool,
    ) -> &mut Self {
        self.typed_param::<T>(ParameterLocation::Query, name, description, required)
    }

    /// Declare a typed HTTP cookie request parameter derived from `T: OpenApiSchema`.
    pub fn cookie_param<T: OpenApiSchema>(
        &mut self,
        name: impl Into<String>,
        description: impl Into<String>,
        required: bool,
    ) -> &mut Self {
        self.typed_param::<T>(ParameterLocation::Cookie, name, description, required)
    }

    fn typed_param<T: OpenApiSchema>(
        &mut self,
        location: ParameterLocation,
        name: impl Into<String>,
        description: impl Into<String>,
        required: bool,
    ) -> &mut Self {
        let schema = T::schema_ref(self.schemas);
        let mut param = ParameterSpec::new(name, location, schema).required(required);
        let description = description.into();
        if !description.is_empty() {
            param = param.description(description);
        }
        self.parameters.push(RefOr::Item(param));
        self
    }

    /// Declare an additional HTTP response (inline [`ResponseSpec`] or
    /// [`Reference`](crate::Reference)).
    pub fn response(
        &mut self,
        status: impl Into<String>,
        response: impl Into<RefOr<ResponseSpec>>,
    ) -> &mut Self {
        self.responses.insert(status.into(), response.into());
        self
    }

    /// Declare a typed JSON response derived from `T: OpenApiSchema`.
    pub fn json_response<T: OpenApiSchema>(
        &mut self,
        status: impl Into<String>,
        description: impl Into<String>,
    ) -> &mut Self {
        let schema = T::schema_ref(self.schemas);
        self.responses.insert(
            status.into(),
            RefOr::Item(ResponseSpec::json(description, schema)),
        );
        self
    }

    /// Declare all error variants produced by `E: OpenApiErrors`.
    pub fn errors<E: OpenApiErrors>(&mut self) -> &mut Self {
        self.errors.extend(E::openapi_errors());
        self
    }

    /// Append raw [`OpenApiErrorVariant`] descriptors.
    pub fn error_variants(
        &mut self,
        variants: impl IntoIterator<Item = OpenApiErrorVariant>,
    ) -> &mut Self {
        self.errors.extend(variants);
        self
    }

    /// Attach a cross-cutting response header to **every** inline response on the operation
    /// (including `2xx`, `401`, `429`, etc., without overriding explicit route/handler headers).
    pub fn all_response_header(
        &mut self,
        name: impl Into<String>,
        header: impl Into<RefOr<HeaderSpec>>,
    ) -> &mut Self {
        self.all_response_headers.insert(name.into(), header.into());
        self
    }

    /// Attach a response header to a specific HTTP status code on the operation (when that status
    /// is present as an inline response, without overriding explicit route/handler headers).
    pub fn response_header(
        &mut self,
        status: impl Into<String>,
        name: impl Into<String>,
        header: impl Into<RefOr<HeaderSpec>>,
    ) -> &mut Self {
        self.status_response_headers
            .push((status.into(), name.into(), header.into()));
        self
    }

    pub(crate) fn should_add_unauthorized_response(&self) -> bool {
        match self.adds_unauthorized_response {
            Some(explicit) => explicit,
            None => {
                !self.security.is_empty()
                    && !self.security.iter().all(SecurityRequirement::is_empty)
            }
        }
    }
}

/// Instance-specific OpenAPI documentation captured when a concrete middleware value is passed
/// directly to `.openapi().middleware(m)` / `OpenApiRoute::middleware(m)` /
/// `OpenApiResourceRoutes::middleware(m)`.
#[derive(Clone)]
pub struct MiddlewareInstanceDoc {
    pub(crate) kind: MiddlewareInstanceKind,
}

#[derive(Clone)]
pub(crate) enum MiddlewareInstanceKind {
    Describe(Arc<dyn Fn(&mut MiddlewareDocContext<'_>) + Send + Sync>),
    Suppress,
}

impl MiddlewareInstanceDoc {
    /// Create an instance-specific documentation hook that overrides
    /// [`OpenApiMiddleware::describe_openapi`] for this middleware instance.
    pub fn new(describe: impl Fn(&mut MiddlewareDocContext<'_>) + Send + Sync + 'static) -> Self {
        Self {
            kind: MiddlewareInstanceKind::Describe(Arc::new(describe)),
        }
    }

    /// Suppress all documentation for this middleware type on the route (used e.g. by
    /// `LimitBody::none()`, `LimitUploads::none()`, and `Timeout::none()`).
    pub fn suppress() -> Self {
        Self {
            kind: MiddlewareInstanceKind::Suppress,
        }
    }

    /// Whether this instance suppresses documentation for its middleware type.
    pub fn is_suppressed(&self) -> bool {
        matches!(self.kind, MiddlewareInstanceKind::Suppress)
    }

    pub(crate) fn apply(&self, ctx: &mut MiddlewareDocContext<'_>) {
        if let MiddlewareInstanceKind::Describe(describe) = &self.kind {
            describe(ctx);
        }
    }
}

impl fmt::Debug for MiddlewareInstanceDoc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            MiddlewareInstanceKind::Describe(_) => f.write_str("MiddlewareInstanceDoc::Describe"),
            MiddlewareInstanceKind::Suppress => f.write_str("MiddlewareInstanceDoc::Suppress"),
        }
    }
}

/// Self-documenting contract for custom Laravel middlewares (`Middleware` / `IntoMiddleware`) and
/// [`RequestGuard`] types.
///
/// Most middlewares and guards can use the [`#[openapi_middleware(...)]`](crate::openapi_middleware)
/// attribute macro directly on the struct definition. For dynamic documentation (such as reading
/// [`OpenApiConfig`] or inspecting instance fields), implement `OpenApiMiddleware` manually and
/// annotate the `impl` block with `#[openapi_middleware]` (or call
/// [`register_openapi_middleware!`](crate::register_openapi_middleware)).
pub trait OpenApiMiddleware: 'static {
    /// Declare the OpenAPI metadata contributed by this middleware or guard type.
    fn describe_openapi(ctx: &mut MiddlewareDocContext<'_>);

    /// Optionally capture instance-specific OpenAPI metadata when a concrete middleware value is
    /// passed directly to `.openapi().middleware(m)`, `OpenApiRoute::middleware(m)`, or
    /// `OpenApiResourceRoutes::middleware(m)`.
    ///
    /// Returning `None` (the default) falls back to [`Self::describe_openapi`].
    fn describe_instance(&self) -> Option<MiddlewareInstanceDoc> {
        None
    }
}

/// How a [`MiddlewareDocEntry`] matches middleware or guard names in `RouteInfo::middleware`.
#[derive(Debug, Clone, Copy)]
pub enum MiddlewareMatcher {
    /// Matches a concrete Rust type by `std::any::type_name::<T>()` (and when wrapped in
    /// `AuthenticateVia<T>`).
    ExactType {
        /// Returns `TypeId::of::<T>()`.
        type_id: fn() -> TypeId,
        /// Returns `std::any::type_name::<T>()`.
        type_name: fn() -> &'static str,
    },
    /// Matches a middleware whose short type name equals this string (exact or `::ShortName`).
    ShortName(&'static str),
    /// Matches a generic middleware whose type name starts with `Prefix<` or contains `::Prefix<`
    /// (e.g. `RequireFeature<...>`).
    GenericPrefix(&'static str),
    /// Matches via a custom predicate over the middleware type name string.
    Predicate(fn(&str) -> bool),
}

impl MiddlewareMatcher {
    /// Returns `true` when this matcher matches a middleware entry in `RouteInfo::middleware`.
    pub fn matches_middleware_name(&self, mw: &str) -> bool {
        match self {
            Self::ExactType { type_name, .. } => {
                let expected = type_name();
                mw == expected
                    || extract_authenticate_via_inner(mw).is_some_and(|inner| inner == expected)
            }
            Self::ShortName(short) => matches_short_name(mw, short),
            Self::GenericPrefix(prefix) => matches_generic_prefix(mw, prefix),
            Self::Predicate(predicate) => predicate(mw),
        }
    }

    /// Returns `true` when this matcher matches a guard type name from [`AuthGuardChain::guards`].
    pub fn matches_guard_name(&self, guard: &str) -> bool {
        match self {
            Self::ExactType { type_name, .. } => guard == type_name(),
            Self::ShortName(short) => matches_short_name(guard, short),
            Self::GenericPrefix(prefix) => matches_generic_prefix(guard, prefix),
            Self::Predicate(predicate) => predicate(guard),
        }
    }

    /// Returns `true` when this matcher is an [`ExactType`](Self::ExactType) matching `id`.
    pub fn matches_type_id(&self, id: TypeId) -> bool {
        matches!(self, Self::ExactType { type_id, .. } if type_id() == id)
    }
}

/// Compile-time `inventory` entry registering an [`OpenApiMiddleware`] descriptor and (when the
/// type implements [`RequestGuard`]) its automatic `AuthenticateVia<G>` guard-chain inspector.
pub struct MiddlewareDocEntry {
    /// Matcher identifying which middleware or guard names this entry applies to.
    pub matcher: MiddlewareMatcher,
    /// Type-level OpenAPI documentation callback.
    pub describe: fn(&mut MiddlewareDocContext<'_>),
    /// Optional instance-level inspector invoked when a concrete middleware value is passed to
    /// `.openapi().middleware(m)`.
    pub inspect_instance: Option<fn(&dyn Any) -> Option<MiddlewareInstanceDoc>>,
    /// Optional `AuthenticateVia<G>` guard-chain inspector.
    pub inspect_guard: Option<GuardInspector>,
}

impl fmt::Debug for MiddlewareDocEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MiddlewareDocEntry")
            .field("matcher", &self.matcher)
            .field("has_inspect_instance", &self.inspect_instance.is_some())
            .field("has_inspect_guard", &self.inspect_guard.is_some())
            .finish_non_exhaustive()
    }
}

impl MiddlewareDocEntry {
    /// Construct a [`MiddlewareDocEntry`] for a concrete [`OpenApiMiddleware`] type `T`.
    pub const fn for_type<T: OpenApiMiddleware>(inspect_guard: GuardInspector) -> Self {
        Self {
            matcher: MiddlewareMatcher::ExactType {
                type_id: TypeId::of::<T>,
                type_name: type_name::<T>,
            },
            describe: T::describe_openapi,
            inspect_instance: Some(inspect_middleware_instance::<T>),
            inspect_guard: Some(inspect_guard),
        }
    }

    /// Construct a [`MiddlewareDocEntry`] matching a middleware by short type name (exact or
    /// `::ShortName`).
    pub const fn for_short_name(
        short_name: &'static str,
        describe: fn(&mut MiddlewareDocContext<'_>),
    ) -> Self {
        Self {
            matcher: MiddlewareMatcher::ShortName(short_name),
            describe,
            inspect_instance: None,
            inspect_guard: None,
        }
    }

    /// Construct a [`MiddlewareDocEntry`] matching a generic middleware by prefix (e.g.
    /// `"RequireFeature"` matches `...::RequireFeature<F>`).
    pub const fn for_generic_prefix(
        prefix: &'static str,
        describe: fn(&mut MiddlewareDocContext<'_>),
    ) -> Self {
        Self {
            matcher: MiddlewareMatcher::GenericPrefix(prefix),
            describe,
            inspect_instance: None,
            inspect_guard: None,
        }
    }

    /// Construct a [`MiddlewareDocEntry`] matching middleware names with a custom predicate.
    pub const fn for_predicate(
        predicate: fn(&str) -> bool,
        describe: fn(&mut MiddlewareDocContext<'_>),
    ) -> Self {
        Self {
            matcher: MiddlewareMatcher::Predicate(predicate),
            describe,
            inspect_instance: None,
            inspect_guard: None,
        }
    }
}

inventory::collect!(MiddlewareDocEntry);

/// Downcast `&dyn Any` to `T` and invoke [`OpenApiMiddleware::describe_instance`].
#[doc(hidden)]
pub fn inspect_middleware_instance<T: OpenApiMiddleware>(
    middleware: &dyn Any,
) -> Option<MiddlewareInstanceDoc> {
    let instance = middleware.downcast_ref::<T>()?;
    instance.describe_instance()
}

/// Autoref probe used by `#[openapi_middleware]` and `register_openapi_middleware!` to register
/// `AuthenticateVia<G>` guard-chain inspectors automatically for [`RequestGuard`] types without
/// requiring `RequestGuard` on plain `Middleware` types.
#[doc(hidden)]
pub struct GuardInspectorProbe<T>(pub PhantomData<T>);

#[doc(hidden)]
pub trait InspectRequestGuard {
    fn inspect_guard(&self, middleware: &dyn Any) -> Option<AuthGuardChain>;
}

impl<G: RequestGuard> InspectRequestGuard for &GuardInspectorProbe<G> {
    fn inspect_guard(&self, middleware: &dyn Any) -> Option<AuthGuardChain> {
        inspect_authenticate_via_any::<G>(middleware)
    }
}

#[doc(hidden)]
pub trait FallbackRequestGuard {
    fn inspect_guard(&self, _middleware: &dyn Any) -> Option<AuthGuardChain> {
        None
    }
}

impl<T> FallbackRequestGuard for GuardInspectorProbe<T> {}

/// Register a type that manually implements [`OpenApiMiddleware`] in the compile-time `inventory`
/// registry (automatically registering its `AuthenticateVia<G>` guard inspector when it also
/// implements [`RequestGuard`]).
#[macro_export]
macro_rules! register_openapi_middleware {
    ($ty:ty) => {
        $crate::__private::inventory::submit! {
            $crate::middleware::MiddlewareDocEntry::for_type::<$ty>(|__mw| {
                #[allow(unused_imports)]
                use $crate::__private::{
                    FallbackRequestGuard as _, GuardInspectorProbe, InspectRequestGuard as _,
                };
                (&&GuardInspectorProbe::<$ty>(::core::marker::PhantomData)).inspect_guard(__mw)
            })
        }
    };
}

/// Attempt to inspect a middleware value against all `inventory`-registered [`RequestGuard`]s.
pub(crate) fn inspect_registered_guard(middleware: &dyn Any) -> Option<AuthGuardChain> {
    inventory::iter::<MiddlewareDocEntry>
        .into_iter()
        .filter_map(|entry| entry.inspect_guard)
        .find_map(|inspector| inspector(middleware))
}

/// Attempt to capture an instance-specific [`MiddlewareInstanceDoc`] for a concrete middleware
/// value `M` registered via `inventory`.
pub(crate) fn inspect_registered_middleware_instance(
    type_id: TypeId,
    middleware: &dyn Any,
) -> Option<MiddlewareInstanceDoc> {
    inventory::iter::<MiddlewareDocEntry>
        .into_iter()
        .find(|entry| entry.matcher.matches_type_id(type_id))
        .and_then(|entry| entry.inspect_instance)
        .and_then(|inspect| inspect(middleware))
}

/// Find all registered [`MiddlewareDocEntry`] descriptors matching `mw`.
pub(crate) fn find_entries_for_middleware(mw: &str) -> Vec<&'static MiddlewareDocEntry> {
    inventory::iter::<MiddlewareDocEntry>
        .into_iter()
        .filter(|entry| entry.matcher.matches_middleware_name(mw))
        .collect()
}

/// Find all registered [`MiddlewareDocEntry`] descriptors matching a guard name from
/// [`AuthGuardChain::guards`].
pub(crate) fn find_entries_for_guard(guard: &str) -> Vec<&'static MiddlewareDocEntry> {
    inventory::iter::<MiddlewareDocEntry>
        .into_iter()
        .filter(|entry| entry.matcher.matches_guard_name(guard))
        .collect()
}

/// Extract the inner guard type `G` from a middleware name of the form
/// `...::AuthenticateVia<G>` or `AuthenticateVia<G>`.
pub(crate) fn extract_authenticate_via_inner(mw: &str) -> Option<&str> {
    let trimmed = mw.trim();
    let rest = if let Some(after) = trimmed.strip_prefix("AuthenticateVia<") {
        after
    } else {
        let idx = trimmed.find("::AuthenticateVia<")?;
        if trimmed[..idx].contains('<') {
            return None;
        }
        &trimmed[idx + "::AuthenticateVia<".len()..]
    };
    rest.strip_suffix('>')
}

pub(crate) fn matches_short_name(mw: &str, short_name: &str) -> bool {
    let trimmed = mw.trim();
    trimmed == short_name
        || trimmed
            .strip_suffix(short_name)
            .is_some_and(|prefix| prefix.ends_with("::"))
}

pub(crate) fn matches_generic_prefix(mw: &str, short_name: &str) -> bool {
    let trimmed = mw.trim();
    let generic_prefix = format!("{short_name}<");
    trimmed.starts_with(&generic_prefix) || trimmed.contains(&format!("::{generic_prefix}"))
}

// ---------------------------------------------------------------------------
// Built-in Laravel & crate middleware descriptors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ThrottleLimit {
    pub(crate) max: u32,
    pub(crate) millis: u64,
}

impl ThrottleLimit {
    fn format_human(self) -> String {
        const SECOND: u64 = 1_000;
        const MINUTE: u64 = 60 * SECOND;
        const HOUR: u64 = 60 * MINUTE;
        const DAY: u64 = 24 * HOUR;

        let max = self.max;
        let millis = self.millis;
        if millis == SECOND {
            format!("{max} per second")
        } else if millis == MINUTE {
            format!("{max} per minute")
        } else if millis == HOUR {
            format!("{max} per hour")
        } else if millis == DAY {
            format!("{max} per day")
        } else if millis.is_multiple_of(DAY) {
            format!("{max} per {} days", millis / DAY)
        } else if millis.is_multiple_of(HOUR) {
            format!("{max} per {} hours", millis / HOUR)
        } else if millis.is_multiple_of(MINUTE) {
            format!("{max} per {} minutes", millis / MINUTE)
        } else if millis.is_multiple_of(SECOND) {
            format!("{max} per {} seconds", millis / SECOND)
        } else {
            format!("{max} per {millis}ms")
        }
    }
}

/// Parse `Throttle`'s `Debug` output (`Throttle { limits: [Limit { max: 60, millis: 60000 }], ... }`).
pub(crate) fn parse_throttle_debug(debug: &str) -> Vec<ThrottleLimit> {
    let mut out = Vec::new();
    let mut rest = debug;

    while let Some(pos) = rest.find("Limit {") {
        let after = &rest[pos + "Limit {".len()..];
        let Some(end) = after.find('}') else {
            break;
        };
        let body = &after[..end];
        if let (Some(max), Some(millis)) = (
            parse_debug_u32_field(body, "max:"),
            parse_debug_u64_field(body, "millis:"),
        ) {
            out.push(ThrottleLimit { max, millis });
        }
        rest = &after[end + 1..];
    }

    out
}

fn parse_debug_u32_field(input: &str, key: &str) -> Option<u32> {
    let pos = input.find(key)?;
    let digits: String = input[pos + key.len()..]
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

fn parse_debug_u64_field(input: &str, key: &str) -> Option<u64> {
    let pos = input.find(key)?;
    let digits: String = input[pos + key.len()..]
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

fn describe_throttle_with_limits(ctx: &mut MiddlewareDocContext<'_>, limits: &[ThrottleLimit]) {
    let mut retry_after = HeaderSpec::new(json!({ "type": "integer" }))
        .description("Seconds until the rate limit resets.");
    let mut limit_header = HeaderSpec::new(json!({ "type": "integer" }))
        .description("Maximum number of requests allowed in the current window.");

    if let Some(first) = limits.first() {
        let summary = limits
            .iter()
            .map(|limit| limit.format_human())
            .collect::<Vec<_>>()
            .join(", ");
        limit_header = limit_header
            .description(format!(
                "Maximum number of requests allowed in the current window ({summary})."
            ))
            .example(json!(first.max));
        let window_secs = first.millis / 1_000;
        if window_secs > 0 {
            retry_after = retry_after.example(json!(window_secs));
        }
    }

    ctx.response(
        "429",
        ResponseSpec::empty("Too Many Requests").header("Retry-After", retry_after),
    );
    ctx.all_response_header("X-RateLimit-Limit", limit_header);
    ctx.all_response_header(
        "X-RateLimit-Remaining",
        HeaderSpec::new(json!({ "type": "integer" }))
            .description("Number of requests remaining in the current window."),
    );
}

impl OpenApiMiddleware for laravel::http::middleware::Throttle {
    fn describe_openapi(ctx: &mut MiddlewareDocContext<'_>) {
        describe_throttle_with_limits(ctx, &[]);
    }

    fn describe_instance(&self) -> Option<MiddlewareInstanceDoc> {
        let limits = parse_throttle_debug(&format!("{self:?}"));
        if limits.is_empty() {
            return None;
        }
        Some(MiddlewareInstanceDoc::new(move |ctx| {
            describe_throttle_with_limits(ctx, &limits);
        }))
    }
}

register_openapi_middleware!(laravel::http::middleware::Throttle);

impl OpenApiMiddleware for laravel::auth::RequireVerifiedEmail {
    fn describe_openapi(ctx: &mut MiddlewareDocContext<'_>) {
        ctx.response("403", ResponseSpec::empty("Email address is not verified"));
    }
}

register_openapi_middleware!(laravel::auth::RequireVerifiedEmail);

fn describe_validate_signature(ctx: &mut MiddlewareDocContext<'_>) {
    ctx.parameter(
        ParameterSpec::query("signature", json!({ "type": "string" }))
            .description("HMAC signature verifying the URL.")
            .required(true),
    );
    ctx.parameter(
        ParameterSpec::query("expires", json!({ "type": "integer", "format": "int64" }))
            .description("Optional Unix timestamp when the signed URL expires."),
    );
    ctx.response("403", ResponseSpec::empty("Invalid or expired signature"));
}

impl OpenApiMiddleware for laravel::http::middleware::ValidateSignature {
    fn describe_openapi(ctx: &mut MiddlewareDocContext<'_>) {
        describe_validate_signature(ctx);
    }
}

register_openapi_middleware!(laravel::http::middleware::ValidateSignature);

impl OpenApiMiddleware for laravel::http::middleware::ValidateSignatureIgnoring {
    fn describe_openapi(ctx: &mut MiddlewareDocContext<'_>) {
        describe_validate_signature(ctx);
    }
}

register_openapi_middleware!(laravel::http::middleware::ValidateSignatureIgnoring);

impl OpenApiMiddleware for laravel::http::middleware::LimitBody {
    fn describe_openapi(ctx: &mut MiddlewareDocContext<'_>) {
        ctx.response("413", ResponseSpec::empty("Content Too Large"));
    }

    fn describe_instance(&self) -> Option<MiddlewareInstanceDoc> {
        (*self == Self::none()).then(MiddlewareInstanceDoc::suppress)
    }
}

register_openapi_middleware!(laravel::http::middleware::LimitBody);

impl OpenApiMiddleware for laravel::http::middleware::LimitUploads {
    fn describe_openapi(ctx: &mut MiddlewareDocContext<'_>) {
        ctx.response("413", ResponseSpec::empty("Content Too Large"));
    }

    fn describe_instance(&self) -> Option<MiddlewareInstanceDoc> {
        (*self == Self::none()).then(MiddlewareInstanceDoc::suppress)
    }
}

register_openapi_middleware!(laravel::http::middleware::LimitUploads);

impl OpenApiMiddleware for laravel::http::middleware::Timeout {
    fn describe_openapi(ctx: &mut MiddlewareDocContext<'_>) {
        ctx.response("503", ResponseSpec::empty("Service Unavailable"));
    }

    fn describe_instance(&self) -> Option<MiddlewareInstanceDoc> {
        (*self == Self::none()).then(MiddlewareInstanceDoc::suppress)
    }
}

register_openapi_middleware!(laravel::http::middleware::Timeout);

pub(crate) fn describe_localize(ctx: &mut MiddlewareDocContext<'_>) {
    let (default_locale, supported_locales) =
        crate::localization::effective_bcp47_locales(ctx.config());

    let mut accept_schema = serde_json::Map::new();
    accept_schema.insert("type".to_owned(), json!("string"));
    if let Some(default_tag) = &default_locale {
        accept_schema.insert("default".to_owned(), json!(default_tag));
    }
    if !supported_locales.is_empty() {
        accept_schema.insert("examples".to_owned(), json!(supported_locales));
    }

    ctx.parameter(
        ParameterSpec::header("Accept-Language", Value::Object(accept_schema))
            .description("Preferred response language."),
    );

    let mut content_lang_schema = serde_json::Map::new();
    content_lang_schema.insert("type".to_owned(), json!("string"));
    if !supported_locales.is_empty() {
        content_lang_schema.insert("enum".to_owned(), json!(supported_locales));
    }
    let content_lang_schema = Value::Object(content_lang_schema);

    ctx.all_response_header(
        "Content-Language",
        HeaderSpec::new(content_lang_schema).description("Language of the response payload."),
    );
}

impl OpenApiMiddleware for LocalizeMiddleware {
    fn describe_openapi(ctx: &mut MiddlewareDocContext<'_>) {
        describe_localize(ctx);
    }
}

register_openapi_middleware!(LocalizeMiddleware);

fn describe_require_feature(ctx: &mut MiddlewareDocContext<'_>) {
    ctx.response(
        "400",
        ResponseSpec::empty("Required feature is not active"),
    );
}

inventory::submit! {
    MiddlewareDocEntry::for_generic_prefix("RequireFeature", describe_require_feature)
}

pub(crate) fn describe_precognitive_requests(ctx: &mut MiddlewareDocContext<'_>) {
    ctx.parameter(
        ParameterSpec::header(
            "Precognition",
            json!({ "type": "string", "enum": ["true"] }),
        )
        .description(
            "Set to \"true\" to run live Precognition validation without executing the handler.",
        ),
    );
    ctx.parameter(
        ParameterSpec::header("Precognition-Validate-Only", json!({ "type": "string" }))
            .description(
                "Comma-separated list of field names to validate during a Precognition request.",
            ),
    );
    let precog_204 = ResponseSpec::empty("Precognition validation passed").header(
        "Precognition-Success",
        HeaderSpec::new(json!({ "type": "string", "enum": ["true"] }))
            .description("Indicates live Precognition validation succeeded."),
    );
    ctx.response("204", precog_204);
}

inventory::submit! {
    MiddlewareDocEntry::for_short_name(
        "HandlePrecognitiveRequests",
        describe_precognitive_requests,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_authenticate_via_inner_type() {
        assert_eq!(
            extract_authenticate_via_inner(
                "laravel_rust_http::auth::middleware::AuthenticateVia<my_app::ApiTokens>"
            ),
            Some("my_app::ApiTokens")
        );
        assert_eq!(
            extract_authenticate_via_inner(
                "laravel_http::auth::middleware::AuthenticateVia<my_app::DeviceTokens<my_app::User>>"
            ),
            Some("my_app::DeviceTokens<my_app::User>")
        );
        assert_eq!(
            extract_authenticate_via_inner("AuthenticateVia<my_app::ApiTokens>"),
            Some("my_app::ApiTokens")
        );
        assert_eq!(
            extract_authenticate_via_inner("my_app::Wrapper<laravel::AuthenticateVia<my_app::G>>"),
            None
        );
        assert_eq!(
            extract_authenticate_via_inner("laravel_http::auth::middleware::Authenticate"),
            None
        );
    }

    #[test]
    fn parses_throttle_debug_single_and_multiple_limits() {
        let single = parse_throttle_debug(
            "Throttle { limits: [Limit { max: 60, millis: 60000 }], bucket: None, key: Client }",
        );
        assert_eq!(
            single,
            vec![ThrottleLimit {
                max: 60,
                millis: 60_000
            }]
        );
        assert_eq!(single[0].format_human(), "60 per minute");

        let multi = parse_throttle_debug(
            "Throttle { limits: [Limit { max: 10, millis: 60000 }, Limit { max: 100, millis: 86400000 }], bucket: Some(\"exports\"), key: Global }",
        );
        assert_eq!(
            multi,
            vec![
                ThrottleLimit {
                    max: 10,
                    millis: 60_000
                },
                ThrottleLimit {
                    max: 100,
                    millis: 86_400_000
                },
            ]
        );
        assert_eq!(multi[1].format_human(), "100 per day");
    }

    #[test]
    fn throttle_instance_debug_matches_live_laravel_throttle() {
        use laravel::http::middleware::Throttle;
        use laravel::rate_limit::Limit;

        let t = Throttle::per_minute(60).and(Limit::per_hour(500));
        let parsed = parse_throttle_debug(&format!("{t:?}"));
        assert_eq!(
            parsed,
            vec![
                ThrottleLimit {
                    max: 60,
                    millis: 60_000
                },
                ThrottleLimit {
                    max: 500,
                    millis: 3_600_000
                },
            ]
        );
    }

    #[test]
    fn matchers_and_context_defaults_work_as_expected() {
        struct DummyMw;
        let exact = MiddlewareMatcher::ExactType {
            type_id: TypeId::of::<DummyMw>,
            type_name: type_name::<DummyMw>,
        };
        let full = type_name::<DummyMw>();
        assert!(exact.matches_middleware_name(full));
        assert!(exact.matches_middleware_name(&format!(
            "laravel_http::auth::middleware::AuthenticateVia<{full}>"
        )));
        assert!(exact.matches_guard_name(full));
        assert!(!exact.matches_guard_name(&format!(
            "laravel_http::auth::middleware::AuthenticateVia<{full}>"
        )));
        assert!(exact.matches_type_id(TypeId::of::<DummyMw>()));

        let generic = MiddlewareMatcher::GenericPrefix("RequireFeature");
        assert!(generic.matches_middleware_name(
            "laravel_rust_feature::feature::middleware::RequireFeature<my_app::beta>"
        ));
        assert!(!generic.matches_middleware_name("my_app::RequireFeatureFlag"));

        let pred = MiddlewareMatcher::Predicate(|mw| mw.ends_with("::Custom"));
        assert!(pred.matches_middleware_name("a::Custom"));
        assert!(!pred.matches_middleware_name("a::Other"));

        let cfg = OpenApiConfig::new();
        let mut schemas = SchemaRegistry::new();
        let mut ctx = MiddlewareDocContext::new(&cfg, &mut schemas);
        assert!(!ctx.should_add_unauthorized_response());
        ctx.security(SecurityRequirement::anonymous());
        assert!(!ctx.should_add_unauthorized_response());
        ctx.security("BearerAuth");
        assert!(ctx.should_add_unauthorized_response());
        ctx.unauthorized_response(false);
        assert!(!ctx.should_add_unauthorized_response());
    }
}
