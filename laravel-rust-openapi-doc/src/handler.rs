//! Compile-time handler introspection traits (`OpenApiHandler`, `OpenApiInput`, `OpenApiOutput`).

use std::any::TypeId;
use std::future::Future;

use indexmap::IndexMap;
use laravel::auth::{
    Auth, Authenticatable, Authenticated, EmailVerification, MustVerifyEmail, Passwords,
};
use laravel::axum::Form;
use laravel::axum::response::AppendHeaders;
use laravel::config::Section;
use laravel::container::Inject;
use laravel::http::{
    Created, Download, File, HeaderMap, Json, JsonStream, NoContent, Query, QueryInput, Redirect,
    Request, RequestId, Response, StatusCode, Streamed, sse::EventStream,
};
#[cfg(feature = "inertia")]
use laravel::inertia::{Inertia, Page};
use laravel::routing::{Bound, Params, RouteModel};
use laravel::session::Session;
use laravel::storage::FileResponse;
use laravel::validation::{Valid, ValidRequest, ValidatesRequest};
use laravel::view::{Html, View};
use serde_json::{Value, json};

use crate::errors::{OpenApiErrorVariant, PROBLEM_JSON_MEDIA_TYPE, find_error_variants};
use crate::schema::{OpenApiSchema, SchemaRegistry};
use crate::spec::{MediaTypeSpec, ParameterLocation, ParameterSpec, RequestBodySpec, ResponseSpec};

/// A route-model binding extracted by a handler (`post: Post` or `Bound<Post>`).
///
/// Stored on [`OperationDraft`] so the spec builder can resolve custom `{param:column}` route
/// keys (such as `/blog/{post:slug}`) against the model's field schemas while falling back to
/// `RouteModel::Key` when no `:column` override is present.
#[derive(Debug, Clone)]
pub struct ModelBinding {
    /// Default route parameter name (`<M as RouteModel>::PARAMETER`, e.g. `"post"`).
    pub parameter: String,
    /// Schema for the model's default route key (`<M as RouteModel>::Key`).
    pub default_schema: Value,
    /// Optional resolver for `{param:column}` overrides (maps field name to JSON Schema).
    pub resolve_column: Option<fn(&str, &mut SchemaRegistry) -> Option<Value>>,
}

/// Intermediate operation description produced by inspecting a handler's Rust signature.
#[derive(Debug, Default)]
pub struct OperationDraft {
    /// Request body inferred from `Valid<T>`, `ValidRequest<T>`, or `Json<T>`.
    pub body: Option<RequestBodySpec>,
    /// Named parameters inferred from `Query<T>` or struct `Params<Struct>`.
    pub parameters: Vec<ParameterSpec>,
    /// Route-model bindings inferred from direct model extractors (`post: Post`) or `Bound<M>`.
    pub model_bindings: Vec<ModelBinding>,
    /// Positional path schemas inferred from scalar `Params<T>` or tuple `Params<(A, B)>`.
    pub positional_path_schemas: Option<Vec<(Value, bool)>>,
    /// Responses inferred from extractors (400/401/404/422) and handler return type (200/201/204).
    pub responses: IndexMap<String, ResponseSpec>,
    /// Structured error variants inferred from concrete `Result<T, E>` return types whose `E`
    /// derives `OpenApiErrors`.
    pub error_variants: Vec<OpenApiErrorVariant>,
    /// Whether any extractor requires authentication (e.g. `Authenticated<U>`).
    pub requires_auth: bool,
}

impl OperationDraft {
    /// Set a request body from `T` (`multipart/form-data` with inferred/declared property
    /// encodings when `T` contains uploaded files, or `application/json` otherwise).
    pub fn json_body<T: OpenApiSchema>(&mut self, registry: &mut SchemaRegistry) {
        if T::has_file_uploads() {
            self.multipart_body::<T>(registry);
        } else {
            self.body("application/json", T::schema_ref(registry), true);
        }
    }

    /// Set a `multipart/form-data` request body from `T`, attaching any inferred or declared
    /// [`OpenApiSchema::property_encodings`].
    pub fn multipart_body<T: OpenApiSchema>(&mut self, registry: &mut SchemaRegistry) {
        let schema = T::schema_ref(registry);
        let encoding = T::property_encodings(registry);
        self.body_with_media(
            "multipart/form-data",
            MediaTypeSpec::new(schema).encodings(encoding),
            true,
        );
    }

    /// Set an `application/x-www-form-urlencoded` request body from `T`, attaching any inferred
    /// or declared [`OpenApiSchema::property_encodings`].
    pub fn form_body<T: OpenApiSchema>(&mut self, registry: &mut SchemaRegistry) {
        let schema = T::schema_ref(registry);
        let encoding = T::property_encodings(registry);
        self.body_with_media(
            "application/x-www-form-urlencoded",
            MediaTypeSpec::new(schema).encodings(encoding),
            true,
        );
    }

    /// Set a request body with an explicit media type and schema.
    pub fn body(&mut self, media_type: &str, schema: Value, required: bool) {
        self.body_with_media(media_type, MediaTypeSpec::new(schema), required);
    }

    /// Set a request body with an explicit media type and [`MediaTypeSpec`].
    pub fn body_with_media(&mut self, media_type: &str, media: MediaTypeSpec, required: bool) {
        self.body = Some(RequestBodySpec::from_media(media_type, media).required(required));
    }

    /// Add a parameter if one with the same location and name does not already exist.
    pub fn parameter(&mut self, param: ParameterSpec) {
        let duplicate = self.parameters.iter().any(|existing| {
            existing.location == param.location
                && if param.location == ParameterLocation::Header {
                    existing.name.eq_ignore_ascii_case(&param.name)
                } else {
                    existing.name == param.name
                }
        });
        if !duplicate {
            self.parameters.push(param);
        }
    }

    /// Insert or replace a response for a status code (e.g. `"200"`, `"422"`).
    pub fn response(&mut self, status: impl Into<String>, response: ResponseSpec) {
        self.responses.insert(status.into(), response);
    }

    /// Insert a response only if that status code is not already present.
    pub fn response_if_absent(&mut self, status: impl Into<String>, response: ResponseSpec) {
        self.responses.entry(status.into()).or_insert(response);
    }

    /// Insert a JSON response for a status code, along with any implicit query parameters
    /// declared by `T` (such as `?page` for `Paginator<T>` and `?cursor` for `CursorPaginator<T>`).
    pub fn json_response<T: OpenApiSchema>(
        &mut self,
        registry: &mut SchemaRegistry,
        status: impl Into<String>,
        description: impl Into<String>,
    ) {
        for param in T::implicit_query_parameters() {
            self.parameter(param);
        }
        let schema = T::schema_ref(registry);
        self.response(status, ResponseSpec::json(description, schema));
    }

    /// Record a route-model binding (`Bound<M>`) using `M::Key` by default and resolving any
    /// `{param:column}` override via registered [`OpenApiSchema::field_schema`] metadata when available.
    pub fn route_model<M>(&mut self, registry: &mut SchemaRegistry)
    where
        M: RouteModel,
        M::Key: OpenApiSchema,
    {
        self.push_model_binding(
            M::PARAMETER,
            <M::Key as OpenApiSchema>::schema_ref(registry),
            crate::registry::find_model_field_lookup(TypeId::of::<M>()),
        );
    }

    /// Record a route-model binding for a type `M` that implements both [`RouteModel`] and
    /// [`OpenApiSchema`] (used by direct `post: Post` model extractors).
    pub fn route_model_with_fields<M>(&mut self, registry: &mut SchemaRegistry)
    where
        M: RouteModel + OpenApiSchema,
        M::Key: OpenApiSchema,
    {
        self.push_model_binding(
            M::PARAMETER,
            <M::Key as OpenApiSchema>::schema_ref(registry),
            Some(<M as OpenApiSchema>::field_schema),
        );
    }

    fn push_model_binding(
        &mut self,
        parameter: &str,
        default_schema: Value,
        resolve_column: Option<fn(&str, &mut SchemaRegistry) -> Option<Value>>,
    ) {
        if !self
            .model_bindings
            .iter()
            .any(|existing| existing.parameter == parameter)
        {
            self.model_bindings.push(ModelBinding {
                parameter: parameter.to_owned(),
                default_schema,
                resolve_column,
            });
        }
        self.response_if_absent("404", ResponseSpec::empty("Model not found"));
    }
}

/// Describes how a handler extractor contributes to an OpenAPI operation.
///
/// Built-in implementations cover `Valid<T>`, `ValidRequest<T>`, `Json<T>`, `Form<T>`, `Query<T>`,
/// `Params<T>`, `Bound<M>`, `Authenticated<U>`, `Option<Authenticated<U>>`, `Auth<U>`,
/// `EmailVerification<U>`, `Passwords<U>`, `Inject<T>`, `Section<T>`, `RequestId`, `Session`,
/// `Request`, and (with the `inertia` feature) `Inertia` / `Option<Inertia>`. Structs marked
/// `#[model]` (or `#[openapi(model)]`) with `#[derive(OpenApiSchema)]` also implement this trait
/// automatically for direct model route binding (`post: Post`).
///
/// Implement this trait on custom extractors so handlers taking them work seamlessly inside
/// `route.openapi().group(...)`.
#[diagnostic::on_unimplemented(
    message = "extractor `{Self}` does not implement `OpenApiInput`",
    label = "cannot document extractor `{Self}`",
    note = "implement `OpenApiInput` for `{Self}`, or derive `OpenApiSchema` on the inner type"
)]
pub trait OpenApiInput {
    /// Contribute parameters, request body, or error responses to `op`.
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry);
}

impl<T: OpenApiSchema + ValidatesRequest> OpenApiInput for Valid<T> {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        op.json_body::<T>(registry);
        op.response_if_absent("400", ResponseSpec::empty("Malformed request body"));
        if T::REQUIRES_AUTH {
            op.requires_auth = true;
            op.response_if_absent("401", ResponseSpec::empty("Unauthenticated"));
        }
        if T::REQUIRES_AUTHORIZATION {
            op.response_if_absent("403", ResponseSpec::empty("Forbidden"));
        }
        let err_schema = registry.validation_error_schema();
        op.response_if_absent(
            "422",
            ResponseSpec::media("Validation failed", PROBLEM_JSON_MEDIA_TYPE, err_schema),
        );
    }
}

impl<T: OpenApiSchema + ValidatesRequest> OpenApiInput for ValidRequest<T> {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        <Valid<T> as OpenApiInput>::describe(op, registry);
    }
}

impl<T: OpenApiSchema> OpenApiInput for Json<T> {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        op.json_body::<T>(registry);
        op.response_if_absent("400", ResponseSpec::empty("Malformed JSON"));
        op.response_if_absent("415", ResponseSpec::empty("Unsupported media type"));
        op.response_if_absent("422", ResponseSpec::empty("Invalid JSON payload"));
    }
}

impl<T: OpenApiSchema> OpenApiInput for Form<T> {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        op.form_body::<T>(registry);
        op.response_if_absent("400", ResponseSpec::empty("Malformed form payload"));
        op.response_if_absent("415", ResponseSpec::empty("Unsupported media type"));
        op.response_if_absent("422", ResponseSpec::empty("Invalid form payload"));
    }
}

impl<T: OpenApiSchema + QueryInput> OpenApiInput for Query<T> {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        let params = T::as_parameters(registry, ParameterLocation::Query);
        let has_required = params.iter().any(|p| p.required);
        for param in params {
            op.parameter(param);
        }
        if has_required {
            op.response_if_absent(
                "400",
                ResponseSpec::empty("Invalid or missing query parameter"),
            );
        }
    }
}

impl<T: OpenApiSchema> OpenApiInput for Params<T> {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        if let Some(positional) = T::as_positional_path_schemas(registry) {
            op.positional_path_schemas = Some(positional);
        } else {
            for param in T::as_parameters(registry, ParameterLocation::Path) {
                op.parameter(param);
            }
        }
        op.response_if_absent("404", ResponseSpec::empty("Resource not found"));
    }
}

impl<M> OpenApiInput for Bound<M>
where
    M: RouteModel,
    M::Key: OpenApiSchema,
{
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        op.route_model::<M>(registry);
    }
}

impl<U: Authenticatable> OpenApiInput for Authenticated<U> {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.requires_auth = true;
        op.response_if_absent("401", ResponseSpec::empty("Unauthenticated"));
    }
}

/// Optional authentication (`Option<Authenticated<U>>`) allows guest requests and therefore does
/// not require authentication or infer a `401` response.
impl<U: Authenticatable> OpenApiInput for Option<Authenticated<U>> {
    fn describe(_op: &mut OperationDraft, _registry: &mut SchemaRegistry) {}
}

impl<U: Authenticatable> OpenApiInput for Auth<U> {
    fn describe(_op: &mut OperationDraft, _registry: &mut SchemaRegistry) {}
}

impl<U: MustVerifyEmail> OpenApiInput for EmailVerification<U> {
    fn describe(_op: &mut OperationDraft, _registry: &mut SchemaRegistry) {}
}

impl<U: Authenticatable> OpenApiInput for Passwords<U> {
    fn describe(_op: &mut OperationDraft, _registry: &mut SchemaRegistry) {}
}

#[cfg(feature = "inertia")]
impl OpenApiInput for Inertia {
    fn describe(_op: &mut OperationDraft, _registry: &mut SchemaRegistry) {}
}

#[cfg(feature = "inertia")]
impl OpenApiInput for Option<Inertia> {
    fn describe(_op: &mut OperationDraft, _registry: &mut SchemaRegistry) {}
}

impl<T: ?Sized> OpenApiInput for Inject<T> {
    fn describe(_op: &mut OperationDraft, _registry: &mut SchemaRegistry) {}
}

impl<T> OpenApiInput for Section<T> {
    fn describe(_op: &mut OperationDraft, _registry: &mut SchemaRegistry) {}
}

impl OpenApiInput for RequestId {
    fn describe(_op: &mut OperationDraft, _registry: &mut SchemaRegistry) {}
}

impl OpenApiInput for Session {
    fn describe(_op: &mut OperationDraft, _registry: &mut SchemaRegistry) {}
}

impl OpenApiInput for Request {
    fn describe(_op: &mut OperationDraft, _registry: &mut SchemaRegistry) {}
}

/// Describes how a handler return type contributes to an OpenAPI operation's responses.
///
/// Built-in implementations cover `Json<T>`, `Created<T>`, `NoContent`, `()`, `Result<T, E>`,
/// `String`, `&'static str`, `Html`, `View`, `EventStream`, `JsonStream`, `Redirect`, `File`,
/// `FileResponse`, `Download`, `Streamed`, `Response`, `StatusCode`, `HeaderMap`, `[(K, V); N]`,
/// `(StatusCode, T)`, header/status tuple combinations (`([(K, V); N], T)`,
/// `(StatusCode, [(K, V); N], T)`, `(HeaderMap, T)`, `(StatusCode, HeaderMap, T)`,
/// `(AppendHeaders<I>, T)`, `(StatusCode, AppendHeaders<I>, T)`), and (with the `inertia` feature)
/// `laravel::inertia::Page`.
#[diagnostic::on_unimplemented(
    message = "response type `{Self}` does not implement `OpenApiOutput`",
    label = "cannot document return type `{Self}`",
    note = "return a supported response (`Json<T>`, `Created<T>`, `NoContent`, `laravel::Result<T>`, etc.) and derive `OpenApiSchema` on `T`"
)]
pub trait OpenApiOutput {
    /// Add response definitions to `op`.
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry);
}

impl<T: OpenApiSchema> OpenApiOutput for Json<T> {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        op.json_response::<T>(registry, "200", "OK");
    }
}

impl<T: OpenApiSchema> OpenApiOutput for Created<T> {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        op.json_response::<T>(registry, "201", "Created");
    }
}

impl OpenApiOutput for NoContent {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response("204", ResponseSpec::empty("No Content"));
    }
}

impl OpenApiOutput for () {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response("200", ResponseSpec::empty("OK"));
    }
}

impl<T: OpenApiOutput, E: 'static> OpenApiOutput for Result<T, E> {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        T::describe(op, registry);
        if let Some(variants) = find_error_variants(TypeId::of::<E>()) {
            op.error_variants.extend(variants);
        }
    }
}

impl OpenApiOutput for String {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response(
            "200",
            ResponseSpec::media("OK", "text/plain", json!({ "type": "string" })),
        );
    }
}

impl OpenApiOutput for &'static str {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        String::describe(op, registry);
    }
}

impl OpenApiOutput for Html {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response(
            "200",
            ResponseSpec::media("HTML response", "text/html", json!({ "type": "string" })),
        );
    }
}

impl OpenApiOutput for View {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response(
            "200",
            ResponseSpec::media("HTML view", "text/html", json!({ "type": "string" })),
        );
    }
}

#[cfg(feature = "inertia")]
impl OpenApiOutput for Page {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        let mut response =
            ResponseSpec::media("Inertia page", "text/html", json!({ "type": "string" }));
        response.content.insert(
            "application/json".to_owned(),
            MediaTypeSpec::new(json!({ "type": "object" })),
        );
        op.response("200", response);
    }
}

impl OpenApiOutput for EventStream {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response(
            "200",
            ResponseSpec::media(
                "Server-sent events",
                "text/event-stream",
                json!({ "type": "string" }),
            ),
        );
    }
}

impl OpenApiOutput for JsonStream {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response(
            "200",
            ResponseSpec::json(
                "Streaming JSON response",
                json!({ "type": "array", "items": {} }),
            ),
        );
    }
}

impl OpenApiOutput for Redirect {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response("302", ResponseSpec::empty("Redirect"));
    }
}

impl OpenApiOutput for File {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response(
            "200",
            ResponseSpec::media(
                "File response",
                "application/octet-stream",
                json!({ "type": "string", "contentMediaType": "application/octet-stream" }),
            ),
        );
    }
}

impl OpenApiOutput for FileResponse {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response(
            "200",
            ResponseSpec::media(
                "File response",
                "application/octet-stream",
                json!({ "type": "string", "contentMediaType": "application/octet-stream" }),
            ),
        );
    }
}

impl OpenApiOutput for Download {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response(
            "200",
            ResponseSpec::media(
                "File download",
                "application/octet-stream",
                json!({ "type": "string", "contentMediaType": "application/octet-stream" }),
            ),
        );
    }
}

impl OpenApiOutput for Streamed {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response(
            "200",
            ResponseSpec::media(
                "Streamed response",
                "application/octet-stream",
                json!({ "type": "string", "contentMediaType": "application/octet-stream" }),
            ),
        );
    }
}

impl OpenApiOutput for Response {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response_if_absent("200", ResponseSpec::empty("Response"));
    }
}

impl OpenApiOutput for StatusCode {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response_if_absent("200", ResponseSpec::empty("Response"));
    }
}

impl OpenApiOutput for HeaderMap {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response_if_absent("200", ResponseSpec::empty("Response"));
    }
}

impl<K, V, const N: usize> OpenApiOutput for [(K, V); N] {
    fn describe(op: &mut OperationDraft, _registry: &mut SchemaRegistry) {
        op.response_if_absent("200", ResponseSpec::empty("Response"));
    }
}

impl<T: OpenApiOutput> OpenApiOutput for (StatusCode, T) {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        T::describe(op, registry);
    }
}

impl<K, V, const N: usize, T: OpenApiOutput> OpenApiOutput for ([(K, V); N], T) {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        T::describe(op, registry);
    }
}

impl<K, V, const N: usize, T: OpenApiOutput> OpenApiOutput for (StatusCode, [(K, V); N], T) {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        T::describe(op, registry);
    }
}

impl<T: OpenApiOutput> OpenApiOutput for (HeaderMap, T) {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        T::describe(op, registry);
    }
}

impl<T: OpenApiOutput> OpenApiOutput for (StatusCode, HeaderMap, T) {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        T::describe(op, registry);
    }
}

impl<I, T: OpenApiOutput> OpenApiOutput for (AppendHeaders<I>, T) {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        T::describe(op, registry);
    }
}

impl<I, T: OpenApiOutput> OpenApiOutput for (StatusCode, AppendHeaders<I>, T) {
    fn describe(op: &mut OperationDraft, registry: &mut SchemaRegistry) {
        T::describe(op, registry);
    }
}

/// Compile-time bridge that inspects an async Laravel handler function without calling it.
#[diagnostic::on_unimplemented(
    message = "handler `{Self}` cannot be documented automatically by OpenAPI",
    label = "unsupported handler signature",
    note = "ensure every extractor implements `OpenApiInput`, the return type implements `OpenApiOutput`, and DTOs derive `OpenApiSchema`"
)]
pub trait OpenApiHandler<Args>: 'static {
    /// Describe the handler's inputs, outputs, and schemas into an [`OperationDraft`].
    fn describe(registry: &mut SchemaRegistry) -> OperationDraft;
}

macro_rules! impl_openapi_handler {
    ($($arg:ident),*) => {
        impl<F, Fut, $($arg,)*> OpenApiHandler<($($arg,)*)> for F
        where
            F: FnOnce($($arg),*) -> Fut + 'static,
            Fut: Future,
            Fut::Output: OpenApiOutput,
            $($arg: OpenApiInput,)*
        {
            fn describe(registry: &mut SchemaRegistry) -> OperationDraft {
                let mut op = OperationDraft::default();
                $(<$arg as OpenApiInput>::describe(&mut op, registry);)*
                <Fut::Output as OpenApiOutput>::describe(&mut op, registry);
                op
            }
        }
    };
}

impl_openapi_handler!();
impl_openapi_handler!(A1);
impl_openapi_handler!(A1, A2);
impl_openapi_handler!(A1, A2, A3);
impl_openapi_handler!(A1, A2, A3, A4);
impl_openapi_handler!(A1, A2, A3, A4, A5);
impl_openapi_handler!(A1, A2, A3, A4, A5, A6);
impl_openapi_handler!(A1, A2, A3, A4, A5, A6, A7);
impl_openapi_handler!(A1, A2, A3, A4, A5, A6, A7, A8);
impl_openapi_handler!(A1, A2, A3, A4, A5, A6, A7, A8, A9);
impl_openapi_handler!(A1, A2, A3, A4, A5, A6, A7, A8, A9, A10);
impl_openapi_handler!(A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11);
impl_openapi_handler!(A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12);
impl_openapi_handler!(A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12, A13);
impl_openapi_handler!(A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12, A13, A14);
impl_openapi_handler!(
    A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12, A13, A14, A15
);
impl_openapi_handler!(
    A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12, A13, A14, A15, A16
);
