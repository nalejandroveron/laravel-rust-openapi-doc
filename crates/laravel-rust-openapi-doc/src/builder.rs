//! Assembles an [`OpenApiSpec`] from [`OpenApiConfig`], recorded `.openapi()` routes,
//! `#[openapi(...)]` handler annotations, and Laravel's [`RouteTable`].

use std::collections::{HashSet, VecDeque};

use indexmap::IndexMap;
use laravel::routing::{RouteInfo, RouteTable};
use serde_json::{Value, json};

use crate::config::{ErrorResponseFormat, OpenApiConfig};
use crate::errors::OpenApiErrorVariant;
use crate::middleware::{
    MiddlewareDocContext, MiddlewareInstanceDoc, describe_localize,
    describe_precognitive_requests, find_entries_for_guard, find_entries_for_middleware,
    matches_short_name,
};
use crate::registry::find_handler_annotation;
use crate::routing::{ExampleMutation, OpenApiCollector, RecordedRoute, join_uri};
use crate::schema::SchemaRegistry;
use crate::security::{AuthGuardChain, SecurityRequirement};
use crate::spec::{
    CallbackSpec, Components, HeaderSpec, Info, LinkSpec, MediaTypeSpec, OPENAPI_VERSION,
    OpenApiSpec, OperationSpec, ParameterLocation, ParameterSpec, PathItem, RefOr, RequestBodySpec,
    ResponseSpec, SecuritySchemeSpec, Server, ServerVariable, normalize_extension_key,
    supports_encoding_media_type,
};

/// Build a complete OpenAPI 3.1.0 specification from the application's configuration, collected
/// `.openapi()` routes, and (when available) Laravel's compiled [`RouteTable`].
///
/// When [`OpenApiConfig::localize`] is `true` and called inside an active Laravel context,
/// human-readable spec strings are translated into the active `laravel::lang::locale()`.
pub fn build_openapi_spec(
    config: &OpenApiConfig,
    collector: &OpenApiCollector,
    route_table: Option<&RouteTable>,
) -> OpenApiSpec {
    let mut spec = build_openapi_spec_raw(config, collector, route_table);
    if config.localize {
        crate::localization::localize_spec(&mut spec);
    }
    spec
}

/// Build an untranslated (canonical English) [`OpenApiSpec`].
pub(crate) fn build_openapi_spec_raw(
    config: &OpenApiConfig,
    collector: &OpenApiCollector,
    route_table: Option<&RouteTable>,
) -> OpenApiSpec {
    let mut schemas = SchemaRegistry::new();
    let mut paths: IndexMap<String, PathItem> = IndexMap::new();
    let mut used_operation_ids: HashSet<String> = HashSet::new();
    let mut candidate_security_schemes: IndexMap<String, (RefOr<SecuritySchemeSpec>, bool)> =
        IndexMap::new();
    let mut referenced_security_schemes: HashSet<String> = HashSet::new();

    let table_entries: Vec<&RouteInfo> = route_table.map_or_default(|table| table.iter().collect());
    let mut matched_table_indices: HashSet<usize> = HashSet::new();

    collector.with_routes(|records| {
        for record in records {
            let matched_route =
                match_route_info(record, &table_entries, &mut matched_table_indices);

            let raw_uri = if let Some(info) = matched_route {
                info.uri.clone()
            } else if config.api_prefix.trim().is_empty() {
                record.local_uri.clone()
            } else {
                join_uri(&config.api_prefix, &record.local_uri)
            };

            let expanded_paths = expand_optional_openapi_paths(&raw_uri);
            let effective_domain = matched_route
                .and_then(|info| info.domain.as_deref())
                .or(record.local_domain.as_deref());
            let parsed_domain = effective_domain.and_then(parse_domain_template);
            let domain_params: &[DomainParam] = parsed_domain
                .as_ref()
                .map_or(&[], |domain| domain.params.as_slice());
            let effective_middleware = collect_effective_middleware(record, matched_route);
            let annotation = find_handler_annotation(record.handler_type_id, record.handler_name);

            for expanded in &expanded_paths {
                let openapi_path = &expanded.path;
                let path_params = &expanded.params;
                let omitted_params = &expanded.omitted;

                for method in &record.methods {
                    if !is_openapi_method(method) {
                        continue;
                    }

                    let mut draft = (record.describe)(&mut schemas);

                    // Evaluate all active self-documented middlewares and guards (plus
                    // `config.accept_language` / `record.precognitive` fallbacks).
                    let resolved_middlewares = resolve_active_middlewares(
                        config,
                        &mut schemas,
                        record,
                        &effective_middleware,
                    );

                    // Extract metadata for any `.domain(...)` template variables before stripping
                    // domain parameters from URI path parameters.
                    let inferred_domain_variables =
                        extract_domain_server_variables(&draft, &mut schemas, domain_params);

                    // Merge path parameters from route-model bindings, positional `Params<T>`, or
                    // default string schemas, accounting for any leading domain parameters and
                    // omitted optional trailing segments.
                    apply_path_parameters(
                        &mut draft,
                        &mut schemas,
                        domain_params,
                        path_params,
                        omitted_params,
                    );

                    // Merge explicit parameters in precedence order:
                    // middleware defaults < extractor/group `.parameter(...)` < handler
                    // `#[openapi(parameter(...))]` < route `.parameter(...)`.
                    let mut parameters: Vec<RefOr<ParameterSpec>> =
                        draft.parameters.into_iter().map(RefOr::Item).collect();
                    for builder in &record.overrides.group_parameters {
                        let param = builder(&mut schemas);
                        upsert_parameter(&mut parameters, param, omitted_params);
                    }
                    if let Some(ann) = annotation {
                        for param in (ann.parameters)(&mut schemas) {
                            upsert_parameter(&mut parameters, param, omitted_params);
                        }
                    }
                    for builder in &record.overrides.route_parameters {
                        let param = builder(&mut schemas);
                        upsert_parameter(&mut parameters, param, omitted_params);
                    }
                    for doc in resolved_middlewares.all_docs() {
                        for param in &doc.parameters {
                            push_ref_or_parameter_if_absent(
                                &mut parameters,
                                param.clone(),
                                omitted_params,
                            );
                        }
                    }

                    // Merge handler `#[openapi(request_body(...))]` and route-level request body
                    // overrides, description, required flag, examples, and property encodings.
                    let mut body: Option<RefOr<RequestBodySpec>> = draft.body.map(RefOr::Item);
                    if let Some(ann) = annotation {
                        (ann.request_body)(&mut schemas, &mut body);
                    }
                    if let Some(body_builder) = &record.overrides.request_body {
                        body = Some(body_builder(&mut schemas));
                    }
                    if let Some(body_entry) = &mut body {
                        match body_entry {
                            RefOr::Item(body_spec) => {
                                if let Some(desc) = &record.overrides.request_body_description {
                                    body_spec.description = Some(desc.clone());
                                }
                                if let Some(req) = record.overrides.request_body_required {
                                    body_spec.required = req;
                                }
                                for mutation in &record.overrides.request_body_examples {
                                    match mutation {
                                        ExampleMutation::Singular(val) => {
                                            body_spec.apply_example(val.clone());
                                        }
                                        ExampleMutation::Named(name, ex) => {
                                            body_spec.apply_named_example(name.clone(), ex.clone());
                                        }
                                    }
                                }
                                if !record.overrides.encodings.is_empty() {
                                    for (property, encoding) in &record.overrides.encodings {
                                        for (media_type, media) in &mut body_spec.content {
                                            if supports_encoding_media_type(media_type) {
                                                media
                                                    .encoding
                                                    .insert(property.clone(), encoding.clone());
                                            }
                                        }
                                    }
                                }
                            }
                            RefOr::Ref(reference) => {
                                if let Some(desc) = &record.overrides.request_body_description {
                                    reference.description = Some(desc.clone());
                                }
                            }
                        }
                    }

                    let mut responses: IndexMap<String, RefOr<ResponseSpec>> = draft
                        .responses
                        .into_iter()
                        .map(|(status, resp)| (status, RefOr::Item(resp)))
                        .collect();

                    // Merge `OpenApiErrors` variants from active middlewares/guards, concrete
                    // `Result<T, E>` return types, enclosing groups (`.errors::<E>()`), handler
                    // `#[openapi(errors(...))]`, and route `.errors::<E>()`, deduplicated by
                    // `(status, error_type, detail)`.
                    let mut error_variants = Vec::new();
                    for doc in resolved_middlewares.all_docs() {
                        error_variants.extend(doc.errors.iter().cloned());
                    }
                    error_variants.extend(draft.error_variants);
                    for builder in &record.overrides.group_errors {
                        error_variants.extend(builder());
                    }
                    if let Some(ann) = annotation {
                        error_variants.extend((ann.errors)());
                    }
                    for builder in &record.overrides.route_errors {
                        error_variants.extend(builder());
                    }
                    for (status, mut err_resp) in
                        crate::errors::build_error_responses(error_variants, &mut schemas)
                    {
                        if let Some(RefOr::Item(existing)) = responses.get(&status) {
                            for (hdr_name, hdr) in &existing.headers {
                                err_resp
                                    .headers
                                    .entry(hdr_name.clone())
                                    .or_insert_with(|| hdr.clone());
                            }
                            for (link_name, link) in &existing.links {
                                err_resp
                                    .links
                                    .entry(link_name.clone())
                                    .or_insert_with(|| link.clone());
                            }
                        }
                        responses.insert(status, RefOr::Item(err_resp));
                    }

                    // Merge responses from `#[openapi(response(...))]` on handler.
                    if let Some(ann) = annotation {
                        for (status, resp) in (ann.responses)(&mut schemas) {
                            responses.insert(status, resp);
                        }
                    }

                    // Merge responses from fluent `.response(...)` / `.response_with(...)` /
                    // `.json_response(...)` / `.media_response(...)` on route.
                    for builder in &record.overrides.responses {
                        let (status, resp) = builder(&mut schemas);
                        responses.insert(status, resp);
                    }

                    // Attach explicit route-level `.response_header(...)` / `.response_header_with(...)`.
                    for builder in &record.overrides.response_headers {
                        let (status, name, header) = builder(&mut schemas);
                        if let RefOr::Item(resp) = responses
                            .entry(status)
                            .or_insert_with(|| RefOr::Item(ResponseSpec::empty("Response")))
                        {
                            resp.headers.insert(name, header);
                        }
                    }

                    // Attach explicit route-level `.response_link(...)` / `.response_link_with(...)`.
                    for builder in &record.overrides.response_links {
                        let (status, name, link) = builder(&mut schemas);
                        if let RefOr::Item(resp) = responses
                            .entry(status)
                            .or_insert_with(|| RefOr::Item(ResponseSpec::empty("Response")))
                        {
                            resp.links.insert(name, link);
                        }
                    }

                    // Resolve tags: group tags + handler tags + route tags (deduplicated, in order).
                    let mut tags: Vec<String> = Vec::new();
                    for tag in &record.overrides.group_tags {
                        push_unique(&mut tags, tag);
                    }
                    if let Some(ann) = annotation {
                        for &tag in ann.tags {
                            push_unique(&mut tags, tag);
                        }
                    }
                    for tag in &record.overrides.route_tags {
                        push_unique(&mut tags, tag);
                    }

                    // Resolve summary, description & externalDocs (route override > #[openapi] / doc comment).
                    let summary = record
                        .overrides
                        .summary
                        .clone()
                        .or_else(|| annotation.and_then(|a| a.summary.map(str::to_owned)));
                    let description = record
                        .overrides
                        .description
                        .clone()
                        .or_else(|| annotation.and_then(|a| a.description.map(str::to_owned)));
                    let external_docs = record
                        .overrides
                        .external_docs
                        .clone()
                        .or_else(|| annotation.and_then(|a| (a.external_docs)()));

                    let deprecated = record
                        .overrides
                        .deprecated
                        .or_else(|| annotation.and_then(|a| a.deprecated.then_some(true)));

                    // Merge middleware-declared responses without overriding explicit handler or
                    // route responses (runs before `resolve_security` so middleware-declared `401`
                    // responses take precedence over the generic `"Unauthenticated"` fallback).
                    for doc in resolved_middlewares.all_docs() {
                        for (status, resp) in &doc.responses {
                            responses
                                .entry(status.clone())
                                .or_insert_with(|| resp.clone());
                        }
                    }

                    // Resolve security requirements.
                    let security = resolve_security(
                        config,
                        record,
                        annotation,
                        &resolved_middlewares,
                        draft.requires_auth,
                        &mut responses,
                    );

                    // Record candidate security schemes declared by active middlewares/guards and
                    // which security scheme names are referenced by this operation.
                    for doc in resolved_middlewares.all_docs() {
                        let declares_security = !doc.security.is_empty();
                        for (name, scheme) in &doc.security_schemes {
                            candidate_security_schemes
                                .entry(name.clone())
                                .and_modify(|(_, requires_ref)| {
                                    if !declares_security {
                                        *requires_ref = false;
                                    }
                                })
                                .or_insert_with(|| (scheme.clone(), declares_security));
                        }
                    }
                    if let Some(reqs) = &security {
                        for req in reqs {
                            for scheme_name in req.keys() {
                                referenced_security_schemes.insert(scheme_name.clone());
                            }
                        }
                    }

                    // Attach middleware response headers (status-specific and cross-cutting
                    // all-response headers such as `X-RateLimit-*` and `Content-Language`). Runs
                    // after `resolve_security` so headers also attach to `401`, and uses
                    // `or_insert` so explicit annotation/route headers take precedence.
                    apply_middleware_response_headers(&resolved_middlewares, &mut responses);

                    // Populate standard JSON / Problem Details error schema on inferred `4xx`/`5xx`
                    // responses that do not already declare a response body.
                    apply_error_response_format(
                        &config.error_response_format,
                        &mut schemas,
                        &mut responses,
                    );

                    // Attach route-level `.response_example(...)` / `.response_named_example(...)`
                    // / `.response_examples(...)` onto inferred or explicit responses.
                    for (status, mutation) in &record.overrides.response_examples {
                        if let Some(RefOr::Item(resp)) = responses.get_mut(status) {
                            match mutation {
                                ExampleMutation::Singular(val) => resp.apply_example(val.clone()),
                                ExampleMutation::Named(name, ex) => {
                                    resp.apply_named_example(name.clone(), ex.clone());
                                }
                            }
                        }
                    }

                    // Resolve unique operationId.
                    let base_op_id = record
                        .overrides
                        .operation_id
                        .clone()
                        .or_else(|| annotation.and_then(|a| a.operation_id.map(str::to_owned)))
                        .unwrap_or_else(|| {
                            default_operation_id(record.handler_name, method, openapi_path)
                        });
                    let operation_id = allocate_unique_id(&base_op_id, &mut used_operation_ids);

                    let servers = resolve_operation_servers(
                        config,
                        record,
                        parsed_domain.as_ref(),
                        inferred_domain_variables,
                    );

                    // Merge callbacks from `#[openapi(callback(...))]` on handler and fluent
                    // `.callback(...)` / `.callback_with(...)` / `.json_callback(...)` on route.
                    let mut callbacks: IndexMap<String, RefOr<CallbackSpec>> = IndexMap::new();
                    if let Some(ann) = annotation {
                        for (name, callback) in (ann.callbacks)(&mut schemas) {
                            merge_callback_spec(&mut callbacks, name, callback);
                        }
                    }
                    for builder in &record.overrides.callbacks {
                        let (name, callback) = builder(&mut schemas);
                        callbacks.insert(name, callback);
                    }

                    // Merge specification extensions (`x-*`): group < handler < route.
                    let mut extensions: IndexMap<String, Value> = IndexMap::new();
                    for (k, v) in &record.overrides.group_extensions {
                        extensions.insert(normalize_extension_key(k), v.clone());
                    }
                    if let Some(ann) = annotation {
                        for (k, v) in (ann.extensions)() {
                            extensions.insert(normalize_extension_key(k), v);
                        }
                    }
                    for (k, v) in &record.overrides.route_extensions {
                        extensions.insert(normalize_extension_key(k), v.clone());
                    }

                    let op = OperationSpec {
                        operation_id: Some(operation_id),
                        summary,
                        description,
                        external_docs,
                        tags,
                        deprecated,
                        parameters,
                        request_body: body,
                        responses,
                        callbacks,
                        security,
                        servers,
                        extensions,
                    };

                    paths
                        .entry(openapi_path.clone())
                        .or_default()
                        .set_method(method, op);
                }
            }
        }
    });

    // Merge explicit path-level metadata (`$ref`, `summary`, `description`, `servers`, shared
    // `parameters`, `extensions`, or manual operations) configured via `OpenApiConfig::path_item*`.
    for (path, factory) in &config.path_items {
        let configured = factory.build(&mut schemas);
        match paths.get_mut(path) {
            Some(existing) => merge_path_item_config(existing, configured),
            None => {
                paths.insert(path.clone(), configured);
            }
        }
    }

    let webhooks: IndexMap<String, PathItem> = config
        .webhooks
        .iter()
        .map(|(name, factory)| (name.clone(), factory.build(&mut schemas)))
        .collect();

    let component_responses: IndexMap<String, RefOr<ResponseSpec>> = config
        .component_responses
        .iter()
        .map(|(name, factory)| (name.clone(), factory.build(&mut schemas)))
        .collect();

    let component_parameters: IndexMap<String, RefOr<ParameterSpec>> = config
        .component_parameters
        .iter()
        .map(|(name, factory)| (name.clone(), factory.build(&mut schemas)))
        .collect();

    let component_request_bodies: IndexMap<String, RefOr<RequestBodySpec>> = config
        .component_request_bodies
        .iter()
        .map(|(name, factory)| (name.clone(), factory.build(&mut schemas)))
        .collect();

    let component_headers: IndexMap<String, RefOr<HeaderSpec>> = config
        .component_headers
        .iter()
        .map(|(name, factory)| (name.clone(), factory.build(&mut schemas)))
        .collect();

    let component_links: IndexMap<String, RefOr<LinkSpec>> = config
        .component_links
        .iter()
        .map(|(name, factory)| (name.clone(), factory.build(&mut schemas)))
        .collect();

    let component_callbacks: IndexMap<String, RefOr<CallbackSpec>> = config
        .component_callbacks
        .iter()
        .map(|(name, factory)| (name.clone(), factory.build(&mut schemas)))
        .collect();

    let component_path_items: IndexMap<String, PathItem> = config
        .component_path_items
        .iter()
        .map(|(name, factory)| (name.clone(), factory.build(&mut schemas)))
        .collect();

    let mut component_schemas = schemas.into_schemas();
    for (name, factory) in &config.component_schemas {
        let mut extra_registry = SchemaRegistry::new();
        let value = factory.build(&mut extra_registry);
        for (nested_name, nested_schema) in extra_registry.into_schemas() {
            component_schemas
                .entry(nested_name)
                .or_insert(nested_schema);
        }
        component_schemas.insert(name.clone(), value);
    }

    let global_security: Vec<IndexMap<String, Vec<String>>> = config
        .global_security
        .iter()
        .cloned()
        .map(SecurityRequirement::into_map)
        .collect();
    for req in &global_security {
        for scheme_name in req.keys() {
            referenced_security_schemes.insert(scheme_name.clone());
        }
    }

    let mut security_schemes = config.security_schemes.clone();
    for (name, (scheme, requires_reference)) in candidate_security_schemes {
        if !requires_reference || referenced_security_schemes.contains(&name) {
            security_schemes.entry(name).or_insert(scheme);
        }
    }

    OpenApiSpec {
        openapi: OPENAPI_VERSION.to_owned(),
        info: Info {
            title: config.title.clone(),
            version: config.version.clone(),
            summary: config.summary.clone(),
            description: config.description.clone(),
            terms_of_service: config.terms_of_service.clone(),
            contact: config.contact.clone(),
            license: config.license.clone(),
            extensions: config.info_extensions.clone(),
        },
        json_schema_dialect: config.json_schema_dialect.clone(),
        servers: config.servers.clone(),
        paths,
        webhooks,
        components: Components {
            schemas: component_schemas,
            responses: component_responses,
            parameters: component_parameters,
            examples: config.component_examples.clone(),
            request_bodies: component_request_bodies,
            headers: component_headers,
            security_schemes,
            links: component_links,
            callbacks: component_callbacks,
            path_items: component_path_items,
            extensions: config.component_extensions.clone(),
        },
        security: global_security,
        tags: config.tags.clone(),
        external_docs: config.external_docs.clone(),
        extensions: config.extensions.clone(),
    }
}

fn merge_callback_spec(
    callbacks: &mut IndexMap<String, RefOr<CallbackSpec>>,
    name: String,
    incoming: RefOr<CallbackSpec>,
) {
    let RefOr::Item(incoming_cb) = incoming else {
        callbacks.insert(name, incoming);
        return;
    };

    if incoming_cb.ref_path.is_some() {
        callbacks.insert(name, RefOr::Item(incoming_cb));
        return;
    }

    match callbacks.get_mut(&name) {
        Some(RefOr::Item(existing)) if existing.ref_path.is_none() => {
            for (expr, item) in incoming_cb.expressions {
                match existing.expressions.get_mut(&expr) {
                    Some(existing_item)
                        if existing_item.ref_path.is_none() && item.ref_path.is_none() =>
                    {
                        merge_path_item(existing_item, item);
                    }
                    _ => {
                        existing.expressions.insert(expr, item);
                    }
                }
            }
            existing.extensions.extend(incoming_cb.extensions);
        }
        _ => {
            callbacks.insert(name, RefOr::Item(incoming_cb));
        }
    }
}

fn merge_path_item_config(target: &mut PathItem, incoming: PathItem) {
    if incoming.ref_path.is_some() {
        target.ref_path = incoming.ref_path;
    }
    if incoming.summary.is_some() {
        target.summary = incoming.summary;
    }
    if incoming.description.is_some() {
        target.description = incoming.description;
    }
    target.servers.extend(incoming.servers);
    target.parameters.extend(incoming.parameters);
    target.extensions.extend(incoming.extensions);
    if target.get.is_none() {
        target.get = incoming.get;
    }
    if target.post.is_none() {
        target.post = incoming.post;
    }
    if target.put.is_none() {
        target.put = incoming.put;
    }
    if target.patch.is_none() {
        target.patch = incoming.patch;
    }
    if target.delete.is_none() {
        target.delete = incoming.delete;
    }
    if target.options.is_none() {
        target.options = incoming.options;
    }
    if target.head.is_none() {
        target.head = incoming.head;
    }
    if target.trace.is_none() {
        target.trace = incoming.trace;
    }
}

fn merge_path_item(target: &mut PathItem, incoming: PathItem) {
    if incoming.summary.is_some() {
        target.summary = incoming.summary;
    }
    if incoming.description.is_some() {
        target.description = incoming.description;
    }
    target.servers.extend(incoming.servers);
    target.parameters.extend(incoming.parameters);
    target.extensions.extend(incoming.extensions);
    if incoming.get.is_some() {
        target.get = incoming.get;
    }
    if incoming.post.is_some() {
        target.post = incoming.post;
    }
    if incoming.put.is_some() {
        target.put = incoming.put;
    }
    if incoming.patch.is_some() {
        target.patch = incoming.patch;
    }
    if incoming.delete.is_some() {
        target.delete = incoming.delete;
    }
    if incoming.options.is_some() {
        target.options = incoming.options;
    }
    if incoming.head.is_some() {
        target.head = incoming.head;
    }
    if incoming.trace.is_some() {
        target.trace = incoming.trace;
    }
}

fn match_route_info<'a>(
    record: &RecordedRoute,
    table_entries: &[&'a RouteInfo],
    matched: &mut HashSet<usize>,
) -> Option<&'a RouteInfo> {
    let mut best: Option<(usize, u8)> = None;

    let expected_handler = record
        .match_handler_name
        .as_deref()
        .unwrap_or(record.handler_name);

    for (idx, info) in table_entries.iter().enumerate() {
        if matched.contains(&idx) {
            continue;
        }
        if info.handler != expected_handler {
            continue;
        }
        if !methods_overlap(&info.methods, &record.methods) {
            continue;
        }

        let score = if info.uri == record.local_uri {
            3
        } else if record.local_uri == "/" || info.uri.ends_with(&record.local_uri) {
            2
        } else {
            1
        };

        if best.is_none_or(|(_, best_score)| score > best_score) {
            best = Some((idx, score));
        }
    }

    if let Some((idx, _)) = best {
        matched.insert(idx);
        Some(table_entries[idx])
    } else {
        None
    }
}

fn methods_overlap(route_methods: &[String], record_methods: &[String]) -> bool {
    if route_methods.iter().any(|m| m.eq_ignore_ascii_case("ANY")) {
        return true;
    }
    record_methods
        .iter()
        .any(|rm| route_methods.iter().any(|tm| tm.eq_ignore_ascii_case(rm)))
}

fn collect_effective_middleware(
    record: &RecordedRoute,
    matched_route: Option<&RouteInfo>,
) -> Vec<String> {
    if let Some(info) = matched_route {
        return info.middleware.clone();
    }
    record
        .local_middleware
        .iter()
        .filter(|mw| {
            !record
                .excluded_middleware
                .iter()
                .any(|ex| mw.as_str() == ex.as_str() || mw.ends_with(ex))
        })
        .cloned()
        .collect()
}

struct EvaluatedMiddlewareDoc {
    security_schemes: IndexMap<String, RefOr<SecuritySchemeSpec>>,
    security: Vec<SecurityRequirement>,
    adds_unauthorized_response: bool,
    parameters: Vec<RefOr<ParameterSpec>>,
    responses: IndexMap<String, RefOr<ResponseSpec>>,
    errors: Vec<OpenApiErrorVariant>,
    all_response_headers: IndexMap<String, RefOr<HeaderSpec>>,
    status_response_headers: Vec<(String, String, RefOr<HeaderSpec>)>,
}

impl EvaluatedMiddlewareDoc {
    fn from_context(ctx: MiddlewareDocContext<'_>) -> Self {
        let adds_unauthorized_response = ctx.should_add_unauthorized_response();
        Self {
            security_schemes: ctx.security_schemes,
            security: ctx.security,
            adds_unauthorized_response,
            parameters: ctx.parameters,
            responses: ctx.responses,
            errors: ctx.errors,
            all_response_headers: ctx.all_response_headers,
            status_response_headers: ctx.status_response_headers,
        }
    }
}

enum ActiveMiddlewareItem<'a> {
    GuardChain {
        middleware_name: &'a str,
        chain: &'a AuthGuardChain,
        guard_docs: Vec<EvaluatedMiddlewareDoc>,
        session_doc: Option<EvaluatedMiddlewareDoc>,
    },
    Single {
        middleware_name: &'a str,
        doc: EvaluatedMiddlewareDoc,
    },
}

struct ResolvedMiddlewares<'a> {
    items: Vec<ActiveMiddlewareItem<'a>>,
    extra_docs: Vec<EvaluatedMiddlewareDoc>,
}

impl ResolvedMiddlewares<'_> {
    fn all_docs(&self) -> Vec<&EvaluatedMiddlewareDoc> {
        let mut docs = Vec::new();
        for item in &self.items {
            match item {
                ActiveMiddlewareItem::GuardChain {
                    guard_docs,
                    session_doc,
                    ..
                } => {
                    docs.extend(guard_docs.iter());
                    if let Some(sdoc) = session_doc {
                        docs.push(sdoc);
                    }
                }
                ActiveMiddlewareItem::Single { doc, .. } => docs.push(doc),
            }
        }
        docs.extend(self.extra_docs.iter());
        docs
    }
}

fn evaluate_doc(
    config: &OpenApiConfig,
    schemas: &mut SchemaRegistry,
    describe: impl FnOnce(&mut MiddlewareDocContext<'_>),
) -> EvaluatedMiddlewareDoc {
    let mut ctx = MiddlewareDocContext::new(config, schemas);
    describe(&mut ctx);
    EvaluatedMiddlewareDoc::from_context(ctx)
}

fn is_suppressed_middleware(mw: &str, record: &RecordedRoute) -> bool {
    record.suppressed_middleware.iter().any(|s| s == mw)
        || (record.disabled_limits.body && matches_short_name(mw, "LimitBody"))
        || (record.disabled_limits.uploads && matches_short_name(mw, "LimitUploads"))
        || (record.disabled_limits.timeout && matches_short_name(mw, "Timeout"))
}

fn resolve_active_middlewares<'a>(
    config: &OpenApiConfig,
    schemas: &mut SchemaRegistry,
    record: &'a RecordedRoute,
    middleware: &'a [String],
) -> ResolvedMiddlewares<'a> {
    let mut chains_by_name: IndexMap<&str, VecDeque<&AuthGuardChain>> = IndexMap::new();
    for chain in &record.auth_chains {
        chains_by_name
            .entry(chain.middleware_name.as_str())
            .or_default()
            .push_back(chain);
    }

    let mut instances_by_name: IndexMap<&str, VecDeque<&MiddlewareInstanceDoc>> = IndexMap::new();
    for (mw_name, doc) in &record.middleware_instances {
        instances_by_name
            .entry(mw_name.as_str())
            .or_default()
            .push_back(doc);
    }

    let session_mw_name = std::any::type_name::<laravel::auth::Authenticate>();
    let mut items = Vec::with_capacity(middleware.len());
    let mut saw_localize = false;
    let mut saw_precognitive = false;

    for mw in middleware {
        if matches_short_name(mw, "LocalizeMiddleware") {
            saw_localize = true;
        }
        if matches_short_name(mw, "HandlePrecognitiveRequests") {
            saw_precognitive = true;
        }
        if is_suppressed_middleware(mw, record) {
            continue;
        }

        if let Some(chain) = chains_by_name
            .get_mut(mw.as_str())
            .and_then(VecDeque::pop_front)
        {
            let guard_docs = chain
                .guards
                .iter()
                .map(|guard_name| {
                    let entries = find_entries_for_guard(guard_name);
                    evaluate_doc(config, schemas, |ctx| {
                        for entry in entries {
                            (entry.describe)(ctx);
                        }
                    })
                })
                .collect();

            let session_doc = chain.session.then(|| {
                let entries = find_entries_for_middleware(session_mw_name);
                evaluate_doc(config, schemas, |ctx| {
                    for entry in entries {
                        (entry.describe)(ctx);
                    }
                })
            });

            items.push(ActiveMiddlewareItem::GuardChain {
                middleware_name: mw.as_str(),
                chain,
                guard_docs,
                session_doc,
            });
        } else if let Some(instance_doc) = instances_by_name
            .get_mut(mw.as_str())
            .and_then(VecDeque::pop_front)
        {
            let doc = evaluate_doc(config, schemas, |ctx| {
                instance_doc.apply(ctx);
            });
            items.push(ActiveMiddlewareItem::Single {
                middleware_name: mw.as_str(),
                doc,
            });
        } else {
            let entries = find_entries_for_middleware(mw);
            let doc = evaluate_doc(config, schemas, |ctx| {
                for entry in entries {
                    (entry.describe)(ctx);
                }
            });
            items.push(ActiveMiddlewareItem::Single {
                middleware_name: mw.as_str(),
                doc,
            });
        }
    }

    let mut extra_docs = Vec::new();
    if record.precognitive && !saw_precognitive {
        extra_docs.push(evaluate_doc(config, schemas, describe_precognitive_requests));
    }
    if config.accept_language && !saw_localize {
        extra_docs.push(evaluate_doc(config, schemas, describe_localize));
    }

    ResolvedMiddlewares { items, extra_docs }
}

fn push_unique_requirement(
    matched_reqs: &mut Vec<IndexMap<String, Vec<String>>>,
    req: &SecurityRequirement,
) {
    let map = req.clone().into_map();
    if !matched_reqs.contains(&map) {
        matched_reqs.push(map);
    }
}

fn resolve_security(
    config: &OpenApiConfig,
    record: &RecordedRoute,
    annotation: Option<&crate::registry::HandlerAnnotation>,
    resolved_middlewares: &ResolvedMiddlewares<'_>,
    requires_auth: bool,
    responses: &mut IndexMap<String, RefOr<ResponseSpec>>,
) -> Option<Vec<IndexMap<String, Vec<String>>>> {
    // 1. Explicit route override (`.public()` or `.security(...)`).
    if let Some(override_sec) = &record.overrides.security {
        let allows_anonymous =
            override_sec.is_empty() || override_sec.iter().any(SecurityRequirement::is_empty);
        if !allows_anonymous {
            responses
                .entry("401".to_owned())
                .or_insert_with(|| RefOr::Item(ResponseSpec::empty("Unauthenticated")));
        }
        return Some(
            override_sec
                .iter()
                .cloned()
                .map(SecurityRequirement::into_map)
                .collect(),
        );
    }

    // 2. Handler `#[openapi(public)]` or `#[openapi(security(...))]`.
    if let Some(ann) = annotation {
        if ann.public {
            return Some(Vec::new());
        }
        if !ann.security.is_empty() {
            responses
                .entry("401".to_owned())
                .or_insert_with(|| RefOr::Item(ResponseSpec::empty("Unauthenticated")));
            return Some(
                ann.security
                    .iter()
                    .map(|s| SecurityRequirement::parse(s).into_map())
                    .collect(),
            );
        }
    }

    // 3. Explicit group override (`.public()` or `.security(...)`).
    if let Some(group_sec) = &record.overrides.group_security {
        let allows_anonymous =
            group_sec.is_empty() || group_sec.iter().any(SecurityRequirement::is_empty);
        if !allows_anonymous {
            responses
                .entry("401".to_owned())
                .or_insert_with(|| RefOr::Item(ResponseSpec::empty("Unauthenticated")));
        }
        return Some(
            group_sec
                .iter()
                .cloned()
                .map(SecurityRequirement::into_map)
                .collect(),
        );
    }

    // 4. Configured `OpenApiConfig` middleware/guard rules (higher precedence) and self-documented
    // `OpenApiMiddleware` descriptors (lower precedence), including inspected `AuthenticateVia`
    // guard chains.
    let mut matched_reqs: Vec<IndexMap<String, Vec<String>>> = Vec::new();
    let mut adds_401 = false;
    let mut has_required_auth = requires_auth;
    let mut has_optional_auth = false;
    let session_mw_name = std::any::type_name::<laravel::auth::Authenticate>();

    for item in &resolved_middlewares.items {
        match item {
            ActiveMiddlewareItem::GuardChain {
                middleware_name,
                chain,
                guard_docs,
                session_doc,
            } => {
                for (idx, (guard_name, guard_doc)) in
                    chain.guards.iter().zip(guard_docs.iter()).enumerate()
                {
                    let mut matched_config_rule = false;
                    for rule in &config.middleware_security {
                        if rule.matches(guard_name) || (idx == 0 && rule.matches(middleware_name)) {
                            matched_config_rule = true;
                            for req in &rule.requirements {
                                push_unique_requirement(&mut matched_reqs, req);
                            }
                            if rule.adds_unauthorized_response && !chain.optional {
                                adds_401 = true;
                            }
                        }
                    }

                    if !matched_config_rule && !guard_doc.security.is_empty() {
                        for req in &guard_doc.security {
                            push_unique_requirement(&mut matched_reqs, req);
                        }
                        if guard_doc.adds_unauthorized_response && !chain.optional {
                            adds_401 = true;
                        }
                    }
                }

                if chain.session {
                    let mut matched_session_rule = false;
                    for rule in &config.middleware_security {
                        if rule.matches(session_mw_name) {
                            matched_session_rule = true;
                            for req in &rule.requirements {
                                push_unique_requirement(&mut matched_reqs, req);
                            }
                            if rule.adds_unauthorized_response && !chain.optional {
                                adds_401 = true;
                            }
                        }
                    }
                    if !matched_session_rule
                        && let Some(sdoc) = session_doc
                        && !sdoc.security.is_empty()
                    {
                        for req in &sdoc.security {
                            push_unique_requirement(&mut matched_reqs, req);
                        }
                        if sdoc.adds_unauthorized_response && !chain.optional {
                            adds_401 = true;
                        }
                    }
                }

                if chain.optional {
                    has_optional_auth = true;
                } else {
                    has_required_auth = true;
                }
            }
            ActiveMiddlewareItem::Single {
                middleware_name,
                doc,
            } => {
                let mut matched_rule = false;
                for rule in &config.middleware_security {
                    if rule.matches(middleware_name) {
                        matched_rule = true;
                        for req in &rule.requirements {
                            push_unique_requirement(&mut matched_reqs, req);
                        }
                        if rule.adds_unauthorized_response {
                            adds_401 = true;
                            has_required_auth = true;
                        }
                    }
                }

                if !matched_rule && !doc.security.is_empty() {
                    matched_rule = true;
                    for req in &doc.security {
                        push_unique_requirement(&mut matched_reqs, req);
                    }
                    if doc.adds_unauthorized_response {
                        adds_401 = true;
                        has_required_auth = true;
                    }
                }

                if !matched_rule && is_authenticate_middleware(middleware_name) {
                    has_required_auth = true;
                }
            }
        }
    }

    if !matched_reqs.is_empty() {
        if adds_401 || has_required_auth {
            responses
                .entry("401".to_owned())
                .or_insert_with(|| RefOr::Item(ResponseSpec::empty("Unauthenticated")));
        } else if has_optional_auth {
            let empty = IndexMap::new();
            if !matched_reqs.contains(&empty) {
                matched_reqs.push(empty);
            }
        }
        return Some(matched_reqs);
    }

    // 5. Fallback auth detection (Authenticated<U> or Laravel's Authenticate / AuthenticateVia middleware).
    if has_required_auth {
        responses
            .entry("401".to_owned())
            .or_insert_with(|| RefOr::Item(ResponseSpec::empty("Unauthenticated")));
        if let Some(default_sec) = &config.default_auth_security {
            return Some(
                default_sec
                    .iter()
                    .cloned()
                    .map(SecurityRequirement::into_map)
                    .collect(),
            );
        }
    } else if has_optional_auth && let Some(default_sec) = &config.default_auth_security {
        let mut reqs: Vec<IndexMap<String, Vec<String>>> = default_sec
            .iter()
            .cloned()
            .map(SecurityRequirement::into_map)
            .collect();
        let empty = IndexMap::new();
        if !reqs.contains(&empty) {
            reqs.push(empty);
        }
        return Some(reqs);
    }

    None
}

fn is_authenticate_middleware(mw: &str) -> bool {
    let trimmed = mw.trim();
    trimmed == "Authenticate"
        || trimmed.ends_with("::Authenticate")
        || trimmed.starts_with("AuthenticateVia<")
        || trimmed.contains("::AuthenticateVia<")
}

fn push_ref_or_parameter_if_absent(
    parameters: &mut Vec<RefOr<ParameterSpec>>,
    param: RefOr<ParameterSpec>,
    omitted_params: &[String],
) {
    match &param {
        RefOr::Item(spec) => {
            if spec.location == ParameterLocation::Path
                && omitted_params.iter().any(|omitted| omitted == &spec.name)
            {
                return;
            }
            let duplicate = parameters.iter().any(|existing| {
                existing.as_item().is_some_and(|existing| {
                    existing.location == spec.location
                        && if spec.location == ParameterLocation::Header {
                            existing.name.eq_ignore_ascii_case(&spec.name)
                        } else {
                            existing.name == spec.name
                        }
                })
            });
            if !duplicate {
                parameters.push(param);
            }
        }
        RefOr::Ref(reference) => {
            let duplicate = parameters.iter().any(|existing| {
                matches!(existing, RefOr::Ref(existing_ref) if existing_ref.ref_path == reference.ref_path)
            });
            if !duplicate {
                parameters.push(param);
            }
        }
    }
}

fn apply_middleware_response_headers(
    resolved_middlewares: &ResolvedMiddlewares<'_>,
    responses: &mut IndexMap<String, RefOr<ResponseSpec>>,
) {
    for doc in resolved_middlewares.all_docs() {
        for (status, name, header) in &doc.status_response_headers {
            if let Some(RefOr::Item(response)) = responses.get_mut(status) {
                response
                    .headers
                    .entry(name.clone())
                    .or_insert_with(|| header.clone());
            }
        }
        for (name, header) in &doc.all_response_headers {
            for entry in responses.values_mut() {
                let RefOr::Item(response) = entry else {
                    continue;
                };
                response
                    .headers
                    .entry(name.clone())
                    .or_insert_with(|| header.clone());
            }
        }
    }
}

fn apply_error_response_format(
    format: &ErrorResponseFormat,
    registry: &mut SchemaRegistry,
    responses: &mut IndexMap<String, RefOr<ResponseSpec>>,
) {
    let (media_type, schema) = match format {
        ErrorResponseFormat::Empty => return,
        ErrorResponseFormat::LaravelJson => {
            if !has_empty_error_response(responses) {
                return;
            }
            ("application/json", registry.error_response_schema())
        }
        ErrorResponseFormat::ProblemJson => {
            if !has_empty_error_response(responses) {
                return;
            }
            (
                "application/problem+json",
                registry.problem_details_schema(),
            )
        }
        ErrorResponseFormat::Custom { media_type, schema } => {
            if !has_empty_error_response(responses) {
                return;
            }
            (media_type.as_str(), schema(registry))
        }
    };

    for (status, entry) in responses.iter_mut() {
        if let RefOr::Item(resp) = entry
            && is_error_status(status)
            && resp.content.is_empty()
        {
            resp.content
                .insert(media_type.to_owned(), MediaTypeSpec::new(schema.clone()));
        }
    }
}

fn has_empty_error_response(responses: &IndexMap<String, RefOr<ResponseSpec>>) -> bool {
    responses.iter().any(|(status, entry)| {
        entry
            .as_item()
            .is_some_and(|resp| is_error_status(status) && resp.content.is_empty())
    })
}

fn is_error_status(status: &str) -> bool {
    status
        .parse::<u16>()
        .is_ok_and(|code| (400..600).contains(&code))
}

#[derive(Clone)]
struct DomainParam {
    name: String,
    column: Option<String>,
}

struct ParsedDomain {
    host_template: String,
    server_url: String,
    explicit_scheme: Option<String>,
    params: Vec<DomainParam>,
}

#[derive(Clone)]
struct UriParam {
    name: String,
    column: Option<String>,
    optional: bool,
}

struct ExpandedPath {
    path: String,
    params: Vec<UriParam>,
    omitted: Vec<String>,
}

fn parse_domain_template(domain: &str) -> Option<ParsedDomain> {
    let trimmed = domain.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }

    let mut normalized = String::with_capacity(trimmed.len());
    let mut params = Vec::new();
    let mut rest = trimmed;

    while let Some(start) = rest.find('{') {
        normalized.push_str(&rest[..start]);
        let after_open = &rest[start + 1..];
        let Some(end) = after_open.find('}') else {
            normalized.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let raw_inner = &after_open[..end];
        let inner = raw_inner.trim_start_matches('*');
        let without_opt = inner.strip_suffix('?').unwrap_or(inner);
        let mut parts = without_opt.splitn(2, ':');
        let name = parts.next().unwrap_or(without_opt);
        let column = parts
            .next()
            .filter(|col| !col.is_empty())
            .map(str::to_owned);
        if name.is_empty() {
            normalized.push('{');
            normalized.push_str(raw_inner);
            normalized.push('}');
        } else {
            normalized.push('{');
            normalized.push_str(name);
            normalized.push('}');
            params.push(DomainParam {
                name: name.to_owned(),
                column,
            });
        }
        rest = &after_open[end + 1..];
    }
    normalized.push_str(rest);

    let (explicit_scheme, host_and_path) = split_url_scheme(&normalized);
    let explicit_scheme = explicit_scheme.map(str::to_owned);
    let host_template = host_and_path
        .split('/')
        .next()
        .unwrap_or(host_and_path)
        .to_owned();
    let server_url = if explicit_scheme.is_some() {
        normalized
    } else {
        format!("https://{normalized}")
    };

    Some(ParsedDomain {
        host_template,
        server_url,
        explicit_scheme,
        params,
    })
}

fn split_url_scheme(url: &str) -> (Option<&str>, &str) {
    if let Some(scheme_end) = url.find("://")
        && !url[..scheme_end].contains('/')
    {
        return (Some(&url[..scheme_end]), &url[scheme_end + 3..]);
    }
    (None, url)
}

fn server_matches_domain(server: &Server, domain: &ParsedDomain) -> bool {
    let trimmed = server.url.trim().trim_end_matches('/');
    let (srv_scheme, rest) = split_url_scheme(trimmed);
    let srv_host = rest.split('/').next().unwrap_or(rest);
    if srv_host != domain.host_template {
        return false;
    }
    if let Some(expected_scheme) = &domain.explicit_scheme {
        srv_scheme.is_some_and(|s| s.eq_ignore_ascii_case(expected_scheme))
    } else {
        true
    }
}

fn extract_domain_server_variables(
    draft: &crate::handler::OperationDraft,
    registry: &mut SchemaRegistry,
    domain_params: &[DomainParam],
) -> IndexMap<String, ServerVariable> {
    let mut variables = IndexMap::new();

    for (idx, param) in domain_params.iter().enumerate() {
        let mut description = None;
        let mut schema = None;

        if let Some(named) = draft
            .parameters
            .iter()
            .find(|p| p.location == ParameterLocation::Path && p.name == param.name)
        {
            description.clone_from(&named.description);
            schema = named
                .schema
                .clone()
                .or_else(|| named.content.values().next().map(|m| m.schema.clone()));
        } else if let Some(binding) = draft
            .model_bindings
            .iter()
            .find(|b| b.parameter == param.name)
        {
            schema = Some(match &param.column {
                Some(col) => binding
                    .resolve_column
                    .and_then(|resolve| resolve(col, registry))
                    .unwrap_or_else(|| json!({ "type": "string" })),
                None => binding.default_schema.clone(),
            });
        } else if let Some(positional) = &draft.positional_path_schemas
            && let Some((pos_schema, _)) = positional.get(idx)
        {
            schema = Some(pos_schema.clone());
        }

        let var = server_variable_from_schema(
            &param.name,
            schema.as_ref(),
            description,
            registry.schemas(),
        );
        variables.entry(param.name.clone()).or_insert(var);
    }

    variables
}

fn server_variable_from_schema(
    name: &str,
    schema: Option<&Value>,
    param_description: Option<String>,
    component_schemas: &IndexMap<String, Value>,
) -> ServerVariable {
    let unwrapped = schema.map(unwrap_nullable_any_of);
    let target = unwrapped
        .and_then(|s| s.get("$ref"))
        .and_then(Value::as_str)
        .and_then(|r| r.strip_prefix("#/components/schemas/"))
        .and_then(|key| component_schemas.get(key));

    let enum_values: Vec<String> = lookup_schema_field(unwrapped, target, "enum")
        .and_then(Value::as_array)
        .map_or_else(
            || {
                lookup_schema_field(unwrapped, target, "oneOf")
                    .and_then(Value::as_array)
                    .map_or_default(|branches| {
                        branches
                            .iter()
                            .filter_map(|b| b.get("const").and_then(json_scalar_to_string))
                            .collect()
                    })
            },
            |arr| arr.iter().filter_map(json_scalar_to_string).collect(),
        );

    let schema_default =
        lookup_schema_field(unwrapped, target, "default").and_then(json_scalar_to_string);

    let default = if enum_values.is_empty() {
        schema_default.unwrap_or_else(|| name.to_owned())
    } else {
        match schema_default {
            Some(d) if enum_values.contains(&d) => d,
            _ => enum_values[0].clone(),
        }
    };

    let description = param_description.or_else(|| {
        lookup_schema_field(unwrapped, target, "description")
            .and_then(Value::as_str)
            .map(str::to_owned)
    });

    ServerVariable {
        enum_values,
        default,
        description,
        extensions: IndexMap::new(),
    }
}

fn unwrap_nullable_any_of(schema: &Value) -> &Value {
    if let Some(any_of) = schema.get("anyOf").and_then(Value::as_array) {
        let non_null: Vec<&Value> = any_of
            .iter()
            .filter(|v| v.get("type").and_then(Value::as_str) != Some("null"))
            .collect();
        if non_null.len() == 1 {
            return non_null[0];
        }
    }
    schema
}

fn lookup_schema_field<'a>(
    inline: Option<&'a Value>,
    target: Option<&'a Value>,
    field: &str,
) -> Option<&'a Value> {
    inline
        .and_then(|s| s.get(field))
        .or_else(|| target.and_then(|s| s.get(field)))
}

fn json_scalar_to_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn resolve_operation_servers(
    config: &OpenApiConfig,
    record: &RecordedRoute,
    parsed_domain: Option<&ParsedDomain>,
    inferred_domain_variables: IndexMap<String, ServerVariable>,
) -> Vec<Server> {
    if !record.overrides.route_servers.is_empty() {
        return record.overrides.route_servers.clone();
    }
    if !record.overrides.group_servers.is_empty() {
        return record.overrides.group_servers.clone();
    }
    let Some(domain) = parsed_domain else {
        return Vec::new();
    };

    let mut matched: Vec<Server> = config
        .servers
        .iter()
        .filter(|srv| server_matches_domain(srv, domain))
        .cloned()
        .collect();

    if !matched.is_empty() {
        for srv in &mut matched {
            for (name, var) in &inferred_domain_variables {
                srv.variables
                    .entry(name.clone())
                    .or_insert_with(|| var.clone());
            }
        }
        return matched;
    }

    vec![Server {
        url: domain.server_url.clone(),
        description: None,
        variables: inferred_domain_variables,
        extensions: IndexMap::new(),
    }]
}

/// Expand trailing optional segments (such as `/archive/{year?}/{month?}`) into concrete OpenAPI
/// paths (`/archive`, `/archive/{year}`, `/archive/{year}/{month}`), matching Laravel's route
/// matcher.
fn expand_optional_openapi_paths(uri: &str) -> Vec<ExpandedPath> {
    let raw_segments: Vec<&str> = uri
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();

    let mut normalized_segments: Vec<(String, Option<UriParam>)> =
        Vec::with_capacity(raw_segments.len());
    let mut first_optional: Option<usize> = None;

    for (idx, segment) in raw_segments.iter().enumerate() {
        if let Some(inner) = segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            let inner = inner.trim_start_matches('*');
            let (without_opt, optional) = match inner.strip_suffix('?') {
                Some(stripped) => (stripped, true),
                None => (inner, false),
            };
            let mut parts = without_opt.splitn(2, ':');
            let name = parts.next().unwrap_or(without_opt);
            let column = parts
                .next()
                .filter(|col| !col.is_empty())
                .map(str::to_owned);
            if optional && first_optional.is_none() {
                first_optional = Some(idx);
            }
            normalized_segments.push((
                format!("{{{name}}}"),
                Some(UriParam {
                    name: name.to_owned(),
                    column,
                    optional,
                }),
            ));
        } else {
            normalized_segments.push(((*segment).to_owned(), None));
        }
    }

    let min_len = first_optional.unwrap_or(normalized_segments.len());
    let mut expanded = Vec::with_capacity(normalized_segments.len() - min_len + 1);

    for len in min_len..=normalized_segments.len() {
        let joined: String = normalized_segments[..len]
            .iter()
            .map(|(seg, _)| seg.as_str())
            .collect::<Vec<_>>()
            .join("/");
        let path = if joined.is_empty() {
            "/".to_owned()
        } else {
            format!("/{joined}")
        };
        let params: Vec<UriParam> = normalized_segments[..len]
            .iter()
            .filter_map(|(_, param)| param.clone())
            .collect();
        let omitted: Vec<String> = normalized_segments[len..]
            .iter()
            .filter_map(|(_, param)| param.as_ref().map(|p| p.name.clone()))
            .collect();
        expanded.push(ExpandedPath {
            path,
            params,
            omitted,
        });
    }

    expanded
}

fn strip_null_type(mut schema: serde_json::Value) -> serde_json::Value {
    if let Some(obj) = schema.as_object_mut()
        && let Some(serde_json::Value::Array(types)) = obj.get_mut("type")
    {
        types.retain(|t| t != "null");
        if types.len() == 1
            && let Some(single) = types.pop()
        {
            obj.insert("type".to_owned(), single);
        }
    }
    schema
}

fn apply_path_parameters(
    draft: &mut crate::handler::OperationDraft,
    registry: &mut SchemaRegistry,
    domain_params: &[DomainParam],
    uri_params: &[UriParam],
    omitted_params: &[String],
) {
    // Domain parameters are part of the host template, not the OpenAPI URI path template, and
    // omitted trailing optional segments do not exist on this expanded path variant.
    if !domain_params.is_empty() || !omitted_params.is_empty() {
        draft.parameters.retain(|p| {
            if p.location != ParameterLocation::Path {
                return true;
            }
            if omitted_params.iter().any(|o| o == &p.name) {
                return false;
            }
            let in_uri = uri_params.iter().any(|u| u.name == p.name);
            let in_domain = domain_params.iter().any(|d| d.name == p.name);
            in_uri || !in_domain
        });
    }

    // Present path parameters are always non-null strings/scalars in the concrete path template.
    for p in &mut draft.parameters {
        if p.location == ParameterLocation::Path {
            p.required = true;
            if let Some(schema) = p.schema.take() {
                p.schema = Some(strip_null_type(schema));
            }
        }
    }

    // Resolve bound route models (`post: Post` and `Bound<Post>`), honoring `{param:column}`
    // custom key overrides (e.g. `/blog/{post:slug}` -> `Post::slug` schema) when present.
    let model_bindings = std::mem::take(&mut draft.model_bindings);
    let mut matched_bindings: HashSet<usize> = HashSet::new();
    for param in uri_params {
        if let Some((idx, binding)) = model_bindings
            .iter()
            .enumerate()
            .find(|(_, b)| b.parameter == param.name)
        {
            matched_bindings.insert(idx);
            if !draft
                .parameters
                .iter()
                .any(|p| p.location == ParameterLocation::Path && p.name == param.name)
            {
                let schema = match &param.column {
                    Some(col) => binding
                        .resolve_column
                        .and_then(|resolve| resolve(col, registry))
                        .unwrap_or_else(|| json!({ "type": "string" })),
                    None => binding.default_schema.clone(),
                };
                draft.parameters.push(ParameterSpec::path(
                    param.name.clone(),
                    strip_null_type(schema),
                ));
            }
        }
    }
    for (idx, binding) in model_bindings.into_iter().enumerate() {
        if matched_bindings.contains(&idx)
            || omitted_params.iter().any(|o| o == &binding.parameter)
            || domain_params.iter().any(|d| d.name == binding.parameter)
        {
            continue;
        }
        if !draft
            .parameters
            .iter()
            .any(|p| p.location == ParameterLocation::Path && p.name == binding.parameter)
        {
            draft.parameters.push(ParameterSpec::path(
                binding.parameter,
                strip_null_type(binding.default_schema),
            ));
        }
    }

    if let Some(positional) = draft.positional_path_schemas.take() {
        let domain_offset = domain_params.len();
        for (idx, param) in uri_params.iter().enumerate() {
            if draft
                .parameters
                .iter()
                .any(|p| p.location == ParameterLocation::Path && p.name == param.name)
            {
                continue;
            }
            let (schema, _pos_required) = positional
                .get(domain_offset + idx)
                .cloned()
                .unwrap_or_else(|| (json!({ "type": "string" }), !param.optional));
            draft
                .parameters
                .push(ParameterSpec::path(param.name.clone(), schema));
        }
    }

    for param in uri_params {
        if !draft
            .parameters
            .iter()
            .any(|p| p.location == ParameterLocation::Path && p.name == param.name)
        {
            draft.parameters.push(ParameterSpec::path(
                param.name.clone(),
                json!({ "type": "string" }),
            ));
        }
    }
}

fn upsert_parameter(
    parameters: &mut Vec<RefOr<ParameterSpec>>,
    param: RefOr<ParameterSpec>,
    omitted_params: &[String],
) {
    match param {
        RefOr::Ref(reference) => {
            if let Some(existing) = parameters.iter_mut().find(|existing| {
                existing
                    .as_reference()
                    .is_some_and(|r| r.ref_path == reference.ref_path)
            }) {
                *existing = RefOr::Ref(reference);
            } else {
                parameters.push(RefOr::Ref(reference));
            }
        }
        RefOr::Item(mut param) => {
            if param.location == ParameterLocation::Path {
                if omitted_params.iter().any(|o| o == &param.name) {
                    return;
                }
                param.required = true;
                if let Some(schema) = param.schema.take() {
                    param.schema = Some(strip_null_type(schema));
                }
            }

            if let Some(existing) = parameters.iter_mut().find(|existing| {
                existing.as_item().is_some_and(|existing| {
                    existing.location == param.location
                        && if param.location == ParameterLocation::Header {
                            existing.name.eq_ignore_ascii_case(&param.name)
                        } else {
                            existing.name == param.name
                        }
                })
            }) {
                *existing = RefOr::Item(param);
            } else {
                parameters.push(RefOr::Item(param));
            }
        }
    }
}

fn default_operation_id(handler_name: &str, method: &str, path: &str) -> String {
    if !handler_name.is_empty() && !handler_name.contains("{{closure}}") {
        let parts: Vec<&str> = handler_name.split("::").collect();
        let trimmed = if let Some(pos) = parts.iter().rposition(|p| *p == "handlers") {
            &parts[pos + 1..]
        } else if parts.len() >= 2 {
            &parts[parts.len() - 2..]
        } else {
            &parts[..]
        };
        if !trimmed.is_empty() {
            return trimmed.join(".");
        }
    }
    let clean_path = path
        .trim_matches('/')
        .replace('/', "_")
        .replace(['{', '}'], "");
    if clean_path.is_empty() {
        method.to_owned()
    } else {
        format!("{method}_{clean_path}")
    }
}

fn allocate_unique_id(base: &str, used: &mut HashSet<String>) -> String {
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}_{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

fn push_unique(list: &mut Vec<String>, item: &str) {
    if !list.iter().any(|existing| existing == item) {
        list.push(item.to_owned());
    }
}

fn is_openapi_method(method: &str) -> bool {
    matches!(
        method.to_ascii_lowercase().as_str(),
        "get" | "post" | "put" | "patch" | "delete" | "options" | "head" | "trace"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_domain_templates_and_schemes() {
        let simple = parse_domain_template("{account}.example.com").unwrap();
        assert_eq!(simple.server_url, "https://{account}.example.com");
        assert_eq!(simple.host_template, "{account}.example.com");
        assert!(simple.explicit_scheme.is_none());
        assert_eq!(simple.params.len(), 1);
        assert_eq!(simple.params[0].name, "account");
        assert_eq!(simple.params[0].column, None);

        let keyed = parse_domain_template("{account:slug}.{region?}.example.com/").unwrap();
        assert_eq!(keyed.server_url, "https://{account}.{region}.example.com");
        assert_eq!(keyed.host_template, "{account}.{region}.example.com");
        assert_eq!(keyed.params.len(), 2);
        assert_eq!(keyed.params[0].name, "account");
        assert_eq!(keyed.params[0].column.as_deref(), Some("slug"));
        assert_eq!(keyed.params[1].name, "region");
        assert_eq!(keyed.params[1].column, None);

        let with_scheme = parse_domain_template("http://{account}.localhost:8000").unwrap();
        assert_eq!(with_scheme.server_url, "http://{account}.localhost:8000");
        assert_eq!(with_scheme.host_template, "{account}.localhost:8000");
        assert_eq!(with_scheme.explicit_scheme.as_deref(), Some("http"));
        assert_eq!(with_scheme.params.len(), 1);

        let static_host = parse_domain_template("admin.example.com").unwrap();
        assert_eq!(static_host.server_url, "https://admin.example.com");
        assert_eq!(static_host.host_template, "admin.example.com");
        assert!(static_host.params.is_empty());

        let templated_scheme = parse_domain_template("{scheme}://{account}.example.com").unwrap();
        assert_eq!(
            templated_scheme.server_url,
            "{scheme}://{account}.example.com"
        );
        assert_eq!(templated_scheme.host_template, "{account}.example.com");
        assert_eq!(templated_scheme.params.len(), 2);
        assert_eq!(templated_scheme.params[0].name, "scheme");
        assert_eq!(templated_scheme.params[1].name, "account");

        assert!(parse_domain_template("   ").is_none());
    }
}
