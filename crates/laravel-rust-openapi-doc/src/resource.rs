//! OpenAPI-documented resource routing (`OpenApiResource`, `OpenApiResourceRoutes`, and
//! `openapi_resource!`), mirroring Laravel's `Resource` / `ResourceRoutes` / `resource!`.

use std::any::{TypeId, type_name};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use laravel::auth::{AuthenticateVia, RequestGuard};
use laravel::head::Head;
use laravel::http::{IntoMiddleware, Method};
use laravel::routing::{Action, Actions, Handler, Resource, ResourceRoutes, Router};
use laravel::str::Str;

use crate::handler::{OpenApiHandler, OperationDraft};
use crate::middleware::{MiddlewareInstanceDoc, inspect_registered_middleware_instance};
use crate::routing::{
    DisabledLimits, GroupMeta, OpenApiCollector, RecordedRoute, RouteOverrides,
    SharedParameterBuilder, join_uri, record_middleware_instance_state,
};
use crate::schema::{OpenApiSchema, SchemaRegistry};
use crate::security::{AuthGuardChain, SecurityRequirement, inspect_authenticate_via_ref};
use crate::spec::{
    CallbackSpec, OperationSpec, ParameterSpec, RefOr, RequestBodySpec, ResponseSpec, Server,
};

const ALL_ACTIONS: [Action; 7] = [
    Action::Index,
    Action::Create,
    Action::Store,
    Action::Show,
    Action::Edit,
    Action::Update,
    Action::Destroy,
];

type RegisterLaravelAction = Box<dyn FnOnce(Resource) -> Resource>;

struct OpenApiResourceHandler {
    handler_type_id: TypeId,
    handler_name: &'static str,
    describe: fn(&mut SchemaRegistry) -> OperationDraft,
    register: RegisterLaravelAction,
}

/// A resource's documented handlers, one for each conventional action it handles, for
/// [`OpenApiRouter::resource`](crate::OpenApiRouter::resource) and
/// [`openapi_resource!`](crate::openapi_resource).
///
/// Mirrors [`laravel::routing::Resource`] while preserving compile-time OpenAPI handler
/// introspection (`OpenApiHandler`). If an action is set twice, the later handler wins.
#[derive(Default)]
#[must_use = "an OpenAPI resource does nothing until it's registered with `route.resource(..)`"]
pub struct OpenApiResource {
    handlers: Vec<(Action, OpenApiResourceHandler)>,
}

macro_rules! resource_actions {
    ($($name:ident => $action:ident: $description:literal),* $(,)?) => {
        $(
            #[doc = $description]
            #[track_caller]
            pub fn $name<H, T, A>(self, handler: H) -> Self
            where
                H: Handler<T> + OpenApiHandler<A>,
                T: 'static,
            {
                self.action(Action::$action, handler)
            }
        )*
    };
}

impl OpenApiResource {
    /// Create an empty OpenAPI resource with no actions yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a handler for a specific [`Action`].
    #[track_caller]
    pub fn action<H, T, A>(mut self, action: Action, handler: H) -> Self
    where
        H: Handler<T> + OpenApiHandler<A>,
        T: 'static,
    {
        self.handlers.retain(|(existing, _)| *existing != action);
        let register: RegisterLaravelAction = match action {
            Action::Index => Box::new(move |r| r.index(handler)),
            Action::Create => Box::new(move |r| r.create(handler)),
            Action::Store => Box::new(move |r| r.store(handler)),
            Action::Show => Box::new(move |r| r.show(handler)),
            Action::Edit => Box::new(move |r| r.edit(handler)),
            Action::Update => Box::new(move |r| r.update(handler)),
            Action::Destroy => Box::new(move |r| r.destroy(handler)),
        };
        self.handlers.push((
            action,
            OpenApiResourceHandler {
                handler_type_id: TypeId::of::<H>(),
                handler_name: type_name::<H>(),
                describe: <H as OpenApiHandler<A>>::describe,
                register,
            },
        ));
        self
    }

    resource_actions! {
        index => Index: "Handle listing the resources: `GET /photos`.",
        create => Create: "Handle showing the form for a new resource: `GET /photos/create`.",
        store => Store: "Handle storing a new resource: `POST /photos`.",
        show => Show: "Handle showing a resource: `GET /photos/{photo}`.",
        edit => Edit: "Handle showing the form for editing a resource: `GET /photos/{photo}/edit`.",
        update => Update: "Handle updating a resource: `PUT` and `PATCH /photos/{photo}`.",
        destroy => Destroy: "Handle deleting a resource: `DELETE /photos/{photo}`.",
    }
}

impl fmt::Debug for OpenApiResource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.handlers.iter().map(|(action, _)| action))
            .finish()
    }
}

/// Sentinel used by `openapi_resource!` autoref specialization when an action is absent.
#[doc(hidden)]
#[derive(Debug)]
pub struct __ResourceMissing;

/// Probe wrapper used by `openapi_resource!` to discover present action handlers.
#[doc(hidden)]
#[derive(Debug)]
pub struct __ResourceProbe<T>(pub T);

/// Fallback trait used by `openapi_resource!` when an action function is not present in a module.
#[doc(hidden)]
pub trait __SkipResourceAction {
    /// Leave `resource` unchanged.
    fn __action(&self, resource: OpenApiResource, action: Action) -> OpenApiResource;
}

impl __SkipResourceAction for __ResourceProbe<__ResourceMissing> {
    fn __action(&self, resource: OpenApiResource, _: Action) -> OpenApiResource {
        resource
    }
}

/// Higher-priority trait used by `openapi_resource!` when an action function is present.
#[doc(hidden)]
pub trait __AddResourceAction<T, A> {
    /// Register `self.0` on `resource` for `action`.
    #[track_caller]
    fn __action(&self, resource: OpenApiResource, action: Action) -> OpenApiResource;
}

impl<H, T, A> __AddResourceAction<T, A> for &__ResourceProbe<H>
where
    H: Handler<T> + OpenApiHandler<A>,
    T: 'static,
{
    #[track_caller]
    fn __action(&self, resource: OpenApiResource, action: Action) -> OpenApiResource {
        resource.action(action, self.0.clone())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Nested,
    Shallow,
    Single,
}

type SharedCallbackBuilder =
    Arc<dyn Fn(&mut SchemaRegistry) -> (String, RefOr<CallbackSpec>) + Send + Sync>;

struct PendingResourceAction {
    action: Action,
    handler_type_id: TypeId,
    handler_name: &'static str,
    describe: fn(&mut SchemaRegistry) -> OperationDraft,
    local_middleware: Vec<String>,
    auth_chains: Vec<AuthGuardChain>,
    middleware_instances: Vec<(String, MiddlewareInstanceDoc)>,
    suppressed_middleware: Vec<String>,
    excluded_middleware: Vec<String>,
    disabled_limits: DisabledLimits,
    security: Option<Vec<SecurityRequirement>>,
    deprecated: Option<bool>,
    servers: Vec<Server>,
    parameters: Vec<SharedParameterBuilder>,
    callbacks: Vec<SharedCallbackBuilder>,
}

/// Handle returned by [`OpenApiRouter::resource`](crate::OpenApiRouter::resource) and
/// [`openapi_resource!`](crate::openapi_resource) supporting both Laravel's [`ResourceRoutes`]
/// modifiers and OpenAPI documentation overrides.
///
/// Routes and their OpenAPI records are finalized when this value is dropped at the end of the
/// statement.
pub struct OpenApiResourceRoutes<'a> {
    inner: ResourceRoutes<'a>,
    name: String,
    shape: Shape,
    parameters: HashMap<String, String>,
    actions: Vec<PendingResourceAction>,
    resource_tags: Vec<String>,
    meta: GroupMeta,
    collector: Arc<OpenApiCollector>,
}

impl<'a> OpenApiResourceRoutes<'a> {
    pub(crate) fn register(
        router: &'a mut Router,
        name: &str,
        resource: OpenApiResource,
        meta: GroupMeta,
        collector: Arc<OpenApiCollector>,
    ) -> Self {
        let mut laravel_resource = Resource::new();
        let mut actions = Vec::with_capacity(resource.handlers.len());

        for (action, handler) in resource.handlers {
            laravel_resource = (handler.register)(laravel_resource);
            actions.push(PendingResourceAction {
                action,
                handler_type_id: handler.handler_type_id,
                handler_name: handler.handler_name,
                describe: handler.describe,
                local_middleware: Vec::new(),
                auth_chains: Vec::new(),
                middleware_instances: meta.middleware_instances.clone(),
                suppressed_middleware: meta.suppressed_middleware.clone(),
                excluded_middleware: Vec::new(),
                disabled_limits: meta.disabled_limits,
                security: None,
                deprecated: None,
                servers: Vec::new(),
                parameters: Vec::new(),
                callbacks: Vec::new(),
            });
        }

        let inner = router.resource(name, laravel_resource);

        Self {
            inner,
            name: name.trim_matches('/').to_owned(),
            shape: Shape::Nested,
            parameters: HashMap::new(),
            actions,
            resource_tags: Vec::new(),
            meta,
            collector,
        }
    }

    /// Add middleware to every action's route (and inspect registered `AuthenticateVia` chains).
    pub fn middleware<M: IntoMiddleware + 'static>(&mut self, middleware: M) -> &mut Self {
        let auth_chain = self.collector.inspect_middleware(&middleware);
        let instance_doc = inspect_registered_middleware_instance(TypeId::of::<M>(), &middleware);
        let mw_name = type_name::<M>().to_owned();
        for entry in &mut self.actions {
            record_middleware_instance_state(
                &mut entry.middleware_instances,
                &mut entry.suppressed_middleware,
                &mw_name,
                instance_doc.clone(),
            );
            entry.local_middleware.push(mw_name.clone());
            entry.disabled_limits.record_middleware(&middleware);
            if let Some(chain) = &auth_chain {
                entry.auth_chains.push(chain.clone());
            }
        }
        self.inner.middleware(middleware);
        self
    }

    /// Add middleware to the routes of selected actions (e.g. `Action::Store` or
    /// `[Action::Store, Action::Destroy]`).
    pub fn middleware_for<M: IntoMiddleware + 'static>(
        &mut self,
        actions: impl Actions,
        middleware: M,
    ) -> &mut Self {
        let actions = actions.into_actions();
        let auth_chain = self.collector.inspect_middleware(&middleware);
        let instance_doc = inspect_registered_middleware_instance(TypeId::of::<M>(), &middleware);
        let mw_name = type_name::<M>().to_owned();
        for entry in &mut self.actions {
            if actions.contains(&entry.action) {
                record_middleware_instance_state(
                    &mut entry.middleware_instances,
                    &mut entry.suppressed_middleware,
                    &mw_name,
                    instance_doc.clone(),
                );
                entry.local_middleware.push(mw_name.clone());
                entry.disabled_limits.record_middleware(&middleware);
                if let Some(chain) = &auth_chain {
                    entry.auth_chains.push(chain.clone());
                }
            }
        }
        self.inner.middleware_for(actions.as_slice(), middleware);
        self
    }

    /// Attach an [`AuthenticateVia`] guard chain to every action's route, always capturing
    /// `.or::<G2>()`, `.or_session()`, and `.optional()`.
    pub fn authenticate<G: RequestGuard>(&mut self, auth: AuthenticateVia<G>) -> &mut Self {
        let auth_chain = inspect_authenticate_via_ref(&auth);
        let mw_name = type_name::<AuthenticateVia<G>>().to_owned();
        for entry in &mut self.actions {
            entry.local_middleware.push(mw_name.clone());
            if let Some(chain) = &auth_chain {
                entry.auth_chains.push(chain.clone());
            }
        }
        self.inner.middleware(auth);
        self
    }

    /// Attach an [`AuthenticateVia`] guard chain to selected actions' routes, always capturing
    /// `.or::<G2>()`, `.or_session()`, and `.optional()`.
    pub fn authenticate_for<G: RequestGuard>(
        &mut self,
        actions: impl Actions,
        auth: AuthenticateVia<G>,
    ) -> &mut Self {
        let actions = actions.into_actions();
        let auth_chain = inspect_authenticate_via_ref(&auth);
        let mw_name = type_name::<AuthenticateVia<G>>().to_owned();
        for entry in &mut self.actions {
            if actions.contains(&entry.action) {
                entry.local_middleware.push(mw_name.clone());
                if let Some(chain) = &auth_chain {
                    entry.auth_chains.push(chain.clone());
                }
            }
        }
        self.inner.middleware_for(actions.as_slice(), auth);
        self
    }

    /// Opt every action's route out of middleware of type `M`.
    pub fn without_middleware<M: 'static>(&mut self) -> &mut Self {
        let mw_name = type_name::<M>().to_owned();
        for entry in &mut self.actions {
            entry.excluded_middleware.push(mw_name.clone());
        }
        self.inner.without_middleware::<M>();
        self
    }

    /// Opt selected actions' routes out of middleware of type `M`.
    pub fn without_middleware_for<M: 'static>(&mut self, actions: impl Actions) -> &mut Self {
        let actions = actions.into_actions();
        let mw_name = type_name::<M>().to_owned();
        for entry in &mut self.actions {
            if actions.contains(&entry.action) {
                entry.excluded_middleware.push(mw_name.clone());
            }
        }
        self.inner.without_middleware_for::<M>(actions.as_slice());
        self
    }

    /// Merge head metadata into every action's route.
    pub fn with_head(&mut self, head: Head) -> &mut Self {
        self.inner.with_head(head);
        self
    }

    /// Scope nested model bindings on every action's route.
    pub fn scope_bindings(&mut self) -> &mut Self {
        self.inner.scope_bindings();
        self
    }

    /// Disable scoped model bindings on every action's route.
    pub fn without_scoped_bindings(&mut self) -> &mut Self {
        self.inner.without_scoped_bindings();
        self
    }

    /// Override the resource's dot-separated name (e.g. `"photos.comments"`).
    pub fn name(&mut self, name: &str) -> &mut Self {
        name.trim_matches('/').clone_into(&mut self.name);
        self.inner.name(name);
        self
    }

    /// Exclude one or more actions from registration and OpenAPI documentation.
    pub fn except(&mut self, actions: impl Actions) -> &mut Self {
        let actions = actions.into_actions();
        self.actions
            .retain(|entry| !actions.contains(&entry.action));
        self.inner.except(actions.as_slice());
        self
    }

    /// Keep only the specified actions, excluding all others from registration and OpenAPI
    /// documentation.
    pub fn only(&mut self, actions: impl Actions) -> &mut Self {
        let kept = actions.into_actions();
        let dropped: Vec<Action> = ALL_ACTIONS
            .into_iter()
            .filter(|action| !kept.contains(action))
            .collect();
        self.except(dropped.as_slice())
    }

    /// Register this as a single resource (e.g. `/profile` without an item parameter).
    pub fn single(&mut self) -> &mut Self {
        self.shape = Shape::Single;
        self.inner.single();
        self
    }

    /// Use shallow nesting for member actions (`show`, `edit`, `update`, `destroy`) on nested
    /// resources (e.g. `/comments/{comment}` instead of `/photos/{photo}/comments/{comment}`).
    pub fn shallow(&mut self) -> &mut Self {
        if self.shape == Shape::Nested {
            self.shape = Shape::Shallow;
        }
        self.inner.shallow();
        self
    }

    /// Override the parameter names of one or more resource segments (e.g.
    /// `.parameters([("users", "admin_user")])`).
    pub fn parameters<'n>(
        &mut self,
        names: impl IntoIterator<Item = (&'n str, &'n str)>,
    ) -> &mut Self {
        let pairs: Vec<(&'n str, &'n str)> = names.into_iter().collect();
        self.parameters.extend(
            pairs
                .iter()
                .map(|(segment, name)| (segment.replace('_', "-"), (*name).to_owned())),
        );
        self.inner.parameters(pairs);
        self
    }

    /// Add an OpenAPI tag to every action in this resource.
    pub fn tag(&mut self, tag: impl Into<String>) -> &mut Self {
        self.resource_tags.push(tag.into());
        self
    }

    /// Add OpenAPI tags to every action in this resource.
    pub fn tags<I, S>(&mut self, tags: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.resource_tags.extend(tags.into_iter().map(Into::into));
        self
    }

    /// Require an OpenAPI security requirement on every action in this resource.
    pub fn security(&mut self, requirement: impl Into<SecurityRequirement>) -> &mut Self {
        let req = requirement.into();
        for entry in &mut self.actions {
            entry
                .security
                .get_or_insert_with(Vec::new)
                .push(req.clone());
        }
        self
    }

    /// Require an OpenAPI security requirement on selected actions in this resource.
    pub fn security_for(
        &mut self,
        actions: impl Actions,
        requirement: impl Into<SecurityRequirement>,
    ) -> &mut Self {
        let actions = actions.into_actions();
        let req = requirement.into();
        for entry in &mut self.actions {
            if actions.contains(&entry.action) {
                entry
                    .security
                    .get_or_insert_with(Vec::new)
                    .push(req.clone());
            }
        }
        self
    }

    /// Mark every action in this resource as explicitly public (`security: []`).
    pub fn public(&mut self) -> &mut Self {
        for entry in &mut self.actions {
            entry.security = Some(Vec::new());
        }
        self
    }

    /// Mark selected actions in this resource as explicitly public (`security: []`).
    pub fn public_for(&mut self, actions: impl Actions) -> &mut Self {
        let actions = actions.into_actions();
        for entry in &mut self.actions {
            if actions.contains(&entry.action) {
                entry.security = Some(Vec::new());
            }
        }
        self
    }

    /// Mark every action in this resource as deprecated.
    pub fn deprecated(&mut self) -> &mut Self {
        for entry in &mut self.actions {
            entry.deprecated = Some(true);
        }
        self
    }

    /// Mark selected actions in this resource as deprecated.
    pub fn deprecated_for(&mut self, actions: impl Actions) -> &mut Self {
        let actions = actions.into_actions();
        for entry in &mut self.actions {
            if actions.contains(&entry.action) {
                entry.deprecated = Some(true);
            }
        }
        self
    }

    /// Attach an alternative OpenAPI server to every action in this resource.
    pub fn server(&mut self, server: impl Into<Server>) -> &mut Self {
        let server = server.into();
        for entry in &mut self.actions {
            entry.servers.push(server.clone());
        }
        self
    }

    /// Attach multiple alternative OpenAPI servers to every action in this resource.
    pub fn servers<I>(&mut self, servers: I) -> &mut Self
    where
        I: IntoIterator<Item = Server>,
    {
        let servers: Vec<Server> = servers.into_iter().collect();
        for entry in &mut self.actions {
            entry.servers.extend(servers.iter().cloned());
        }
        self
    }

    /// Attach an alternative OpenAPI server to selected actions in this resource.
    pub fn server_for(&mut self, actions: impl Actions, server: impl Into<Server>) -> &mut Self {
        let actions = actions.into_actions();
        let server = server.into();
        for entry in &mut self.actions {
            if actions.contains(&entry.action) {
                entry.servers.push(server.clone());
            }
        }
        self
    }

    /// Attach multiple alternative OpenAPI servers to selected actions in this resource.
    pub fn servers_for<I>(&mut self, actions: impl Actions, servers: I) -> &mut Self
    where
        I: IntoIterator<Item = Server>,
    {
        let actions = actions.into_actions();
        let servers: Vec<Server> = servers.into_iter().collect();
        for entry in &mut self.actions {
            if actions.contains(&entry.action) {
                entry.servers.extend(servers.iter().cloned());
            }
        }
        self
    }

    /// Attach an OpenAPI parameter to every action in this resource.
    pub fn parameter(&mut self, parameter: impl Into<RefOr<ParameterSpec>>) -> &mut Self {
        let parameter = parameter.into();
        let builder: SharedParameterBuilder = Arc::new(move |_| parameter.clone());
        for entry in &mut self.actions {
            entry.parameters.push(Arc::clone(&builder));
        }
        self
    }

    /// Attach an OpenAPI parameter to selected actions in this resource.
    pub fn parameter_for(
        &mut self,
        actions: impl Actions,
        parameter: impl Into<RefOr<ParameterSpec>>,
    ) -> &mut Self {
        let parameter = parameter.into();
        self.parameter_with_for(actions, move |_| parameter.clone())
    }

    /// Attach a schema-aware OpenAPI parameter to selected actions in this resource.
    pub fn parameter_with_for<P>(
        &mut self,
        actions: impl Actions,
        build: impl Fn(&mut SchemaRegistry) -> P + Send + Sync + 'static,
    ) -> &mut Self
    where
        P: Into<RefOr<ParameterSpec>>,
    {
        let actions = actions.into_actions();
        let builder: SharedParameterBuilder = Arc::new(move |registry| build(registry).into());
        for entry in &mut self.actions {
            if actions.contains(&entry.action) {
                entry.parameters.push(Arc::clone(&builder));
            }
        }
        self
    }

    /// Attach an OpenAPI callback to selected actions in this resource (`callbacks.<name>`).
    pub fn callback_for(
        &mut self,
        actions: impl Actions,
        name: impl Into<String>,
        callback: impl Into<RefOr<CallbackSpec>>,
    ) -> &mut Self {
        let name = name.into();
        let callback = callback.into();
        self.callback_with_for(actions, name, move |_| callback.clone())
    }

    /// Attach a schema-aware OpenAPI callback to selected actions in this resource.
    pub fn callback_with_for<C>(
        &mut self,
        actions: impl Actions,
        name: impl Into<String>,
        build: impl Fn(&mut SchemaRegistry) -> C + Send + Sync + 'static,
    ) -> &mut Self
    where
        C: Into<RefOr<CallbackSpec>>,
    {
        let actions = actions.into_actions();
        let name = name.into();
        let builder: SharedCallbackBuilder =
            Arc::new(move |registry| (name.clone(), build(registry).into()));
        for entry in &mut self.actions {
            if actions.contains(&entry.action) {
                entry.callbacks.push(Arc::clone(&builder));
            }
        }
        self
    }

    /// Attach a typed JSON `POST` callback to selected actions in this resource.
    pub fn json_callback_for<T: OpenApiSchema>(
        &mut self,
        actions: impl Actions,
        name: impl Into<String>,
        expression: impl Into<String>,
        summary: impl Into<String>,
    ) -> &mut Self {
        let expression = expression.into();
        let summary = summary.into();
        self.callback_with_for(actions, name, move |registry| {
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

    fn action_uri(&self, action: Action) -> String {
        let segments: Vec<&str> = self.name.split('.').collect();
        let Some((last, parents)) = segments.split_last() else {
            return String::new();
        };

        let own = if is_member_action(action) && self.shape != Shape::Single {
            format!("/{last}/{{{}}}", self.segment_parameter_name(last))
        } else {
            format!("/{last}")
        };
        let shallow = self.shape == Shape::Shallow && is_member_action(action);
        let mut uri = Vec::new();
        if !shallow {
            uri.extend(
                parents.iter().map(|segment| {
                    format!("/{segment}/{{{}}}", self.segment_parameter_name(segment))
                }),
            );
        }
        uri.push(own);
        uri.push(action_suffix(action).to_owned());
        uri.concat()
    }

    fn segment_parameter_name(&self, segment: &str) -> String {
        self.parameters
            .get(&segment.replace('_', "-"))
            .cloned()
            .unwrap_or_else(|| segment.singular().replace('-', "_"))
    }
}

impl Drop for OpenApiResourceRoutes<'_> {
    fn drop(&mut self) {
        let meta = std::mem::take(&mut self.meta);
        for entry in std::mem::take(&mut self.actions) {
            let action_uri = self.action_uri(entry.action);
            let local_uri = join_uri(&meta.prefix, &action_uri);
            let methods: Vec<String> = action_methods(entry.action)
                .iter()
                .map(|m| m.as_str().to_ascii_lowercase())
                .collect();

            let mut local_middleware = meta.middleware.clone();
            local_middleware.extend(entry.local_middleware);

            let mut auth_chains = meta.auth_chains.clone();
            auth_chains.extend(entry.auth_chains);

            let mut excluded_middleware = meta.excluded_middleware.clone();
            excluded_middleware.extend(entry.excluded_middleware);

            let mut group_tags = meta.tags.clone();
            group_tags.extend(self.resource_tags.iter().cloned());

            let group_security = meta.security.clone();
            let security = entry.security;
            let deprecated = entry.deprecated.or(meta.deprecated);

            self.collector.push(RecordedRoute {
                handler_type_id: entry.handler_type_id,
                handler_name: entry.handler_name,
                match_handler_name: None,
                methods,
                local_uri,
                local_domain: meta.domain.clone(),
                local_middleware,
                auth_chains,
                middleware_instances: entry.middleware_instances,
                suppressed_middleware: entry.suppressed_middleware,
                excluded_middleware,
                precognitive: meta.precognitive,
                disabled_limits: entry.disabled_limits,
                describe: entry.describe,
                overrides: RouteOverrides {
                    group_tags,
                    deprecated,
                    group_security,
                    security,
                    group_servers: meta.servers.clone(),
                    route_servers: entry.servers,
                    group_parameters: meta.parameters.clone(),
                    group_errors: meta.errors.clone(),
                    group_extensions: meta.extensions.clone(),
                    route_parameters: entry
                        .parameters
                        .into_iter()
                        .map(|param| {
                            Box::new(move |registry: &mut SchemaRegistry| param(registry))
                                as Box<
                                    dyn Fn(&mut SchemaRegistry) -> RefOr<ParameterSpec>
                                        + Send
                                        + Sync,
                                >
                        })
                        .collect(),
                    callbacks: entry
                        .callbacks
                        .into_iter()
                        .map(|cb| {
                            Box::new(move |registry: &mut SchemaRegistry| cb(registry))
                                as Box<
                                    dyn Fn(&mut SchemaRegistry) -> (String, RefOr<CallbackSpec>)
                                        + Send
                                        + Sync,
                                >
                        })
                        .collect(),
                    ..RouteOverrides::default()
                },
            });
        }
    }
}

impl fmt::Debug for OpenApiResourceRoutes<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenApiResourceRoutes")
            .field("name", &self.name)
            .field("shape", &self.shape)
            .field(
                "actions",
                &self
                    .actions
                    .iter()
                    .map(|entry| entry.action)
                    .collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

const fn action_methods(action: Action) -> &'static [Method] {
    match action {
        Action::Index | Action::Create | Action::Show | Action::Edit => &[Method::GET],
        Action::Store => &[Method::POST],
        Action::Update => &[Method::PUT, Method::PATCH],
        Action::Destroy => &[Method::DELETE],
    }
}

const fn is_member_action(action: Action) -> bool {
    matches!(
        action,
        Action::Show | Action::Edit | Action::Update | Action::Destroy
    )
}

const fn action_suffix(action: Action) -> &'static str {
    match action {
        Action::Create => "/create",
        Action::Edit => "/edit",
        _ => "",
    }
}
