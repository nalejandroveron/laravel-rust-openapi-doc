//! Compile-time `inventory` registry for `#[openapi(...)]` handler annotations.

use std::any::TypeId;

use serde_json::Value;

use crate::errors::OpenApiErrorVariant;
use crate::schema::SchemaRegistry;
use crate::spec::{
    CallbackSpec, ExternalDocumentation, ParameterSpec, RefOr, RequestBodySpec, ResponseSpec,
};

/// Builder function for handler-annotated parameters.
pub type ParameterAnnotationFn = fn(&mut SchemaRegistry) -> Vec<RefOr<ParameterSpec>>;

/// Modifier function for handler-annotated request bodies.
pub type RequestBodyAnnotationFn = fn(&mut SchemaRegistry, &mut Option<RefOr<RequestBodySpec>>);

/// Builder function for handler-annotated responses.
pub type ResponseAnnotationFn = fn(&mut SchemaRegistry) -> Vec<(String, RefOr<ResponseSpec>)>;

/// Builder function for handler-annotated error types (`#[openapi(errors(...))]`).
pub type ErrorAnnotationFn = fn() -> Vec<OpenApiErrorVariant>;

/// Builder function for handler-annotated callbacks.
pub type CallbackAnnotationFn = fn(&mut SchemaRegistry) -> Vec<(String, RefOr<CallbackSpec>)>;

/// Metadata registered by the `#[openapi(...)]` attribute macro on a handler function.
#[derive(Debug)]
pub struct HandlerAnnotation {
    /// Returns the `TypeId` of the annotated handler function item.
    pub handler_type_id: fn() -> TypeId,
    /// Returns the fully-qualified Rust type name of the handler function item.
    pub handler_name: fn() -> &'static str,
    /// Optional explicit `operationId`.
    pub operation_id: Option<&'static str>,
    /// Optional operation summary (explicit or first paragraph of doc comment).
    pub summary: Option<&'static str>,
    /// Optional operation description (explicit or remaining doc comment).
    pub description: Option<&'static str>,
    /// Optional operation `externalDocs`.
    pub external_docs: fn() -> Option<ExternalDocumentation>,
    /// Tags declared on the handler.
    pub tags: &'static [&'static str],
    /// Whether the operation is marked deprecated.
    pub deprecated: bool,
    /// Explicitly marks the operation as public (`security: []`).
    pub public: bool,
    /// Security requirement strings (`"BearerAuth"` or `"BearerAuth+ApiKey"`).
    pub security: &'static [&'static str],
    /// Explicit parameters declared on the handler via `#[openapi(parameter(...))]` /
    /// `header(...)` / `cookie(...)` / `query(...)`.
    pub parameters: ParameterAnnotationFn,
    /// Applies handler-level `#[openapi(request_body(...))]` metadata or overrides onto the
    /// operation's request body.
    pub request_body: RequestBodyAnnotationFn,
    /// Additional documented responses declared on the handler.
    pub responses: ResponseAnnotationFn,
    /// Documented error variants declared on the handler via `#[openapi(errors(...))]`.
    pub errors: ErrorAnnotationFn,
    /// Additional documented callbacks declared on the handler.
    pub callbacks: CallbackAnnotationFn,
    /// Specification extensions (`x-*` fields) declared on the handler.
    pub extensions: fn() -> Vec<(String, Value)>,
}

inventory::collect!(HandlerAnnotation);

/// Look up an annotation registered via `#[openapi(...)]` for a handler's [`TypeId`] or name.
pub fn find_handler_annotation(
    type_id: TypeId,
    handler_name: &str,
) -> Option<&'static HandlerAnnotation> {
    let mut by_name = None;
    for entry in inventory::iter::<HandlerAnnotation> {
        if (entry.handler_type_id)() == type_id {
            return Some(entry);
        }
        if (entry.handler_name)() == handler_name {
            by_name = Some(entry);
        }
    }
    by_name
}

/// Compile-time lookup entry mapping a struct's [`TypeId`] to its
/// [`OpenApiSchema::field_schema`](crate::OpenApiSchema::field_schema) function.
///
/// Submitted automatically by `#[derive(OpenApiSchema)]` for non-generic named structs so
/// `Bound<M>` and direct route-model extractors can resolve `{param:column}` overrides (such as
/// `/blog/{post:slug}`) without requiring an extra `OpenApiSchema` trait bound on `Bound<M>`.
#[derive(Debug)]
pub struct ModelFieldLookup {
    /// Returns the `TypeId` of the schema struct.
    pub type_id: fn() -> TypeId,
    /// Resolves a field's JSON Schema by Rust field name (or wire name).
    pub field_schema: fn(&str, &mut SchemaRegistry) -> Option<Value>,
}

inventory::collect!(ModelFieldLookup);

/// Look up a struct's field-schema resolver by [`TypeId`].
pub fn find_model_field_lookup(
    type_id: TypeId,
) -> Option<fn(&str, &mut SchemaRegistry) -> Option<Value>> {
    inventory::iter::<ModelFieldLookup>
        .into_iter()
        .find(|entry| (entry.type_id)() == type_id)
        .map(|entry| entry.field_schema)
}
