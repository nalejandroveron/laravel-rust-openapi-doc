//! OpenAPI 3.1 / JSON Schema 2020-12 trait, registry, and validation constraint helpers.

mod laravel_impls;
mod std_impls;

use std::any::TypeId;
use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use crate::spec::{
    DiscriminatorSpec, EncodingSpec, ExternalDocumentation, ParameterLocation, ParameterSpec,
    XmlSpec, normalize_extension_key,
};

/// Registry of reusable component schemas (`#/components/schemas/...`).
///
/// Deduplicates named schemas by [`TypeId`], disambiguates name collisions automatically, and
/// prevents infinite recursion on self-referential models or relations.
#[derive(Debug, Default)]
pub struct SchemaRegistry {
    schemas: IndexMap<String, Value>,
    type_names: HashMap<TypeId, String>,
    visiting: HashSet<TypeId>,
}

impl SchemaRegistry {
    /// Create an empty schema registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Return a `$ref` to `T` if `T::schema_name()` is `Some`, registering `T` once in
    /// `components.schemas`, or return `T`'s inline schema otherwise.
    pub fn register<T: OpenApiSchema + ?Sized>(&mut self) -> Value {
        let Some(base_name) = T::schema_name() else {
            return T::schema(self);
        };

        let type_id = TypeId::of::<T>();
        if let Some(existing_name) = self.type_names.get(&type_id) {
            return schema_ref_value(existing_name);
        }

        let name = self.allocate_unique_name(&base_name);
        self.type_names.insert(type_id, name.clone());

        if self.visiting.insert(type_id) {
            let schema = T::schema(self);
            self.visiting.remove(&type_id);
            self.schemas.insert(name.clone(), schema);
        }

        schema_ref_value(&name)
    }

    /// Register a schema with an explicit key and builder closure, returning its `$ref`.
    pub fn register_named<M: 'static>(
        &mut self,
        base_name: &str,
        build: impl FnOnce(&mut Self) -> Value,
    ) -> Value {
        let type_id = TypeId::of::<M>();
        if let Some(existing_name) = self.type_names.get(&type_id) {
            return schema_ref_value(existing_name);
        }

        let name = self.allocate_unique_name(base_name);
        self.type_names.insert(type_id, name.clone());

        if self.visiting.insert(type_id) {
            let schema = build(self);
            self.visiting.remove(&type_id);
            self.schemas.insert(name.clone(), schema);
        }

        schema_ref_value(&name)
    }

    /// Register Laravel's standard `422 Unprocessable Entity` validation error schema.
    pub fn validation_error_schema(&mut self) -> Value {
        struct ValidationErrorMarker;
        self.register_named::<ValidationErrorMarker>("ValidationError", |_| {
            json!({
                "type": "object",
                "properties": {
                    "message": {
                        "type": "string",
                        "description": "Summary of the validation failure."
                    },
                    "errors": {
                        "type": "object",
                        "description": "Map of field names to arrays of validation error messages.",
                        "additionalProperties": {
                            "type": "array",
                            "items": { "type": "string" }
                        }
                    }
                },
                "required": ["message", "errors"]
            })
        })
    }

    /// Register Laravel's standard JSON error response schema (`{ "message": "..." }`).
    pub fn error_response_schema(&mut self) -> Value {
        struct ErrorResponseMarker;
        self.register_named::<ErrorResponseMarker>("ErrorResponse", |_| {
            json!({
                "type": "object",
                "properties": {
                    "message": {
                        "type": "string",
                        "description": "Human-readable error message."
                    }
                },
                "required": ["message"]
            })
        })
    }

    /// Register an RFC 7807 / RFC 9457 `application/problem+json` error schema (`ProblemDetails`).
    pub fn problem_details_schema(&mut self) -> Value {
        struct ProblemDetailsMarker;
        self.register_named::<ProblemDetailsMarker>("ProblemDetails", |_| {
            json!({
                "type": "object",
                "properties": {
                    "type": {
                        "type": "string",
                        "format": "uri",
                        "description": "A URI reference that identifies the problem type."
                    },
                    "title": {
                        "type": "string",
                        "description": "A short, human-readable summary of the problem type."
                    },
                    "status": {
                        "type": "integer",
                        "description": "The HTTP status code generated by the origin server."
                    },
                    "detail": {
                        "type": "string",
                        "description": "A human-readable explanation specific to this occurrence of the problem."
                    },
                    "instance": {
                        "type": "string",
                        "format": "uri",
                        "description": "A URI reference that identifies the specific occurrence of the problem."
                    }
                }
            })
        })
    }

    /// Consume the registry and return all registered component schemas.
    pub fn into_schemas(self) -> IndexMap<String, Value> {
        self.schemas
    }

    /// Borrow all registered component schemas.
    pub fn schemas(&self) -> &IndexMap<String, Value> {
        &self.schemas
    }

    fn allocate_unique_name(&self, base_name: &str) -> String {
        let sanitized = sanitize_schema_name(base_name);
        if !self.schemas.contains_key(&sanitized)
            && !self.type_names.values().any(|n| n == &sanitized)
        {
            return sanitized;
        }
        let mut suffix = 2usize;
        loop {
            let candidate = format!("{sanitized}{suffix}");
            if !self.schemas.contains_key(&candidate)
                && !self.type_names.values().any(|n| n == &candidate)
            {
                return candidate;
            }
            suffix += 1;
        }
    }
}

/// Build a `$ref` JSON Schema object pointing to `#/components/schemas/<name>`.
pub fn schema_ref_value(name: &str) -> Value {
    json!({ "$ref": format!("#/components/schemas/{name}") })
}

fn sanitize_schema_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// A Rust type that can describe itself as an OpenAPI 3.1 / JSON Schema 2020-12 schema.
///
/// Derive this trait on inputs, queries, responses, and models with `#[derive(OpenApiSchema)]`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not implement `OpenApiSchema`",
    label = "cannot generate an OpenAPI schema for `{Self}`",
    note = "add `#[derive(OpenApiSchema)]` to `{Self}`"
)]
pub trait OpenApiSchema: 'static {
    /// Whether this type represents a nullable value (`Option<T>`).
    const IS_NULLABLE: bool = false;

    /// Whether omitting this field in JSON is valid (`Option<T>`, `Sometimes<T>`, or model relations).
    const IS_OPTIONAL_FIELD: bool = false;

    /// Whether omitting this field remains valid even when `#[validate(required)]` is present
    /// (specifically `laravel::validation::Sometimes<T>`, where `required` means "non-empty if sent").
    const IS_OMISSIBLE: bool = false;

    /// Whether this type represents an uploaded binary file (`laravel::http::UploadedFile`).
    const IS_FILE_UPLOAD: bool = false;

    /// Whether this input type requires an authenticated user (from `#[validate(authenticated)]`
    /// on a `#[laravel::input]` struct), causing `Valid<T>` / `ValidRequest<T>` to mark the
    /// operation authenticated and infer a `401` response.
    const REQUIRES_AUTH: bool = false;

    /// Whether this input type enforces an authorization policy or check (from
    /// `#[validate(authorize(...))]` on a `#[laravel::input]` struct), causing `Valid<T>` /
    /// `ValidRequest<T>` to infer a `403 Forbidden` response.
    const REQUIRES_AUTHORIZATION: bool = false;

    /// Optional component name registered under `#/components/schemas/<Name>`.
    fn schema_name() -> Option<String> {
        None
    }

    /// Whether this schema (or any nested field) contains an uploaded file.
    fn has_file_uploads() -> bool {
        Self::IS_FILE_UPLOAD
    }

    /// Build the inline JSON Schema 2020-12 value for this type.
    fn schema(registry: &mut SchemaRegistry) -> Value;

    /// Return either a `$ref` (for named schemas) or the inline schema.
    fn schema_ref(registry: &mut SchemaRegistry) -> Value {
        registry.register::<Self>()
    }

    /// Expand a struct's top-level fields as OpenAPI parameters (`Query<T>` or struct `Params<T>`).
    fn as_parameters(
        registry: &mut SchemaRegistry,
        location: ParameterLocation,
    ) -> Vec<ParameterSpec> {
        let schema = Self::schema(registry);
        parameters_from_object_schema(&schema, location)
    }

    /// Positional path parameter schemas for scalar `Params<T>` or tuple `Params<(A, B)>`.
    ///
    /// Returns `None` for named structs (which are matched by field name via [`Self::as_parameters`]).
    fn as_positional_path_schemas(registry: &mut SchemaRegistry) -> Option<Vec<(Value, bool)>> {
        Some(vec![(Self::schema_ref(registry), !Self::IS_NULLABLE)])
    }

    /// Extra sibling properties emitted by a field type (for example `<relation>_count` and
    /// `<relation>_exists` on Laravel model relations).
    fn extra_object_properties(
        _field_name: &str,
        _registry: &mut SchemaRegistry,
    ) -> Vec<(String, Value)> {
        Vec::new()
    }

    /// Look up the JSON Schema for an individual struct field by Rust field name (or serialized
    /// wire name), used to resolve custom route-model key overrides such as `/blog/{post:slug}`.
    fn field_schema(_field_name: &str, _registry: &mut SchemaRegistry) -> Option<Value> {
        None
    }

    /// Implicit query parameters read by Laravel when this type is returned as a response
    /// (such as `?page` for `Paginator<T>` / `SimplePaginator<T>` and `?cursor` for
    /// `CursorPaginator<T>`).
    fn implicit_query_parameters() -> Vec<ParameterSpec> {
        Vec::new()
    }

    /// Property-level encoding metadata (`MediaTypeSpec.encoding`) for `multipart/*` and
    /// `application/x-www-form-urlencoded` request bodies.
    ///
    /// Keys are the serialized wire property names matching `schema(registry)["properties"]`.
    fn property_encodings(_registry: &mut SchemaRegistry) -> IndexMap<String, EncodingSpec> {
        IndexMap::new()
    }
}

/// Convert a JSON Schema object with `properties` into a list of OpenAPI [`ParameterSpec`]s.
pub fn parameters_from_object_schema(
    schema: &Value,
    location: ParameterLocation,
) -> Vec<ParameterSpec> {
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return Vec::new();
    };
    let required_set: HashSet<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map_or_default(|arr| arr.iter().filter_map(Value::as_str).collect());

    let mut params = Vec::with_capacity(properties.len());
    for (name, field_schema) in properties {
        let description = field_schema
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let deprecated = field_schema.get("deprecated").and_then(Value::as_bool);
        let mut clean_schema = field_schema.clone();
        let example = if let Some(ex) = field_schema.get("example").cloned() {
            if let Some(obj) = clean_schema.as_object_mut() {
                obj.remove("example");
            }
            Some(ex)
        } else if let Some([single]) = field_schema
            .get("examples")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
        {
            if let Some(obj) = clean_schema.as_object_mut() {
                obj.remove("examples");
            }
            Some(single.clone())
        } else {
            None
        };
        if let Some(obj) = clean_schema.as_object_mut() {
            obj.remove("description");
            obj.remove("deprecated");
        }
        let mut param = ParameterSpec::new(name.clone(), location, clean_schema)
            .required(location == ParameterLocation::Path || required_set.contains(name.as_str()));
        if let Some(desc) = description {
            param = param.description(desc);
        }
        if let Some(dep) = deprecated {
            param = param.deprecated(dep);
        }
        if let Some(ex) = example {
            param = param.example(ex);
        }
        params.push(param);
    }
    params
}

/// Make an OpenAPI 3.1 / JSON Schema 2020-12 schema nullable.
///
/// - `{"type": "string"}` becomes `{"type": ["string", "null"]}`
/// - `{"type": "string", "enum": ["a", "b"]}` becomes `{"type": ["string", "null"], "enum": ["a", "b", null]}`
/// - `{"$ref": "..."}`, `{"const": ...}` (non-null), or compound schemas become `{"anyOf": [schema, {"type": "null"}]}`
pub fn make_nullable(mut schema: Value) -> Value {
    if let Some(obj) = schema.as_object_mut() {
        if let Some(const_val) = obj.get("const") {
            if const_val.is_null() {
                return schema;
            }
            return json!({ "anyOf": [schema, { "type": "null" }] });
        }

        let mut made_nullable = false;
        if let Some(ty) = obj.get_mut("type") {
            match ty {
                Value::String(s) if s == "null" => {
                    made_nullable = true;
                }
                Value::String(s) => {
                    let existing = s.clone();
                    *ty = json!([existing, "null"]);
                    made_nullable = true;
                }
                Value::Array(arr) => {
                    if !arr.iter().any(|v| v == "null") {
                        arr.push(json!("null"));
                    }
                    made_nullable = true;
                }
                _ => {}
            }
        }

        if made_nullable {
            if let Some(Value::Array(enum_vals)) = obj.get_mut("enum")
                && !enum_vals.contains(&Value::Null)
            {
                enum_vals.push(Value::Null);
            }
            return schema;
        }

        if let Some(Value::Array(enum_vals)) = obj.get_mut("enum") {
            if !enum_vals.contains(&Value::Null) {
                enum_vals.push(Value::Null);
            }
            return schema;
        }

        if let Some(Value::Array(any_of)) = obj.get_mut("anyOf") {
            if !any_of.iter().any(|v| v == &json!({"type": "null"})) {
                any_of.push(json!({ "type": "null" }));
            }
            return schema;
        }
    }
    json!({ "anyOf": [schema, { "type": "null" }] })
}

fn schema_allows_null(schema: &Value) -> bool {
    let Some(obj) = schema.as_object() else {
        return false;
    };
    if let Some(ty) = obj.get("type") {
        match ty {
            Value::String(s) if s == "null" => return true,
            Value::Array(arr) if arr.iter().any(|v| v == "null") => return true,
            _ => {}
        }
    }
    for keyword in ["anyOf", "oneOf"] {
        if let Some(Value::Array(branches)) = obj.get(keyword)
            && branches
                .iter()
                .any(|b| b.get("type").is_some_and(|t| t == "null"))
        {
            return true;
        }
    }
    false
}

/// Validation & documentation constraints applied to a field or container schema by
/// `#[derive(OpenApiSchema)]` or manually via [`FieldConstraints::apply`].
#[derive(Debug, Default, Clone)]
pub struct FieldConstraints {
    /// Human-readable field title (from `#[validate(label = "...")]`).
    pub title: Option<String>,
    /// Human-readable description (from doc comments or `#[openapi(description = "...")]`).
    pub description: Option<String>,
    /// OpenAPI / JSON Schema format (`email`, `uri`, `uuid`, `date`, `date-time`, `ipv4`, `ipv6`, `password`, ...).
    pub format: Option<String>,
    /// JSON Schema 2020-12 `contentEncoding` (e.g. `base64`, `base64url`, `quoted-printable`).
    pub content_encoding: Option<String>,
    /// JSON Schema 2020-12 `contentMediaType` (e.g. `image/*`, `application/json`).
    pub content_media_type: Option<String>,
    /// JSON Schema 2020-12 `contentSchema` validating the decoded string content.
    pub content_schema: Option<Value>,
    /// Regex pattern (`#[validate(regex("..."))]`).
    pub pattern: Option<String>,
    /// Negated regex pattern (`#[validate(not_regex("..."))]`).
    pub not_pattern: Option<String>,
    /// Minimum string length (`#[validate(min_length(n))]`).
    pub min_length: Option<u64>,
    /// Maximum string length (`#[validate(max_length(n))]`).
    pub max_length: Option<u64>,
    /// Inclusive numeric minimum (`#[validate(min_value(n))]` or `between`).
    pub minimum: Option<Value>,
    /// Inclusive numeric maximum (`#[validate(max_value(n))]` or `between`).
    pub maximum: Option<Value>,
    /// Exclusive numeric minimum (JSON Schema 2020-12 `exclusiveMinimum`).
    pub exclusive_minimum: Option<Value>,
    /// Exclusive numeric maximum (JSON Schema 2020-12 `exclusiveMaximum`).
    pub exclusive_maximum: Option<Value>,
    /// Numeric multiple constraint (`#[validate(multiple_of(n))]`).
    pub multiple_of: Option<Value>,
    /// Minimum array length (`#[validate(min_items(n))]`).
    pub min_items: Option<u64>,
    /// Maximum array length (`#[validate(max_items(n))]`).
    pub max_items: Option<u64>,
    /// Array uniqueness (`#[validate(distinct)]`).
    pub unique_items: Option<bool>,
    /// Minimum number of object properties (JSON Schema 2020-12 `minProperties`).
    pub min_properties: Option<u64>,
    /// Maximum number of object properties (JSON Schema 2020-12 `maxProperties`).
    pub max_properties: Option<u64>,
    /// Schema or boolean controlling unknown object properties (`additionalProperties`, e.g.
    /// `Value::Bool(false)` for `#[serde(deny_unknown_fields)]`).
    pub additional_properties: Option<Value>,
    /// Map of ECMA-262 regex patterns to schemas for matching property names
    /// (JSON Schema 2020-12 `patternProperties`).
    pub pattern_properties: IndexMap<String, Value>,
    /// Map of property names to sibling properties required when that property is present
    /// (JSON Schema 2020-12 `dependentRequired`).
    pub dependent_required: IndexMap<String, Vec<String>>,
    /// Map of property names to subschemas evaluated when that property is present
    /// (JSON Schema 2020-12 `dependentSchemas`).
    pub dependent_schemas: IndexMap<String, Value>,
    /// Explicit default value (`#[default = ...]` or `#[openapi(default = ...)]`).
    pub default: Option<Value>,
    /// Single example value (`#[openapi(example = ...)]`), emitted inside JSON Schema 2020-12
    /// `"examples": [...]` rather than the deprecated OpenAPI 3.0 `"example"` keyword.
    pub example: Option<Value>,
    /// Array of example values (JSON Schema 2020-12 `examples`, `#[openapi(examples = [...])]`).
    pub examples: Vec<Value>,
    /// Mark field as deprecated (`#[openapi(deprecated)]`).
    pub deprecated: bool,
    /// Mark field as read-only (`#[openapi(read_only)]`).
    pub read_only: bool,
    /// Mark field as write-only (`#[openapi(write_only)]`).
    pub write_only: bool,
    /// OpenAPI 3.1.0 XML serialization metadata (`xml`).
    pub xml: Option<XmlSpec>,
    /// OpenAPI 3.1.0 external documentation (`externalDocs`).
    pub external_docs: Option<ExternalDocumentation>,
    /// OpenAPI 3.1.0 polymorphism discriminator (`discriminator`).
    pub discriminator: Option<DiscriminatorSpec>,
    /// Allowed enum values (`#[validate(one_of([...]))]`).
    pub enum_values: Vec<Value>,
    /// Disallowed enum values (`#[validate(not_one_of([...]))]`).
    pub not_enum_values: Vec<Value>,
    /// Required values that an array must contain (`#[validate(contains([...]))]`).
    pub contains_values: Vec<Value>,
    /// Values that an array must not contain (`#[validate(doesnt_contain([...]))]`).
    pub not_contains_values: Vec<Value>,
    /// Allowed property names on map/object schemas (`#[validate(allowed_keys(...))]`).
    pub property_names: Vec<String>,
    /// Required property names on map/object schemas (`#[validate(required_keys(...))]`).
    pub required_keys: Vec<String>,
    /// Constraints applied to each item (`items`) or map value (`additionalProperties`) via
    /// `#[validate(each(...))]`.
    pub each: Option<Box<Self>>,
    /// Additional Laravel rule notes that cannot be expressed natively in JSON Schema.
    pub rule_notes: Vec<String>,
    /// OpenAPI specification extensions (`x-*` fields) attached to this schema.
    pub extensions: IndexMap<String, Value>,
}

impl FieldConstraints {
    /// Apply these constraints onto an OpenAPI 3.1 JSON Schema value.
    pub fn apply(self, mut schema: Value) -> Value {
        if let Some(each) = self.each
            && let Some(obj) = schema.as_object_mut()
        {
            if let Some(items) = obj.get_mut("items") {
                let updated = each.apply(std::mem::replace(items, Value::Null));
                *items = updated;
            } else if let Some(additional) = obj.get_mut("additionalProperties")
                && additional.is_object()
            {
                let updated = each.apply(std::mem::replace(additional, Value::Null));
                *additional = updated;
            }
        }

        let mut extra = Map::new();

        if let Some(title) = self.title {
            extra.insert("title".to_owned(), Value::String(title));
        }

        let description = match (self.description, self.rule_notes.is_empty()) {
            (Some(desc), true) => Some(desc),
            (Some(desc), false) => Some(format!(
                "{desc}\n\nValidation: {}",
                self.rule_notes.join(", ")
            )),
            (None, false) => Some(format!("Validation: {}", self.rule_notes.join(", "))),
            (None, true) => None,
        };

        if let Some(desc) = description {
            extra.insert("description".to_owned(), Value::String(desc));
        }
        if let Some(format) = self.format {
            extra.insert("format".to_owned(), Value::String(format));
        }
        if let Some(encoding) = self.content_encoding {
            extra.insert("contentEncoding".to_owned(), Value::String(encoding));
        }
        if let Some(media_type) = self.content_media_type {
            extra.insert("contentMediaType".to_owned(), Value::String(media_type));
        }
        if let Some(content_schema) = self.content_schema {
            extra.insert("contentSchema".to_owned(), content_schema);
        }
        if let Some(pattern) = self.pattern {
            extra.insert("pattern".to_owned(), Value::String(pattern));
        }
        if let Some(min_len) = self.min_length {
            extra.insert("minLength".to_owned(), json!(min_len));
        }
        if let Some(max_len) = self.max_length {
            extra.insert("maxLength".to_owned(), json!(max_len));
        }
        if let Some(min) = self.minimum {
            extra.insert("minimum".to_owned(), min);
        }
        if let Some(max) = self.maximum {
            extra.insert("maximum".to_owned(), max);
        }
        if let Some(ex_min) = self.exclusive_minimum {
            extra.insert("exclusiveMinimum".to_owned(), ex_min);
        }
        if let Some(ex_max) = self.exclusive_maximum {
            extra.insert("exclusiveMaximum".to_owned(), ex_max);
        }
        if let Some(multiple) = self.multiple_of {
            extra.insert("multipleOf".to_owned(), multiple);
        }
        if let Some(min_items) = self.min_items {
            extra.insert("minItems".to_owned(), json!(min_items));
        }
        if let Some(max_items) = self.max_items {
            extra.insert("maxItems".to_owned(), json!(max_items));
        }
        if let Some(unique) = self.unique_items {
            extra.insert("uniqueItems".to_owned(), json!(unique));
        }
        if let Some(min_props) = self.min_properties {
            extra.insert("minProperties".to_owned(), json!(min_props));
        }
        if let Some(max_props) = self.max_properties {
            extra.insert("maxProperties".to_owned(), json!(max_props));
        }
        if let Some(additional_props) = self.additional_properties {
            extra.insert("additionalProperties".to_owned(), additional_props);
        }
        if !self.pattern_properties.is_empty() {
            let map: Map<String, Value> = self.pattern_properties.into_iter().collect();
            extra.insert("patternProperties".to_owned(), Value::Object(map));
        }
        if !self.dependent_required.is_empty() {
            let map: Map<String, Value> = self
                .dependent_required
                .into_iter()
                .map(|(k, reqs)| (k, json!(reqs)))
                .collect();
            extra.insert("dependentRequired".to_owned(), Value::Object(map));
        }
        if !self.dependent_schemas.is_empty() {
            let map: Map<String, Value> = self.dependent_schemas.into_iter().collect();
            extra.insert("dependentSchemas".to_owned(), Value::Object(map));
        }
        if let Some(default) = self.default {
            extra.insert("default".to_owned(), default);
        }
        let mut examples = self.examples;
        if let Some(example) = self.example {
            examples.insert(0, example);
        }
        if !examples.is_empty() {
            extra.insert("examples".to_owned(), Value::Array(examples));
        }
        if self.deprecated {
            extra.insert("deprecated".to_owned(), json!(true));
        }
        if self.read_only {
            extra.insert("readOnly".to_owned(), json!(true));
        }
        if self.write_only {
            extra.insert("writeOnly".to_owned(), json!(true));
        }
        if let Some(xml) = self.xml
            && !xml.is_empty()
            && let Ok(val) = serde_json::to_value(xml)
        {
            extra.insert("xml".to_owned(), val);
        }
        if let Some(docs) = self.external_docs
            && let Ok(val) = serde_json::to_value(docs)
        {
            extra.insert("externalDocs".to_owned(), val);
        }
        if let Some(discriminator) = self.discriminator
            && let Ok(val) = serde_json::to_value(discriminator)
        {
            extra.insert("discriminator".to_owned(), val);
        }
        for (key, value) in self.extensions {
            extra.insert(normalize_extension_key(key), value);
        }
        if !self.enum_values.is_empty() {
            let mut enum_values = self.enum_values;
            if schema_allows_null(&schema) && !enum_values.contains(&Value::Null) {
                enum_values.push(Value::Null);
            }
            extra.insert("enum".to_owned(), Value::Array(enum_values));
        }
        if !self.property_names.is_empty() {
            extra.insert(
                "propertyNames".to_owned(),
                json!({ "enum": self.property_names }),
            );
        }

        let mut not_clauses = Vec::new();
        if !self.not_enum_values.is_empty() {
            not_clauses.push(json!({ "enum": Value::Array(self.not_enum_values) }));
        }
        if let Some(not_pat) = self.not_pattern {
            not_clauses.push(json!({ "pattern": not_pat }));
        }
        if !self.not_contains_values.is_empty() {
            not_clauses.push(json!({
                "contains": { "enum": Value::Array(self.not_contains_values) }
            }));
        }
        match not_clauses.len() {
            0 => {}
            1 => {
                if let Some(clause) = not_clauses.pop() {
                    extra.insert("not".to_owned(), clause);
                }
            }
            _ => {
                extra.insert("not".to_owned(), json!({ "anyOf": not_clauses }));
            }
        }

        let mut all_of_clauses = Vec::new();
        match self.contains_values.len() {
            0 => {}
            1 => {
                if let Some(val) = self.contains_values.into_iter().next() {
                    extra.insert("contains".to_owned(), json!({ "const": val }));
                }
            }
            _ => {
                for val in self.contains_values {
                    all_of_clauses.push(json!({ "contains": { "const": val } }));
                }
            }
        }

        if extra.is_empty() && all_of_clauses.is_empty() && self.required_keys.is_empty() {
            return schema;
        }

        if let Some(obj) = schema.as_object_mut() {
            // In OpenAPI 3.1 / JSON Schema 2020-12, sibling keywords alongside `$ref` are valid.
            for (k, v) in extra {
                obj.insert(k, v);
            }
            if !all_of_clauses.is_empty() {
                match obj.get_mut("allOf") {
                    Some(Value::Array(existing)) => existing.extend(all_of_clauses),
                    _ => {
                        obj.insert("allOf".to_owned(), Value::Array(all_of_clauses));
                    }
                }
            }
            if !self.required_keys.is_empty() {
                let req_arr = obj
                    .entry("required".to_owned())
                    .or_insert_with(|| Value::Array(Vec::new()));
                if let Value::Array(existing) = req_arr {
                    for key in self.required_keys {
                        let key_val = Value::String(key);
                        if !existing.contains(&key_val) {
                            existing.push(key_val);
                        }
                    }
                }
            }
            schema
        } else {
            if !all_of_clauses.is_empty() {
                extra.insert("allOf".to_owned(), Value::Array(all_of_clauses));
            }
            if !self.required_keys.is_empty() {
                extra.insert("required".to_owned(), json!(self.required_keys));
            }
            Value::Object(extra)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_openapi_schema_fields_and_json_schema_2020_12_keywords() {
        let mut constraints = FieldConstraints {
            content_encoding: Some("base64".to_owned()),
            content_media_type: Some("application/json".to_owned()),
            content_schema: Some(json!({ "$ref": "#/components/schemas/Payload" })),
            exclusive_minimum: Some(json!(0)),
            exclusive_maximum: Some(json!(100.5)),
            min_properties: Some(1),
            max_properties: Some(10),
            additional_properties: Some(Value::Bool(false)),
            examples: vec![json!("a"), json!("b")],
            xml: Some(
                XmlSpec::new()
                    .name("record")
                    .namespace("https://example.com/ns")
                    .prefix("rec")
                    .wrapped(true),
            ),
            external_docs: Some(
                ExternalDocumentation::new("https://docs.example.com/schema")
                    .description("Schema specification"),
            ),
            discriminator: Some(
                DiscriminatorSpec::new("type").mapping("alpha", "#/components/schemas/Alpha"),
            ),
            ..FieldConstraints::default()
        };
        constraints
            .pattern_properties
            .insert("^x_".to_owned(), json!({ "type": "string" }));
        constraints
            .dependent_required
            .insert("credit_card".to_owned(), vec!["billing_address".to_owned()]);
        constraints.dependent_schemas.insert(
            "credit_card".to_owned(),
            json!({ "$ref": "#/components/schemas/BillingInfo" }),
        );
        constraints
            .extensions
            .insert("sensitive".to_owned(), json!(true));

        let applied = constraints.apply(json!({ "type": "object" }));
        assert_eq!(applied["contentEncoding"], "base64");
        assert_eq!(applied["contentMediaType"], "application/json");
        assert_eq!(
            applied["contentSchema"],
            json!({ "$ref": "#/components/schemas/Payload" })
        );
        assert_eq!(applied["exclusiveMinimum"], 0);
        assert_eq!(applied["exclusiveMaximum"], 100.5);
        assert_eq!(applied["minProperties"], 1);
        assert_eq!(applied["maxProperties"], 10);
        assert_eq!(applied["additionalProperties"], false);
        assert_eq!(
            applied["patternProperties"],
            json!({ "^x_": { "type": "string" } })
        );
        assert_eq!(
            applied["dependentRequired"],
            json!({ "credit_card": ["billing_address"] })
        );
        assert_eq!(
            applied["dependentSchemas"],
            json!({ "credit_card": { "$ref": "#/components/schemas/BillingInfo" } })
        );
        assert_eq!(applied["examples"], json!(["a", "b"]));
        assert_eq!(
            applied["xml"],
            json!({
                "name": "record",
                "namespace": "https://example.com/ns",
                "prefix": "rec",
                "wrapped": true
            })
        );
        assert_eq!(
            applied["externalDocs"],
            json!({
                "url": "https://docs.example.com/schema",
                "description": "Schema specification"
            })
        );
        assert_eq!(
            applied["discriminator"],
            json!({
                "propertyName": "type",
                "mapping": { "alpha": "#/components/schemas/Alpha" }
            })
        );
        assert_eq!(applied["x-sensitive"], true);
    }

    #[test]
    fn emits_json_schema_2020_12_examples_instead_of_deprecated_example() {
        let single = FieldConstraints {
            example: Some(json!("hello")),
            ..FieldConstraints::default()
        }
        .apply(json!({ "type": "string" }));
        assert!(single.get("example").is_none());
        assert_eq!(single["examples"], json!(["hello"]));

        let merged = FieldConstraints {
            example: Some(json!("first")),
            examples: vec![json!("second"), json!("third")],
            ..FieldConstraints::default()
        }
        .apply(json!({ "type": "string" }));
        assert!(merged.get("example").is_none());
        assert_eq!(merged["examples"], json!(["first", "second", "third"]));

        // Parameter extraction hoists single-element `examples` onto `ParameterSpec.example`
        // and preserves multi-element `examples` on the parameter's schema.
        let params = parameters_from_object_schema(
            &json!({
                "type": "object",
                "properties": {
                    "q": { "type": "string", "examples": ["rust"] },
                    "tags": { "type": "string", "examples": ["api", "web"] }
                }
            }),
            ParameterLocation::Query,
        );
        let q = params.iter().find(|p| p.name == "q").unwrap();
        assert_eq!(q.example, Some(json!("rust")));
        assert!(q.schema.as_ref().unwrap().get("examples").is_none());
        assert!(q.schema.as_ref().unwrap().get("example").is_none());

        let tags = params.iter().find(|p| p.name == "tags").unwrap();
        assert_eq!(tags.example, None);
        assert_eq!(
            tags.schema.as_ref().unwrap()["examples"],
            json!(["api", "web"])
        );
    }

    #[test]
    fn nullable_and_enum_schemas_include_null_for_json_schema_2020_12() {
        // `make_nullable` on a typed enum includes `null` in both `type` and `enum`
        let nullable_enum = make_nullable(json!({ "type": "string", "enum": ["a", "b"] }));
        assert_eq!(
            nullable_enum,
            json!({ "type": ["string", "null"], "enum": ["a", "b", null] })
        );
        // Calling `make_nullable` again is idempotent (no duplicate `null`)
        assert_eq!(make_nullable(nullable_enum.clone()), nullable_enum);

        // Untyped enum also appends `null`
        assert_eq!(
            make_nullable(json!({ "enum": ["x", 1] })),
            json!({ "enum": ["x", 1, null] })
        );

        // Non-null `const` schema cannot simply add `"null"` to `type` without rejecting `null`
        assert_eq!(
            make_nullable(json!({ "type": "string", "const": "fixed" })),
            json!({ "anyOf": [{ "type": "string", "const": "fixed" }, { "type": "null" }] })
        );

        // Already-null schema stays `{"type": "null"}`
        assert_eq!(
            make_nullable(json!({ "type": "null" })),
            json!({ "type": "null" })
        );

        // `FieldConstraints::apply` with `enum_values` on a nullable base schema appends `null`
        let applied_nullable = FieldConstraints {
            enum_values: vec![json!("a"), json!("b")],
            ..FieldConstraints::default()
        }
        .apply(json!({ "type": ["string", "null"] }));
        assert_eq!(
            applied_nullable,
            json!({ "type": ["string", "null"], "enum": ["a", "b", null] })
        );

        // Does not duplicate `null` when already included
        let applied_with_null = FieldConstraints {
            enum_values: vec![json!("a"), Value::Null],
            ..FieldConstraints::default()
        }
        .apply(json!({ "type": ["string", "null"] }));
        assert_eq!(
            applied_with_null,
            json!({ "type": ["string", "null"], "enum": ["a", null] })
        );

        // Non-nullable schema does NOT add `null`
        let applied_non_nullable = FieldConstraints {
            enum_values: vec![json!("a"), json!("b")],
            ..FieldConstraints::default()
        }
        .apply(json!({ "type": "string" }));
        assert_eq!(
            applied_non_nullable,
            json!({ "type": "string", "enum": ["a", "b"] })
        );

        // Nested `each(one_of(...))` respects per-item nullability
        let nullable_items = FieldConstraints {
            each: Some(Box::new(FieldConstraints {
                enum_values: vec![json!("a"), json!("b")],
                ..FieldConstraints::default()
            })),
            ..FieldConstraints::default()
        }
        .apply(json!({
            "type": ["array", "null"],
            "items": { "type": ["string", "null"] }
        }));
        assert_eq!(
            nullable_items["items"],
            json!({ "type": ["string", "null"], "enum": ["a", "b", null] })
        );

        let non_nullable_items = FieldConstraints {
            each: Some(Box::new(FieldConstraints {
                enum_values: vec![json!("a"), json!("b")],
                ..FieldConstraints::default()
            })),
            ..FieldConstraints::default()
        }
        .apply(json!({
            "type": ["array", "null"],
            "items": { "type": "string" }
        }));
        assert_eq!(
            non_nullable_items["items"],
            json!({ "type": "string", "enum": ["a", "b"] })
        );
    }
}
