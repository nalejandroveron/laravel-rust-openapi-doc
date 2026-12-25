//! Extension traits and wrappers for collecting OpenAPI routes directly on Laravel's [`Router`].
//!
//! ```no_run
//! use laravel::prelude::*;
//! use laravel_rust_openapi_doc::prelude::*;
//!
//! async fn health() -> &'static str { "ok" }
//!
//! pub fn routes(route: &mut Router) {
//!     route.openapi().tags(["System"]).group(|route| {
//!         route.get("/health", health).summary("Health check");
//!     });
//! }
//! ```

use std::any::{Any, TypeId, type_name};
use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use laravel::auth::{AuthenticateVia, RequestGuard};
use laravel::head::Head;
use laravel::http::{IntoMiddleware, Method};
use laravel::routing::{Handler, Route, RouteGroup, Router};
use serde_json::Value;

use crate::errors::{OpenApiErrorVariant, OpenApiErrors, ProblemJsonMiddleware};
use crate::handler::{OpenApiHandler, OperationDraft};
use crate::localization::LocalizeMiddleware;
use crate::middleware::{MiddlewareInstanceDoc, inspect_registered_middleware_instance};
use crate::schema::{OpenApiSchema, SchemaRegistry};
use crate::security::{
    AuthGuardChain, GuardInspector, SecurityRequirement, inspect_authenticate_via_ref,
};
use crate::spec::{
    CallbackSpec, EncodingSpec, ExampleSpec, ExternalDocumentation, HeaderSpec, LinkSpec,
    OperationSpec, ParameterLocation, ParameterSpec, RefOr, RequestBodySpec, ResponseSpec, Server,
    normalize_extension_key,
};

/// Tracks built-in Laravel limits explicitly disabled via `LimitBody::none()`,
/// `LimitUploads::none()`, or `Timeout::none()`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DisabledLimits {
    /// Whether `LimitBody::none()` is active on this route.
    pub body: bool,
    /// Whether `LimitUploads::none()` is active on this route.
    pub uploads: bool,
    /// Whether `Timeout::none()` is active on this route.
    pub timeout: bool,
}

impl DisabledLimits {
    /// Update limit-disable flags from a middleware value (closest limit to the route wins).
    pub(crate) fn record_middleware(&mut self, middleware: &dyn Any) {
        if let Some(limit) = middleware.downcast_ref::<laravel::http::middleware::LimitBody>() {
            self.body = *limit == laravel::http::middleware::LimitBody::none();
        } else if let Some(limit) =
            middleware.downcast_ref::<laravel::http::middleware::LimitUploads>()
        {
            self.uploads = *limit == laravel::http::middleware::LimitUploads::none();
        } else if let Some(timeout) =
            middleware.downcast_ref::<laravel::http::middleware::Timeout>()
        {
            self.timeout = *timeout == laravel::http::middleware::Timeout::none();
        }
    }
}

/// Recorded metadata for a single route registered inside `route.openapi().group(...)`.
pub struct RecordedRoute {
    /// Rust `TypeId` of the handler function.
    pub handler_type_id: TypeId,
    /// Fully qualified Rust type name of the handler (matches `RouteInfo::handler`).
    pub handler_name: &'static str,
    /// Optional explicit `RouteInfo::handler` string for non-function targets such as redirects
    /// (`"redirect 302 Found → /target"`).
    pub match_handler_name: Option<String>,
    /// HTTP methods registered for this route.
    pub methods: Vec<String>,
    /// URI relative to the `.openapi()` group (including any inner `.prefix(...)`).
    pub local_uri: String,
    /// Domain set inside the `.openapi()` group, if any.
    pub local_domain: Option<String>,
    /// Middleware type names added on/inside the `.openapi()` group or route.
    pub local_middleware: Vec<String>,
    /// Inspected `AuthenticateVia<G>` guard chains attached on/inside the `.openapi()` group or route.
    pub auth_chains: Vec<AuthGuardChain>,
    /// Instance-specific middleware documentation captured from `.openapi().middleware(m)` /
    /// `OpenApiRoute::middleware(m)`.
    pub(crate) middleware_instances: Vec<(String, MiddlewareInstanceDoc)>,
    /// Middleware type names whose documentation was suppressed by an instance (such as
    /// `LimitBody::none()`).
    pub(crate) suppressed_middleware: Vec<String>,
    /// Middleware type names excluded via `.without_middleware::<M>()` inside `.openapi()`.
    pub excluded_middleware: Vec<String>,
    /// Whether `.precognitive()` was enabled on this route or its enclosing `.openapi()` group.
    pub precognitive: bool,
    /// Built-in limits explicitly disabled via `::none()` on this route or group.
    pub disabled_limits: DisabledLimits,
    /// Function pointer that inspects the handler's signature into an [`OperationDraft`].
    pub describe: fn(&mut SchemaRegistry) -> OperationDraft,
    /// Explicit route-level overrides (take precedence over `#[openapi(...)]` and group defaults).
    pub overrides: RouteOverrides,
}

type ParameterBuilder = Box<dyn Fn(&mut SchemaRegistry) -> RefOr<ParameterSpec> + Send + Sync>;
pub(crate) type SharedParameterBuilder =
    Arc<dyn Fn(&mut SchemaRegistry) -> RefOr<ParameterSpec> + Send + Sync>;
type ResponseBuilder =
    Box<dyn Fn(&mut SchemaRegistry) -> (String, RefOr<ResponseSpec>) + Send + Sync>;
type ResponseHeaderBuilder =
    Box<dyn Fn(&mut SchemaRegistry) -> (String, String, RefOr<HeaderSpec>) + Send + Sync>;
type ResponseLinkBuilder =
    Box<dyn Fn(&mut SchemaRegistry) -> (String, String, RefOr<LinkSpec>) + Send + Sync>;
type CallbackBuilder =
    Box<dyn Fn(&mut SchemaRegistry) -> (String, RefOr<CallbackSpec>) + Send + Sync>;
type RequestBodyBuilder = Box<dyn Fn(&mut SchemaRegistry) -> RefOr<RequestBodySpec> + Send + Sync>;

/// Ordered example mutation preserving OpenAPI 3.1.0 `example` vs `examples` mutual exclusivity.
#[derive(Debug, Clone)]
pub(crate) enum ExampleMutation {
    Singular(Value),
    Named(String, RefOr<ExampleSpec>),
}

/// Route-level and group-level documentation overrides.
#[derive(Default)]
pub struct RouteOverrides {
    /// Explicit `operationId`.
    pub operation_id: Option<String>,
    /// Explicit summary.
    pub summary: Option<String>,
    /// Explicit description.
    pub description: Option<String>,
    /// Explicit operation `externalDocs`.
    pub external_docs: Option<ExternalDocumentation>,
    /// Group tags inherited by this route.
    pub group_tags: Vec<String>,
    /// Route-specific tags (if non-empty, merged or used alongside group tags).
    pub route_tags: Vec<String>,
    /// Whether marked deprecated.
    pub deprecated: Option<bool>,
    /// Group-level explicit security requirements (`Some(vec![])` marks the group public).
    pub group_security: Option<Vec<SecurityRequirement>>,
    /// Route-level explicit security requirements (`Some(vec![])` marks the route explicitly public).
    pub security: Option<Vec<SecurityRequirement>>,
    /// Explicit group-level server overrides inherited by this route.
    pub group_servers: Vec<Server>,
    /// Explicit route-level server overrides (takes precedence over group servers and `.domain(...)`).
    pub route_servers: Vec<Server>,
    /// Group-level parameters inherited by this route.
    pub group_parameters: Vec<SharedParameterBuilder>,
    /// Route-level parameters added or overridden via `.parameter(...)` / `.parameter_with(...)` /
    /// `.header_param(...)` / `.cookie_param(...)` / `.query_param(...)`.
    pub route_parameters: Vec<ParameterBuilder>,
    /// Explicit request body override set via `.request_body(...)` / `.request_body_with(...)`.
    pub request_body: Option<RequestBodyBuilder>,
    /// Explicit `requestBody.description` override merged onto inferred or explicit request bodies.
    pub request_body_description: Option<String>,
    /// Explicit `requestBody.required` override merged onto inferred or explicit request bodies.
    pub request_body_required: Option<bool>,
    /// Ordered `example` / `examples` overrides merged onto the request body's primary media type.
    pub(crate) request_body_examples: Vec<ExampleMutation>,
    /// Property encodings merged into `multipart/*` or `application/x-www-form-urlencoded`
    /// request bodies via `.encoding(...)` / `.encodings(...)`.
    pub encodings: Vec<(String, EncodingSpec)>,
    /// Extra or overridden responses added via `.response(...)` / `.response_with(...)` /
    /// `.json_response(...)` / `.media_response(...)`.
    pub responses: Vec<ResponseBuilder>,
    /// Group-level error types added via `.errors::<E>()`.
    pub group_errors: Vec<fn() -> Vec<OpenApiErrorVariant>>,
    /// Route-level error types added via `.errors::<E>()`.
    pub route_errors: Vec<fn() -> Vec<OpenApiErrorVariant>>,
    /// Extra or overridden response headers added via `.response_header(...)` /
    /// `.response_header_with(...)`.
    pub response_headers: Vec<ResponseHeaderBuilder>,
    /// Extra or overridden response links added via `.response_link(...)` /
    /// `.response_link_with(...)`.
    pub response_links: Vec<ResponseLinkBuilder>,
    /// Ordered `example` / `examples` overrides merged onto response media types by status code.
    pub(crate) response_examples: Vec<(String, ExampleMutation)>,
    /// Callbacks added via `.callback(...)`, `.callback_with(...)`, or `.json_callback(...)`.
    pub callbacks: Vec<CallbackBuilder>,
    /// Group-level specification extensions (`x-*`) inherited by this route.
    pub group_extensions: Vec<(String, Value)>,
    /// Route-level specification extensions (`x-*`) overriding group and handler extensions.
    pub route_extensions: Vec<(String, Value)>,
}

/// Thread-safe per-application collector of OpenAPI-documented routes.
#[derive(Default)]
pub struct OpenApiCollector {
    routes: Mutex<Vec<RecordedRoute>>,
    guard_inspectors: Vec<GuardInspector>,
}

impl OpenApiCollector {
    /// Create a new empty collector.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a new collector preloaded with guard inspectors from [`OpenApiConfig`](crate::OpenApiConfig).
    pub(crate) fn with_guard_inspectors(guard_inspectors: Vec<GuardInspector>) -> Self {
        Self {
            routes: Mutex::new(Vec::new()),
            guard_inspectors,
        }
    }

    /// Attempt to inspect a middleware value for `AuthenticateVia<G>` chain metadata.
    pub(crate) fn inspect_middleware(&self, middleware: &dyn Any) -> Option<AuthGuardChain> {
        self.guard_inspectors
            .iter()
            .find_map(|inspector| inspector(middleware))
            .or_else(|| crate::middleware::inspect_registered_guard(middleware))
    }

    /// Push a recorded route and return its index for chained route-level overrides.
    pub(crate) fn push(&self, record: RecordedRoute) -> usize {
        let mut guard = self.routes.lock().expect("openapi collector poisoned");
        let idx = guard.len();
        guard.push(record);
        idx
    }

    /// Mutate the overrides of a previously recorded route.
    pub(crate) fn mutate_overrides(&self, index: usize, f: impl FnOnce(&mut RouteOverrides)) {
        let mut guard = self.routes.lock().expect("openapi collector poisoned");
        if let Some(entry) = guard.get_mut(index) {
            f(&mut entry.overrides);
        }
    }

    /// Record an additional middleware type name on a previously recorded route.
    pub(crate) fn push_route_middleware(
        &self,
        index: usize,
        middleware_name: String,
        auth_chain: Option<AuthGuardChain>,
        instance_doc: Option<MiddlewareInstanceDoc>,
        middleware_any: &dyn Any,
    ) {
        let mut guard = self.routes.lock().expect("openapi collector poisoned");
        if let Some(entry) = guard.get_mut(index) {
            record_middleware_instance_state(
                &mut entry.middleware_instances,
                &mut entry.suppressed_middleware,
                &middleware_name,
                instance_doc,
            );
            entry.local_middleware.push(middleware_name);
            entry.disabled_limits.record_middleware(middleware_any);
            if let Some(chain) = auth_chain {
                entry.auth_chains.push(chain);
            }
        }
    }

    /// Mark a previously recorded route as supporting Precognition.
    pub(crate) fn set_route_precognitive(&self, index: usize) {
        let mut guard = self.routes.lock().expect("openapi collector poisoned");
        if let Some(entry) = guard.get_mut(index) {
            entry.precognitive = true;
        }
    }

    /// Record an excluded middleware type name on a previously recorded route.
    pub(crate) fn push_route_excluded_middleware(&self, index: usize, middleware_name: String) {
        let mut guard = self.routes.lock().expect("openapi collector poisoned");
        if let Some(entry) = guard.get_mut(index) {
            entry.excluded_middleware.push(middleware_name);
        }
    }

    /// Access all recorded routes under a lock.
    pub(crate) fn with_routes<R>(&self, f: impl FnOnce(&[RecordedRoute]) -> R) -> R {
        let guard = self.routes.lock().expect("openapi collector poisoned");
        f(&guard)
    }

    /// Number of recorded routes.
    pub fn len(&self) -> usize {
        self.routes
            .lock()
            .expect("openapi collector poisoned")
            .len()
    }

    /// Whether no routes have been recorded yet.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

thread_local! {
    static ACTIVE_COLLECTOR: RefCell<Option<Arc<OpenApiCollector>>> = const { RefCell::new(None) };
}

/// Bind a collector to the current thread for the duration of `routing.collect()`.
pub(crate) fn set_active_collector(collector: Arc<OpenApiCollector>) {
    ACTIVE_COLLECTOR.with(|cell| {
        *cell.borrow_mut() = Some(collector);
    });
}

/// Read the active thread-local collector, creating a detached one if none is bound.
fn active_collector() -> Arc<OpenApiCollector> {
    ACTIVE_COLLECTOR.with(|cell| {
        if let Some(existing) = cell.borrow().as_ref() {
            Arc::clone(existing)
        } else {
            let fresh = Arc::new(OpenApiCollector::new());
            *cell.borrow_mut() = Some(Arc::clone(&fresh));
            fresh
        }
    })
}

#[derive(Clone, Default)]
pub(crate) struct GroupMeta {
    pub(crate) prefix: String,
    pub(crate) domain: Option<String>,
    pub(crate) middleware: Vec<String>,
    pub(crate) auth_chains: Vec<AuthGuardChain>,
    pub(crate) middleware_instances: Vec<(String, MiddlewareInstanceDoc)>,
    pub(crate) suppressed_middleware: Vec<String>,
    pub(crate) excluded_middleware: Vec<String>,
    pub(crate) precognitive: bool,
    pub(crate) disabled_limits: DisabledLimits,
    pub(crate) tags: Vec<String>,
    pub(crate) security: Option<Vec<SecurityRequirement>>,
    pub(crate) deprecated: Option<bool>,
    pub(crate) servers: Vec<Server>,
    pub(crate) servers_inherited: bool,
    pub(crate) parameters: Vec<SharedParameterBuilder>,
    pub(crate) errors: Vec<fn() -> Vec<OpenApiErrorVariant>>,
    pub(crate) extensions: Vec<(String, Value)>,
}

/// Extension trait adding `.openapi()` and docs route mount helpers to Laravel's [`Router`].
pub trait OpenApiRouterExt {
    /// Start an OpenAPI-documented route group on this router.
    ///
    /// Automatically attaches [`ProblemJsonMiddleware`] so errors returned by routes in this group
    /// render as RFC 9457 `application/problem+json` (use
    /// `.without_middleware::<ProblemJsonMiddleware>()` to opt out).
    fn openapi(&mut self) -> OpenApiGroup<'_>;

    /// Mount the OpenAPI JSON schema endpoint (`GET <path>`) directly on this router (inheriting
    /// any enclosing `.prefix(...)` or `.middleware(...)`).
    fn openapi_schema(&mut self, path: &str) -> &mut Route;

    /// Mount the Scalar API Reference UI (`GET <path>`) directly on this router (inheriting any
    /// enclosing `.prefix(...)` or `.middleware(...)`).
    fn openapi_scalar(&mut self, path: &str) -> &mut Route;

    /// Mount Swagger UI (`GET <path>`) directly on this router (inheriting any enclosing
    /// `.prefix(...)` or `.middleware(...)`).
    fn openapi_swagger(&mut self, path: &str) -> &mut Route;
}

impl OpenApiRouterExt for Router {
    fn openapi(&mut self) -> OpenApiGroup<'_> {
        OpenApiGroup {
            target: GroupTarget::RouteGroup(Box::new(self.middleware(ProblemJsonMiddleware))),
            meta: GroupMeta::default(),
            collector: active_collector(),
        }
    }

    fn openapi_schema(&mut self, path: &str) -> &mut Route {
        self.get(path, crate::docs::serve_schema)
    }

    fn openapi_scalar(&mut self, path: &str) -> &mut Route {
        self.get(path, crate::docs::serve_scalar)
    }

    fn openapi_swagger(&mut self, path: &str) -> &mut Route {
        self.get(path, crate::docs::serve_swagger)
    }
}

/// Extension trait adding `.openapi()` to Laravel's [`RouteGroup`].
///
/// Allows writing:
/// ```no_run
/// # use laravel::prelude::*;
/// # use laravel_rust_openapi_doc::prelude::*;
/// # async fn show() -> &'static str { "ok" }
/// # fn routes(route: &mut Router) {
/// route
///     .prefix("/projects")
///     .openapi()
///     .tags(["Projects"])
///     .group(|route| {
///         route.get("/me", show);
///     });
/// # }
/// ```
pub trait OpenApiRouteGroupExt<'a> {
    /// Upgrade this [`RouteGroup`] into an OpenAPI-documented [`OpenApiGroup`].
    ///
    /// Automatically attaches [`ProblemJsonMiddleware`] so errors returned by routes in this group
    /// render as RFC 9457 `application/problem+json` (use
    /// `.without_middleware::<ProblemJsonMiddleware>()` to opt out).
    fn openapi(self) -> OpenApiGroup<'a>;
}

impl<'a> OpenApiRouteGroupExt<'a> for RouteGroup<'a> {
    fn openapi(self) -> OpenApiGroup<'a> {
        OpenApiGroup {
            target: GroupTarget::RouteGroup(Box::new(self.middleware(ProblemJsonMiddleware))),
            meta: GroupMeta::default(),
            collector: active_collector(),
        }
    }
}

enum GroupTarget<'a> {
    Router(&'a mut Router),
    RouteGroup(Box<RouteGroup<'a>>),
}

/// A route group builder that collects OpenAPI metadata while delegating to Laravel's [`Router`].
#[must_use = "an OpenAPI route group does nothing until `.group(..)` is called"]
pub struct OpenApiGroup<'a> {
    target: GroupTarget<'a>,
    meta: GroupMeta,
    collector: Arc<OpenApiCollector>,
}

impl<'a> OpenApiGroup<'a> {
    fn map_group(self, f: impl FnOnce(RouteGroup<'a>) -> RouteGroup<'a>) -> Self {
        let target = match self.target {
            GroupTarget::Router(router) => GroupTarget::RouteGroup(Box::new(f(router.prefix("")))),
            GroupTarget::RouteGroup(group) => GroupTarget::RouteGroup(Box::new(f(*group))),
        };
        Self {
            target,
            meta: self.meta,
            collector: self.collector,
        }
    }

    /// Prefix the URIs of the group's routes.
    pub fn prefix(mut self, prefix: &str) -> Self {
        self.meta.prefix = join_uri(&self.meta.prefix, prefix);
        let target = match self.target {
            GroupTarget::Router(router) => GroupTarget::RouteGroup(Box::new(router.prefix(prefix))),
            GroupTarget::RouteGroup(group) => {
                GroupTarget::RouteGroup(Box::new(group.prefix(prefix)))
            }
        };
        Self {
            target,
            meta: self.meta,
            collector: self.collector,
        }
    }

    /// Set the group's host pattern.
    pub fn domain(mut self, domain: &str) -> Self {
        self.meta.domain = Some(domain.to_owned());
        if self.meta.servers_inherited {
            self.meta.servers.clear();
            self.meta.servers_inherited = false;
        }
        let target = match self.target {
            GroupTarget::Router(router) => GroupTarget::RouteGroup(Box::new(router.domain(domain))),
            GroupTarget::RouteGroup(group) => {
                GroupTarget::RouteGroup(Box::new(group.domain(domain)))
            }
        };
        Self {
            target,
            meta: self.meta,
            collector: self.collector,
        }
    }

    /// Add middleware to the group's routes (and record it for OpenAPI security matching).
    ///
    /// When `middleware` is a [`laravel::auth::AuthenticateVia`] whose primary guard was registered
    /// via [`OpenApiConfig::guard_security`](crate::OpenApiConfig::guard_security),
    /// [`OpenApiConfig::security_for_guard`](crate::OpenApiConfig::security_for_guard), or
    /// [`OpenApiConfig::register_guard`](crate::OpenApiConfig::register_guard), any chained
    /// `.or::<G2>()`, `.or_session()`, and `.optional()` modifiers are captured automatically.
    /// To capture an unregistered guard chain without registering it in config, use
    /// [`Self::authenticate`].
    pub fn middleware<M: IntoMiddleware + 'static>(mut self, middleware: M) -> Self {
        let mw_name = type_name::<M>().to_owned();
        if let Some(chain) = self.collector.inspect_middleware(&middleware) {
            self.meta.auth_chains.push(chain);
        }
        let instance_doc = inspect_registered_middleware_instance(TypeId::of::<M>(), &middleware);
        record_middleware_instance_state(
            &mut self.meta.middleware_instances,
            &mut self.meta.suppressed_middleware,
            &mw_name,
            instance_doc,
        );
        self.meta.disabled_limits.record_middleware(&middleware);
        self.meta.middleware.push(mw_name);
        let target = match self.target {
            GroupTarget::Router(router) => {
                GroupTarget::RouteGroup(Box::new(router.middleware(middleware)))
            }
            GroupTarget::RouteGroup(group) => {
                GroupTarget::RouteGroup(Box::new(group.middleware(middleware)))
            }
        };
        Self {
            target,
            meta: self.meta,
            collector: self.collector,
        }
    }

    /// Attach a [`laravel::auth::AuthenticateVia`] guard chain to the group's routes, always
    /// capturing `.or::<G2>()`, `.or_session()`, and `.optional()` modifiers even if `G` was not
    /// explicitly registered on [`OpenApiConfig`](crate::OpenApiConfig).
    pub fn authenticate<G: RequestGuard>(mut self, auth: AuthenticateVia<G>) -> Self {
        if let Some(chain) = inspect_authenticate_via_ref(&auth) {
            self.meta.auth_chains.push(chain);
        }
        self.meta
            .middleware
            .push(type_name::<AuthenticateVia<G>>().to_owned());
        let target = match self.target {
            GroupTarget::Router(router) => {
                GroupTarget::RouteGroup(Box::new(router.middleware(auth)))
            }
            GroupTarget::RouteGroup(group) => {
                GroupTarget::RouteGroup(Box::new(group.middleware(auth)))
            }
        };
        Self {
            target,
            meta: self.meta,
            collector: self.collector,
        }
    }

    /// Opt the group's routes out of middleware `M`.
    pub fn without_middleware<M: 'static>(mut self) -> Self {
        self.meta
            .excluded_middleware
            .push(type_name::<M>().to_owned());
        let target = match self.target {
            GroupTarget::Router(router) => {
                GroupTarget::RouteGroup(Box::new(router.without_middleware::<M>()))
            }
            GroupTarget::RouteGroup(group) => {
                GroupTarget::RouteGroup(Box::new(group.without_middleware::<M>()))
            }
        };
        Self {
            target,
            meta: self.meta,
            collector: self.collector,
        }
    }

    /// Enable Precognition for all routes in this group.
    pub fn precognitive(mut self) -> Self {
        self.meta.precognitive = true;
        self.map_group(RouteGroup::precognitive)
    }

    /// Attach [`LocalizeMiddleware`] to all routes in this group so requests negotiate
    /// `Accept-Language` via `Request::preferred_locale()`, call `laravel::lang::set_locale`,
    /// emit `Content-Language` + `Vary: Accept-Language`, and automatically document the
    /// `Accept-Language` request header and `Content-Language` response header.
    pub fn localized(self) -> Self {
        self.middleware(LocalizeMiddleware)
    }

    /// Scope nested model bindings for all routes in this group.
    pub fn scope_bindings(self) -> Self {
        self.map_group(RouteGroup::scope_bindings)
    }

    /// Disable scoped model bindings for all routes in this group.
    pub fn without_scoped_bindings(self) -> Self {
        self.map_group(RouteGroup::without_scoped_bindings)
    }

    /// Add head metadata to all routes in this group.
    pub fn with_head(self, head: Head) -> Self {
        self.map_group(|g| g.with_head(head))
    }

    /// Add a single OpenAPI tag to every operation in this group.
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.meta.tags.push(tag.into());
        self
    }

    /// Add OpenAPI tags to every operation in this group.
    pub fn tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.meta.tags.extend(tags.into_iter().map(Into::into));
        self
    }

    /// Attach an OpenAPI security requirement to every operation in this group.
    pub fn security(mut self, requirement: impl Into<SecurityRequirement>) -> Self {
        self.meta
            .security
            .get_or_insert_with(Vec::new)
            .push(requirement.into());
        self
    }

    /// Mark every operation in this group as explicitly public (`security: []`).
    pub fn public(mut self) -> Self {
        self.meta.security = Some(Vec::new());
        self
    }

    /// Mark every operation in this group as deprecated.
    pub fn deprecated(mut self) -> Self {
        self.meta.deprecated = Some(true);
        self
    }

    /// Attach an alternative OpenAPI server to every operation in this group.
    ///
    /// Overrides top-level servers and any auto-inferred `.domain(...)` server. Call multiple
    /// times to attach multiple servers to the group.
    pub fn server(mut self, server: Server) -> Self {
        if self.meta.servers_inherited {
            self.meta.servers.clear();
            self.meta.servers_inherited = false;
        }
        self.meta.servers.push(server);
        self
    }

    /// Attach multiple alternative OpenAPI servers to every operation in this group.
    pub fn servers<I>(mut self, servers: I) -> Self
    where
        I: IntoIterator<Item = Server>,
    {
        if self.meta.servers_inherited {
            self.meta.servers.clear();
            self.meta.servers_inherited = false;
        }
        self.meta.servers.extend(servers);
        self
    }

    /// Attach an OpenAPI parameter (header, cookie, query, path, or [`Reference`](crate::Reference))
    /// to every operation in this group.
    pub fn parameter(self, parameter: impl Into<RefOr<ParameterSpec>>) -> Self {
        let parameter = parameter.into();
        self.parameter_with(move |_| parameter.clone())
    }

    /// Attach multiple OpenAPI parameters to every operation in this group.
    pub fn parameters<I, P>(mut self, parameters: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<RefOr<ParameterSpec>>,
    {
        for parameter in parameters {
            self = self.parameter(parameter);
        }
        self
    }

    /// Attach a schema-aware OpenAPI parameter to every operation in this group.
    pub fn parameter_with<P>(
        mut self,
        build: impl Fn(&mut SchemaRegistry) -> P + Send + Sync + 'static,
    ) -> Self
    where
        P: Into<RefOr<ParameterSpec>>,
    {
        self.meta
            .parameters
            .push(Arc::new(move |registry| build(registry).into()));
        self
    }

    /// Document all error variants declared by `E: OpenApiErrors` on every operation in this group.
    pub fn errors<E: OpenApiErrors>(mut self) -> Self {
        self.meta.errors.push(E::openapi_errors);
        self
    }

    /// Attach an OpenAPI specification extension (`x-*` field) to every operation in this group.
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.meta
            .extensions
            .push((normalize_extension_key(key), value));
        self
    }

    /// Attach multiple OpenAPI specification extensions (`x-*` fields) to every operation in this
    /// group.
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.meta
                .extensions
                .push((normalize_extension_key(key), value));
        }
        self
    }

    /// Register the group's routes with an [`OpenApiRouter`].
    pub fn group(self, define_routes: impl FnOnce(&mut OpenApiRouter<'_>)) {
        let meta = self.meta;
        let collector = self.collector;
        match self.target {
            GroupTarget::Router(router) => {
                router.group(|inner| {
                    let mut api = OpenApiRouter {
                        router: inner,
                        meta,
                        collector,
                    };
                    define_routes(&mut api);
                });
            }
            GroupTarget::RouteGroup(group) => {
                group.group(|inner| {
                    let mut api = OpenApiRouter {
                        router: inner,
                        meta,
                        collector,
                    };
                    define_routes(&mut api);
                });
            }
        }
    }
}

/// Router inside `route.openapi().group(|route| ...)` that mirrors Laravel's [`Router`] while
/// capturing compile-time handler contracts.
pub struct OpenApiRouter<'a> {
    router: &'a mut Router,
    meta: GroupMeta,
    collector: Arc<OpenApiCollector>,
}

impl OpenApiRouter<'_> {
    /// Access the underlying native [`Router`] for routes that should not be documented.
    pub fn router(&mut self) -> &mut Router {
        self.router
    }

    /// Mount the OpenAPI JSON schema endpoint (`GET <path>`) directly inside this OpenAPI group.
    pub fn openapi_schema(&mut self, path: &str) -> &mut Route {
        self.router.openapi_schema(path)
    }

    /// Mount the Scalar API Reference UI (`GET <path>`) directly inside this OpenAPI group.
    pub fn openapi_scalar(&mut self, path: &str) -> &mut Route {
        self.router.openapi_scalar(path)
    }

    /// Mount Swagger UI (`GET <path>`) directly inside this OpenAPI group.
    pub fn openapi_swagger(&mut self, path: &str) -> &mut Route {
        self.router.openapi_swagger(path)
    }

    /// Register a documented temporary redirect (`302 Found`) from `from` to `to`.
    #[track_caller]
    pub fn redirect(&mut self, from: &str, to: &str) -> OpenApiRoute<'_> {
        self.record_redirect(from, to, laravel::http::StatusCode::FOUND)
    }

    /// Register a documented permanent redirect (`301 Moved Permanently`) from `from` to `to`.
    #[track_caller]
    pub fn permanent_redirect(&mut self, from: &str, to: &str) -> OpenApiRoute<'_> {
        self.record_redirect(from, to, laravel::http::StatusCode::MOVED_PERMANENTLY)
    }

    #[track_caller]
    fn record_redirect(
        &mut self,
        from: &str,
        to: &str,
        status: laravel::http::StatusCode,
    ) -> OpenApiRoute<'_> {
        fn empty_redirect_draft(_: &mut SchemaRegistry) -> OperationDraft {
            OperationDraft::default()
        }

        let local_uri = join_uri(&self.meta.prefix, from);
        let status_code = status.as_u16().to_string();
        let description = if status == laravel::http::StatusCode::MOVED_PERMANENTLY {
            format!("Permanent redirect to `{to}`")
        } else {
            format!("Redirect to `{to}`")
        };

        let response = ResponseSpec::empty(description).header(
            "Location",
            HeaderSpec::new(serde_json::json!({ "type": "string", "format": "uri-reference" }))
                .description(format!("Redirect target (`{to}`).")),
        );

        let record = RecordedRoute {
            handler_type_id: TypeId::of::<()>(),
            handler_name: "",
            match_handler_name: Some(format!("redirect {status} → {to}")),
            methods: vec!["get".to_owned()],
            local_uri,
            local_domain: self.meta.domain.clone(),
            local_middleware: self.meta.middleware.clone(),
            auth_chains: self.meta.auth_chains.clone(),
            middleware_instances: self.meta.middleware_instances.clone(),
            suppressed_middleware: self.meta.suppressed_middleware.clone(),
            excluded_middleware: self.meta.excluded_middleware.clone(),
            precognitive: self.meta.precognitive,
            disabled_limits: self.meta.disabled_limits,
            describe: empty_redirect_draft,
            overrides: RouteOverrides {
                group_tags: self.meta.tags.clone(),
                deprecated: self.meta.deprecated,
                group_security: self.meta.security.clone(),
                group_servers: self.meta.servers.clone(),
                group_parameters: self.meta.parameters.clone(),
                group_errors: self.meta.errors.clone(),
                group_extensions: self.meta.extensions.clone(),
                responses: vec![Box::new(move |_| {
                    (status_code.clone(), RefOr::Item(response.clone()))
                })],
                ..RouteOverrides::default()
            },
        };

        let record_index = self.collector.push(record);
        let route = if status == laravel::http::StatusCode::MOVED_PERMANENTLY {
            self.router.permanent_redirect(from, to)
        } else {
            self.router.redirect(from, to)
        };

        OpenApiRoute {
            route,
            collector: Arc::clone(&self.collector),
            record_index,
        }
    }

    /// Start a nested OpenAPI group inheriting the enclosing group's metadata.
    pub fn openapi(&mut self) -> OpenApiGroup<'_> {
        let mut meta = self.meta.clone();
        meta.servers_inherited = !meta.servers.is_empty();
        OpenApiGroup {
            target: GroupTarget::Router(self.router),
            meta,
            collector: Arc::clone(&self.collector),
        }
    }

    /// Start a nested prefixed group.
    pub fn prefix(&mut self, prefix: &str) -> OpenApiGroup<'_> {
        self.openapi().prefix(prefix)
    }

    /// Start a nested domain group.
    pub fn domain(&mut self, domain: &str) -> OpenApiGroup<'_> {
        self.openapi().domain(domain)
    }

    /// Start a nested middleware group.
    pub fn middleware<M: IntoMiddleware + 'static>(&mut self, middleware: M) -> OpenApiGroup<'_> {
        self.openapi().middleware(middleware)
    }

    /// Start a nested group protected by an [`AuthenticateVia`] guard chain (`.or()`,
    /// `.or_session()`, `.optional()`).
    pub fn authenticate<G: RequestGuard>(&mut self, auth: AuthenticateVia<G>) -> OpenApiGroup<'_> {
        self.openapi().authenticate(auth)
    }

    /// Start a nested group opting out of middleware `M`.
    pub fn without_middleware<M: 'static>(&mut self) -> OpenApiGroup<'_> {
        self.openapi().without_middleware::<M>()
    }

    /// Start a nested group with Precognition enabled.
    pub fn precognitive(&mut self) -> OpenApiGroup<'_> {
        self.openapi().precognitive()
    }

    /// Start a nested localized group (attaching [`LocalizeMiddleware`]).
    pub fn localized(&mut self) -> OpenApiGroup<'_> {
        self.openapi().localized()
    }

    /// Start a nested group with scoped bindings enabled.
    pub fn scope_bindings(&mut self) -> OpenApiGroup<'_> {
        self.openapi().scope_bindings()
    }

    /// Start a nested group with scoped bindings disabled.
    pub fn without_scoped_bindings(&mut self) -> OpenApiGroup<'_> {
        self.openapi().without_scoped_bindings()
    }

    /// Start a nested group with an OpenAPI tag.
    pub fn tag(&mut self, tag: impl Into<String>) -> OpenApiGroup<'_> {
        self.openapi().tag(tag)
    }

    /// Start a nested group with OpenAPI tags.
    pub fn tags<I, S>(&mut self, tags: I) -> OpenApiGroup<'_>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.openapi().tags(tags)
    }

    /// Start a nested group with an OpenAPI security requirement.
    pub fn security(&mut self, requirement: impl Into<SecurityRequirement>) -> OpenApiGroup<'_> {
        self.openapi().security(requirement)
    }

    /// Start a nested public group (`security: []`).
    pub fn public(&mut self) -> OpenApiGroup<'_> {
        self.openapi().public()
    }

    /// Start a nested deprecated group.
    pub fn deprecated(&mut self) -> OpenApiGroup<'_> {
        self.openapi().deprecated()
    }

    /// Start a nested group with an alternative OpenAPI server.
    pub fn server(&mut self, server: Server) -> OpenApiGroup<'_> {
        self.openapi().server(server)
    }

    /// Start a nested group with multiple alternative OpenAPI servers.
    pub fn servers<I>(&mut self, servers: I) -> OpenApiGroup<'_>
    where
        I: IntoIterator<Item = Server>,
    {
        self.openapi().servers(servers)
    }

    /// Start a nested group with an OpenAPI parameter attached to every operation.
    pub fn parameter(&mut self, parameter: impl Into<RefOr<ParameterSpec>>) -> OpenApiGroup<'_> {
        self.openapi().parameter(parameter)
    }

    /// Start a nested group with multiple OpenAPI parameters attached to every operation.
    pub fn parameters<I, P>(&mut self, parameters: I) -> OpenApiGroup<'_>
    where
        I: IntoIterator<Item = P>,
        P: Into<RefOr<ParameterSpec>>,
    {
        self.openapi().parameters(parameters)
    }

    /// Start a nested group with a schema-aware OpenAPI parameter attached to every operation.
    pub fn parameter_with<P>(
        &mut self,
        build: impl Fn(&mut SchemaRegistry) -> P + Send + Sync + 'static,
    ) -> OpenApiGroup<'_>
    where
        P: Into<RefOr<ParameterSpec>>,
    {
        self.openapi().parameter_with(build)
    }

    /// Start a nested group documenting all error variants declared by `E: OpenApiErrors`.
    pub fn errors<E: OpenApiErrors>(&mut self) -> OpenApiGroup<'_> {
        self.openapi().errors::<E>()
    }

    /// Start a nested group with an OpenAPI specification extension (`x-*` field) attached to
    /// every operation.
    pub fn extension(&mut self, key: impl Into<String>, value: Value) -> OpenApiGroup<'_> {
        self.openapi().extension(key, value)
    }

    /// Group routes sharing the enclosing group's attributes.
    pub fn group(&mut self, routes: impl FnOnce(&mut OpenApiRouter<'_>)) {
        self.openapi().group(routes);
    }

    /// Register a documented resource's routes under `name` (such as `"photos"` or
    /// `"photos.comments"`).
    ///
    /// Prefer [`openapi_resource!`](crate::openapi_resource) for modules with conventional action
    /// handlers (`index`, `create`, `store`, `show`, `edit`, `update`, `destroy`), or build an
    /// [`OpenApiResource`](crate::OpenApiResource) manually for custom handler names.
    pub fn resource(
        &mut self,
        name: &str,
        resource: crate::resource::OpenApiResource,
    ) -> crate::resource::OpenApiResourceRoutes<'_> {
        crate::resource::OpenApiResourceRoutes::register(
            self.router,
            name,
            resource,
            self.meta.clone(),
            Arc::clone(&self.collector),
        )
    }

    /// Register a documented `GET` route.
    #[track_caller]
    pub fn get<H, T, A>(&mut self, uri: &str, handler: H) -> OpenApiRoute<'_>
    where
        H: Handler<T> + OpenApiHandler<A>,
        T: 'static,
    {
        self.on(&[Method::GET], uri, handler)
    }

    /// Register a documented `POST` route.
    #[track_caller]
    pub fn post<H, T, A>(&mut self, uri: &str, handler: H) -> OpenApiRoute<'_>
    where
        H: Handler<T> + OpenApiHandler<A>,
        T: 'static,
    {
        self.on(&[Method::POST], uri, handler)
    }

    /// Register a documented `PUT` route.
    #[track_caller]
    pub fn put<H, T, A>(&mut self, uri: &str, handler: H) -> OpenApiRoute<'_>
    where
        H: Handler<T> + OpenApiHandler<A>,
        T: 'static,
    {
        self.on(&[Method::PUT], uri, handler)
    }

    /// Register a documented `PATCH` route.
    #[track_caller]
    pub fn patch<H, T, A>(&mut self, uri: &str, handler: H) -> OpenApiRoute<'_>
    where
        H: Handler<T> + OpenApiHandler<A>,
        T: 'static,
    {
        self.on(&[Method::PATCH], uri, handler)
    }

    /// Register a documented `DELETE` route.
    #[track_caller]
    pub fn delete<H, T, A>(&mut self, uri: &str, handler: H) -> OpenApiRoute<'_>
    where
        H: Handler<T> + OpenApiHandler<A>,
        T: 'static,
    {
        self.on(&[Method::DELETE], uri, handler)
    }

    /// Register a documented `OPTIONS` route.
    #[track_caller]
    pub fn options<H, T, A>(&mut self, uri: &str, handler: H) -> OpenApiRoute<'_>
    where
        H: Handler<T> + OpenApiHandler<A>,
        T: 'static,
    {
        self.on(&[Method::OPTIONS], uri, handler)
    }

    /// Register a documented `HEAD` route.
    #[track_caller]
    pub fn head<H, T, A>(&mut self, uri: &str, handler: H) -> OpenApiRoute<'_>
    where
        H: Handler<T> + OpenApiHandler<A>,
        T: 'static,
    {
        self.on(&[Method::HEAD], uri, handler)
    }

    /// Register a documented route matching all standard HTTP methods.
    #[track_caller]
    pub fn any<H, T, A>(&mut self, uri: &str, handler: H) -> OpenApiRoute<'_>
    where
        H: Handler<T> + OpenApiHandler<A>,
        T: 'static,
    {
        self.on(
            &[
                Method::GET,
                Method::POST,
                Method::PUT,
                Method::PATCH,
                Method::DELETE,
                Method::OPTIONS,
            ],
            uri,
            handler,
        )
    }

    /// Register a documented route for explicit HTTP methods.
    #[track_caller]
    pub fn on<H, T, A>(&mut self, methods: &[Method], uri: &str, handler: H) -> OpenApiRoute<'_>
    where
        H: Handler<T> + OpenApiHandler<A>,
        T: 'static,
    {
        let local_uri = join_uri(&self.meta.prefix, uri);
        let method_names: Vec<String> = methods
            .iter()
            .map(|m| m.as_str().to_ascii_lowercase())
            .collect();

        let record = RecordedRoute {
            handler_type_id: TypeId::of::<H>(),
            handler_name: type_name::<H>(),
            match_handler_name: None,
            methods: method_names,
            local_uri,
            local_domain: self.meta.domain.clone(),
            local_middleware: self.meta.middleware.clone(),
            auth_chains: self.meta.auth_chains.clone(),
            middleware_instances: self.meta.middleware_instances.clone(),
            suppressed_middleware: self.meta.suppressed_middleware.clone(),
            excluded_middleware: self.meta.excluded_middleware.clone(),
            precognitive: self.meta.precognitive,
            disabled_limits: self.meta.disabled_limits,
            describe: <H as OpenApiHandler<A>>::describe,
            overrides: RouteOverrides {
                group_tags: self.meta.tags.clone(),
                deprecated: self.meta.deprecated,
                group_security: self.meta.security.clone(),
                group_servers: self.meta.servers.clone(),
                group_parameters: self.meta.parameters.clone(),
                group_errors: self.meta.errors.clone(),
                group_extensions: self.meta.extensions.clone(),
                ..RouteOverrides::default()
            },
        };

        let record_index = self.collector.push(record);
        let route = self.router.on(methods, uri, handler);

        OpenApiRoute {
            route,
            collector: Arc::clone(&self.collector),
            record_index,
        }
    }
}

/// Handle returned by [`OpenApiRouter::get`] (and siblings) supporting both Laravel's [`Route`]
/// methods and fluent OpenAPI metadata overrides.
pub struct OpenApiRoute<'a> {
    route: &'a mut Route,
    collector: Arc<OpenApiCollector>,
    record_index: usize,
}

impl OpenApiRoute<'_> {
    /// Borrow the underlying native Laravel [`Route`].
    pub fn route(&mut self) -> &mut Route {
        self.route
    }

    /// Add middleware to this route (forwarded to Laravel and tracked for OpenAPI security).
    ///
    /// Automatically captures `.or::<G2>()`, `.or_session()`, and `.optional()` modifiers on
    /// [`AuthenticateVia`] when the primary guard was registered on
    /// [`OpenApiConfig`](crate::OpenApiConfig). For unregistered guards, use
    /// [`Self::authenticate`].
    pub fn middleware<M: IntoMiddleware + 'static>(&mut self, middleware: M) -> &mut Self {
        let auth_chain = self.collector.inspect_middleware(&middleware);
        let instance_doc = inspect_registered_middleware_instance(TypeId::of::<M>(), &middleware);
        self.collector.push_route_middleware(
            self.record_index,
            type_name::<M>().to_owned(),
            auth_chain,
            instance_doc,
            &middleware,
        );
        self.route.middleware(middleware);
        self
    }

    /// Attach a [`laravel::auth::AuthenticateVia`] guard chain to this route, always capturing
    /// `.or::<G2>()`, `.or_session()`, and `.optional()` modifiers even if `G` was not registered
    /// on [`OpenApiConfig`](crate::OpenApiConfig).
    pub fn authenticate<G: RequestGuard>(&mut self, auth: AuthenticateVia<G>) -> &mut Self {
        let auth_chain = inspect_authenticate_via_ref(&auth);
        self.collector.push_route_middleware(
            self.record_index,
            type_name::<AuthenticateVia<G>>().to_owned(),
            auth_chain,
            None,
            &auth,
        );
        self.route.middleware(auth);
        self
    }

    /// Opt this route out of middleware `M`.
    pub fn without_middleware<M: 'static>(&mut self) -> &mut Self {
        self.collector
            .push_route_excluded_middleware(self.record_index, type_name::<M>().to_owned());
        self.route.without_middleware::<M>();
        self
    }

    /// Enable Precognition on this route.
    pub fn precognitive(&mut self) -> &mut Self {
        self.collector.set_route_precognitive(self.record_index);
        self.route.precognitive();
        self
    }

    /// Attach [`LocalizeMiddleware`] to this route, negotiating `Accept-Language` at runtime and
    /// documenting `Accept-Language` and `Content-Language` headers in OpenAPI.
    pub fn localized(&mut self) -> &mut Self {
        self.middleware(LocalizeMiddleware)
    }

    /// Scope nested model bindings on this route.
    pub fn scope_bindings(&mut self) -> &mut Self {
        self.route.scope_bindings();
        self
    }

    /// Disable scoped model bindings on this route.
    pub fn without_scoped_bindings(&mut self) -> &mut Self {
        self.route.without_scoped_bindings();
        self
    }

    /// Attach head metadata to this route.
    pub fn with_head(&mut self, head: Head) -> &mut Self {
        self.route.with_head(head);
        self
    }

    /// Override the OpenAPI `operationId`.
    pub fn operation_id(&mut self, id: impl Into<String>) -> &mut Self {
        let id = id.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.operation_id = Some(id);
        });
        self
    }

    /// Set the OpenAPI `summary` for this operation (overrides `#[openapi(summary = ...)]`).
    pub fn summary(&mut self, summary: impl Into<String>) -> &mut Self {
        let summary = summary.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.summary = Some(summary);
        });
        self
    }

    /// Set the OpenAPI `description` for this operation.
    pub fn description(&mut self, description: impl Into<String>) -> &mut Self {
        let description = description.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.description = Some(description);
        });
        self
    }

    /// Set the OpenAPI `externalDocs` for this operation.
    pub fn external_docs(&mut self, docs: ExternalDocumentation) -> &mut Self {
        self.collector.mutate_overrides(self.record_index, |o| {
            o.external_docs = Some(docs);
        });
        self
    }

    /// Attach a specification extension (`x-*` field) to this operation.
    pub fn extension(&mut self, key: impl Into<String>, value: Value) -> &mut Self {
        let key = normalize_extension_key(key);
        self.collector.mutate_overrides(self.record_index, |o| {
            o.route_extensions.push((key, value));
        });
        self
    }

    /// Attach multiple specification extensions (`x-*` fields) to this operation.
    pub fn extensions<I, K>(&mut self, extensions: I) -> &mut Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        let entries: Vec<(String, Value)> = extensions
            .into_iter()
            .map(|(k, v)| (normalize_extension_key(k), v))
            .collect();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.route_extensions.extend(entries);
        });
        self
    }

    /// Add an OpenAPI tag to this operation.
    pub fn tag(&mut self, tag: impl Into<String>) -> &mut Self {
        let tag = tag.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.route_tags.push(tag);
        });
        self
    }

    /// Add multiple OpenAPI tags to this operation.
    pub fn tags<I, S>(&mut self, tags: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let tags: Vec<String> = tags.into_iter().map(Into::into).collect();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.route_tags.extend(tags);
        });
        self
    }

    /// Mark this operation as deprecated.
    pub fn deprecated(&mut self) -> &mut Self {
        self.collector.mutate_overrides(self.record_index, |o| {
            o.deprecated = Some(true);
        });
        self
    }

    /// Require an OpenAPI security requirement on this operation.
    pub fn security(&mut self, requirement: impl Into<SecurityRequirement>) -> &mut Self {
        let req = requirement.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.security.get_or_insert_with(Vec::new).push(req);
        });
        self
    }

    /// Mark this operation as explicitly public (`security: []`), overriding group/middleware security.
    pub fn public(&mut self) -> &mut Self {
        self.collector.mutate_overrides(self.record_index, |o| {
            o.security = Some(Vec::new());
        });
        self
    }

    /// Attach an alternative OpenAPI server to this operation, overriding group-level,
    /// `.domain(...)`-inferred, and top-level servers.
    pub fn server(&mut self, server: Server) -> &mut Self {
        self.collector.mutate_overrides(self.record_index, |o| {
            o.route_servers.push(server);
        });
        self
    }

    /// Attach multiple alternative OpenAPI servers to this operation, overriding group-level,
    /// `.domain(...)`-inferred, and top-level servers.
    pub fn servers<I>(&mut self, servers: I) -> &mut Self
    where
        I: IntoIterator<Item = Server>,
    {
        let servers: Vec<Server> = servers.into_iter().collect();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.route_servers.extend(servers);
        });
        self
    }

    /// Add or override an explicit OpenAPI parameter (header, cookie, query, path, or
    /// [`Reference`](crate::Reference)) on this operation.
    ///
    /// Overrides any inferred, group-level, or handler-annotated parameter with the same location
    /// and name (case-insensitive for headers).
    pub fn parameter(&mut self, parameter: impl Into<RefOr<ParameterSpec>>) -> &mut Self {
        let parameter = parameter.into();
        self.parameter_with(move |_| parameter.clone())
    }

    /// Add or override multiple explicit OpenAPI parameters on this operation.
    pub fn parameters<I, P>(&mut self, parameters: I) -> &mut Self
    where
        I: IntoIterator<Item = P>,
        P: Into<RefOr<ParameterSpec>>,
    {
        for parameter in parameters {
            self.parameter(parameter);
        }
        self
    }

    /// Add or override an OpenAPI parameter built with access to the shared [`SchemaRegistry`] so
    /// referenced [`OpenApiSchema`] types are automatically registered under `components.schemas`.
    pub fn parameter_with<P>(
        &mut self,
        build: impl Fn(&mut SchemaRegistry) -> P + Send + Sync + 'static,
    ) -> &mut Self
    where
        P: Into<RefOr<ParameterSpec>>,
    {
        self.collector.mutate_overrides(self.record_index, |o| {
            o.route_parameters
                .push(Box::new(move |registry| build(registry).into()));
        });
        self
    }

    /// Declare an ad-hoc typed query parameter (`in: "query"`) derived from `T: OpenApiSchema`.
    pub fn query_param<T: OpenApiSchema>(
        &mut self,
        name: impl Into<String>,
        description: impl Into<String>,
        required: bool,
    ) -> &mut Self {
        self.typed_param::<T>(ParameterLocation::Query, name, description, required)
    }

    /// Declare an ad-hoc typed HTTP header parameter (`in: "header"`) derived from
    /// `T: OpenApiSchema`.
    pub fn header_param<T: OpenApiSchema>(
        &mut self,
        name: impl Into<String>,
        description: impl Into<String>,
        required: bool,
    ) -> &mut Self {
        self.typed_param::<T>(ParameterLocation::Header, name, description, required)
    }

    /// Declare an ad-hoc typed HTTP cookie parameter (`in: "cookie"`) derived from
    /// `T: OpenApiSchema`.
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
        let name = name.into();
        let description = description.into();
        self.parameter_with(move |registry| {
            let mut param = ParameterSpec::new(name.clone(), location, T::schema_ref(registry))
                .required(required);
            if !description.is_empty() {
                param = param.description(description.clone());
            }
            param
        })
    }

    /// Set or replace the operation's OpenAPI `requestBody` explicitly (inline [`RequestBodySpec`]
    /// or [`Reference`](crate::Reference)).
    pub fn request_body(&mut self, body: impl Into<RefOr<RequestBodySpec>>) -> &mut Self {
        let body = body.into();
        self.request_body_with(move |_| body.clone())
    }

    /// Set or replace the operation's OpenAPI `requestBody` with access to the shared
    /// [`SchemaRegistry`] so referenced [`OpenApiSchema`] types are registered under
    /// `components.schemas`.
    pub fn request_body_with<B>(
        &mut self,
        build: impl Fn(&mut SchemaRegistry) -> B + Send + Sync + 'static,
    ) -> &mut Self
    where
        B: Into<RefOr<RequestBodySpec>>,
    {
        self.collector.mutate_overrides(self.record_index, |o| {
            o.request_body = Some(Box::new(move |registry| build(registry).into()));
        });
        self
    }

    /// Set `requestBody.description` on this operation's inferred or explicit request body without
    /// replacing its schema or content.
    pub fn request_body_description(&mut self, description: impl Into<String>) -> &mut Self {
        let description = description.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.request_body_description = Some(description);
        });
        self
    }

    /// Override `requestBody.required` on this operation's inferred or explicit request body.
    pub fn request_body_required(&mut self, required: bool) -> &mut Self {
        self.collector.mutate_overrides(self.record_index, |o| {
            o.request_body_required = Some(required);
        });
        self
    }

    /// Attach a singular `example` payload onto this operation's inferred or explicit request
    /// body's primary media type (clears any named `examples` on that media type).
    pub fn request_body_example(&mut self, example: Value) -> &mut Self {
        self.collector.mutate_overrides(self.record_index, |o| {
            o.request_body_examples
                .push(ExampleMutation::Singular(example));
        });
        self
    }

    /// Add or replace a named [`ExampleSpec`] or [`Reference`](crate::Reference) in `examples` on
    /// this operation's inferred or explicit request body's primary media type (clears any
    /// singular `example` on that media type).
    pub fn request_body_named_example(
        &mut self,
        name: impl Into<String>,
        example: impl Into<RefOr<ExampleSpec>>,
    ) -> &mut Self {
        let name = name.into();
        let example = example.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.request_body_examples
                .push(ExampleMutation::Named(name, example));
        });
        self
    }

    /// Add or replace multiple named [`ExampleSpec`] / [`Reference`](crate::Reference) entries in
    /// `examples` on this operation's inferred or explicit request body's primary media type.
    pub fn request_body_examples<I, K, E>(&mut self, examples: I) -> &mut Self
    where
        I: IntoIterator<Item = (K, E)>,
        K: Into<String>,
        E: Into<RefOr<ExampleSpec>>,
    {
        let entries: Vec<ExampleMutation> = examples
            .into_iter()
            .map(|(name, example)| ExampleMutation::Named(name.into(), example.into()))
            .collect();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.request_body_examples.extend(entries);
        });
        self
    }

    /// Add or override a property [`EncodingSpec`] on this operation's `multipart/*` or
    /// `application/x-www-form-urlencoded` request body.
    pub fn encoding(&mut self, property: impl Into<String>, encoding: EncodingSpec) -> &mut Self {
        let property = property.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.encodings.push((property, encoding));
        });
        self
    }

    /// Add or override multiple property [`EncodingSpec`] entries on this operation's
    /// `multipart/*` or `application/x-www-form-urlencoded` request body.
    pub fn encodings<I, K>(&mut self, encodings: I) -> &mut Self
    where
        I: IntoIterator<Item = (K, EncodingSpec)>,
        K: Into<String>,
    {
        let entries: Vec<(String, EncodingSpec)> = encodings
            .into_iter()
            .map(|(property, encoding)| (property.into(), encoding))
            .collect();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.encodings.extend(entries);
        });
        self
    }

    /// Document all error variants declared by `E: OpenApiErrors` on this operation.
    pub fn errors<E: OpenApiErrors>(&mut self) -> &mut Self {
        self.collector.mutate_overrides(self.record_index, |o| {
            o.route_errors.push(E::openapi_errors);
        });
        self
    }

    /// Add or replace an explicit OpenAPI response on this operation (inline [`ResponseSpec`] or
    /// [`Reference`](crate::Reference)).
    pub fn response(
        &mut self,
        status: impl Into<String>,
        response: impl Into<RefOr<ResponseSpec>>,
    ) -> &mut Self {
        let response = response.into();
        self.response_with(status, move |_| response.clone())
    }

    /// Add or replace an explicit OpenAPI response built with access to the shared
    /// [`SchemaRegistry`] so referenced [`OpenApiSchema`] types (across any media type or response
    /// header) are automatically registered under `components.schemas`.
    pub fn response_with<R>(
        &mut self,
        status: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> R + Send + Sync + 'static,
    ) -> &mut Self
    where
        R: Into<RefOr<ResponseSpec>>,
    {
        let status = status.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.responses.push(Box::new(move |registry| {
                (status.clone(), build(registry).into())
            }));
        });
        self
    }

    /// Add or replace a typed JSON response on this operation.
    pub fn json_response<T: OpenApiSchema>(
        &mut self,
        status: impl Into<String>,
        description: impl Into<String>,
    ) -> &mut Self {
        self.media_response::<T>(status, "application/json", description)
    }

    /// Add or replace a typed response with an explicit media type (e.g. `"text/csv"`,
    /// `"application/problem+json"`, `"application/xml"`, `"application/pdf"`) derived from
    /// `T: OpenApiSchema`.
    pub fn media_response<T: OpenApiSchema>(
        &mut self,
        status: impl Into<String>,
        media_type: impl Into<String>,
        description: impl Into<String>,
    ) -> &mut Self {
        let media_type = media_type.into();
        let description = description.into();
        self.response_with(status, move |registry| {
            let schema = T::schema_ref(registry);
            ResponseSpec::media(description.clone(), media_type.clone(), schema)
        })
    }

    /// Add or replace a response header on `status` without replacing the response's description or
    /// content (accepts inline [`HeaderSpec`] or [`Reference`](crate::Reference)).
    ///
    /// If `status` does not yet exist on the operation, an empty response is created for it.
    pub fn response_header(
        &mut self,
        status: impl Into<String>,
        name: impl Into<String>,
        header: impl Into<RefOr<HeaderSpec>>,
    ) -> &mut Self {
        let header = header.into();
        self.response_header_with(status, name, move |_| header.clone())
    }

    /// Add or replace a schema-aware response header on `status` without replacing the response's
    /// description or content.
    pub fn response_header_with<H>(
        &mut self,
        status: impl Into<String>,
        name: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> H + Send + Sync + 'static,
    ) -> &mut Self
    where
        H: Into<RefOr<HeaderSpec>>,
    {
        let status = status.into();
        let name = name.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.response_headers.push(Box::new(move |registry| {
                (status.clone(), name.clone(), build(registry).into())
            }));
        });
        self
    }

    /// Add or replace a response link (`responses.<status>.links.<name>`) without replacing the
    /// response's description, headers, or content (accepts inline [`LinkSpec`] or
    /// [`Reference`](crate::Reference)).
    pub fn response_link(
        &mut self,
        status: impl Into<String>,
        name: impl Into<String>,
        link: impl Into<RefOr<LinkSpec>>,
    ) -> &mut Self {
        let link = link.into();
        self.response_link_with(status, name, move |_| link.clone())
    }

    /// Add or replace a schema-aware response link on `status`.
    pub fn response_link_with<L>(
        &mut self,
        status: impl Into<String>,
        name: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> L + Send + Sync + 'static,
    ) -> &mut Self
    where
        L: Into<RefOr<LinkSpec>>,
    {
        let status = status.into();
        let name = name.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.response_links.push(Box::new(move |registry| {
                (status.clone(), name.clone(), build(registry).into())
            }));
        });
        self
    }

    /// Attach a singular `example` payload onto `status`'s primary media type without replacing its
    /// schema, description, or headers (clears any named `examples` on that media type).
    pub fn response_example(&mut self, status: impl Into<String>, example: Value) -> &mut Self {
        let status = status.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.response_examples
                .push((status, ExampleMutation::Singular(example)));
        });
        self
    }

    /// Add or replace a named [`ExampleSpec`] or [`Reference`](crate::Reference) in `examples` on
    /// `status`'s primary media type without replacing its schema, description, or headers (clears
    /// any singular `example` on that media type).
    pub fn response_named_example(
        &mut self,
        status: impl Into<String>,
        name: impl Into<String>,
        example: impl Into<RefOr<ExampleSpec>>,
    ) -> &mut Self {
        let status = status.into();
        let name = name.into();
        let example = example.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.response_examples
                .push((status, ExampleMutation::Named(name, example)));
        });
        self
    }

    /// Add or replace multiple named [`ExampleSpec`] / [`Reference`](crate::Reference) entries in
    /// `examples` on `status`'s primary media type without replacing its schema, description, or
    /// headers.
    pub fn response_examples<I, K, E>(
        &mut self,
        status: impl Into<String>,
        examples: I,
    ) -> &mut Self
    where
        I: IntoIterator<Item = (K, E)>,
        K: Into<String>,
        E: Into<RefOr<ExampleSpec>>,
    {
        let status = status.into();
        let entries: Vec<(String, ExampleMutation)> = examples
            .into_iter()
            .map(|(name, example)| {
                (
                    status.clone(),
                    ExampleMutation::Named(name.into(), example.into()),
                )
            })
            .collect();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.response_examples.extend(entries);
        });
        self
    }

    /// Add or replace an OpenAPI callback on this operation (`callbacks.<name>`).
    ///
    /// Pass an inline [`CallbackSpec`], [`CallbackSpec::component`], or
    /// [`Reference::callback`](crate::Reference::callback) to reference a reusable callback
    /// registered on [`OpenApiConfig`](crate::OpenApiConfig).
    pub fn callback(
        &mut self,
        name: impl Into<String>,
        callback: impl Into<RefOr<CallbackSpec>>,
    ) -> &mut Self {
        let name = name.into();
        let callback = callback.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.callbacks
                .push(Box::new(move |_| (name.clone(), callback.clone())));
        });
        self
    }

    /// Add or replace an OpenAPI callback built with access to the shared [`SchemaRegistry`] so
    /// referenced [`OpenApiSchema`] types are automatically registered under `components.schemas`.
    pub fn callback_with<C>(
        &mut self,
        name: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> C + Send + Sync + 'static,
    ) -> &mut Self
    where
        C: Into<RefOr<CallbackSpec>>,
    {
        let name = name.into();
        self.collector.mutate_overrides(self.record_index, |o| {
            o.callbacks.push(Box::new(move |registry| {
                (name.clone(), build(registry).into())
            }));
        });
        self
    }

    /// Add or replace a typed JSON `POST` callback on this operation (`callbacks.<name>`).
    ///
    /// Emits a `POST` operation at `expression` (for example `"{$request.body#/callbackUrl}"`)
    /// with an `application/json` request body derived from `T: OpenApiSchema` and a default
    /// `"200"` `"Callback received"` response.
    pub fn json_callback<T: OpenApiSchema>(
        &mut self,
        name: impl Into<String>,
        expression: impl Into<String>,
        summary: impl Into<String>,
    ) -> &mut Self {
        let expression = expression.into();
        let summary = summary.into();
        self.callback_with(name, move |registry| {
            let schema = T::schema_ref(registry);
            CallbackSpec::post(
                expression.clone(),
                OperationSpec::new()
                    .summary(summary.clone())
                    .request_body(RequestBodySpec::json(schema))
                    .response("200", ResponseSpec::empty("Callback received")),
            )
        })
    }
}

/// Update instance-level middleware documentation and suppression state (closest instance wins
/// for suppression).
pub(crate) fn record_middleware_instance_state(
    instances: &mut Vec<(String, MiddlewareInstanceDoc)>,
    suppressed: &mut Vec<String>,
    middleware_name: &str,
    instance_doc: Option<MiddlewareInstanceDoc>,
) {
    match instance_doc {
        Some(doc) if doc.is_suppressed() => {
            instances.retain(|(name, _)| name != middleware_name);
            if !suppressed.iter().any(|name| name == middleware_name) {
                suppressed.push(middleware_name.to_owned());
            }
        }
        Some(doc) => {
            suppressed.retain(|name| name != middleware_name);
            instances.push((middleware_name.to_owned(), doc));
        }
        None => {
            suppressed.retain(|name| name != middleware_name);
        }
    }
}

/// Join a prefix and URI segment cleanly without duplicate or trailing slashes.
pub(crate) fn join_uri(prefix: &str, uri: &str) -> String {
    let joined = format!(
        "{}/{}",
        prefix.trim_end_matches('/'),
        uri.trim_start_matches('/')
    );
    let trimmed = joined.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_owned()
    } else {
        format!("/{}", trimmed.trim_start_matches('/'))
    }
}
