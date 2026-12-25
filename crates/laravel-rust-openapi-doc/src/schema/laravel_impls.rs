//! Built-in [`OpenApiSchema`] implementations for `laravel-rust` 0.5 types.

use indexmap::IndexMap;
use laravel::hash::Password;
use laravel::http::UploadedFile;
use laravel::numeric::Decimal;
use laravel::pagination::{Paginator, SimplePaginator};
use laravel::str::{Ulid, Uuid};
use laravel::time::{ExactDuration, SignedDuration, Span, Timestamp, ZonedDateTime, civil};
use laravel::validation::Sometimes;
use laravel::view::Html;
use serde_json::{Value, json};

use crate::schema::{OpenApiSchema, SchemaRegistry};
use crate::spec::{EncodingSpec, ParameterSpec};

// --- Time, Identifiers, and Scalars ---

impl OpenApiSchema for Timestamp {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "format": "date-time" })
    }
}

impl OpenApiSchema for ZonedDateTime {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "format": "date-time" })
    }
}

impl OpenApiSchema for civil::DateTime {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "format": "date-time" })
    }
}

impl OpenApiSchema for civil::Date {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "format": "date" })
    }
}

impl OpenApiSchema for civil::Time {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "format": "time" })
    }
}

impl OpenApiSchema for Span {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "format": "duration" })
    }
}

impl OpenApiSchema for SignedDuration {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "format": "duration" })
    }
}

impl OpenApiSchema for ExactDuration {
    fn schema(registry: &mut SchemaRegistry) -> Value {
        <std::time::Duration as OpenApiSchema>::schema(registry)
    }
}

impl OpenApiSchema for Decimal {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "format": "decimal" })
    }
}

impl OpenApiSchema for Uuid {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "format": "uuid" })
    }
}

impl OpenApiSchema for Ulid {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "format": "ulid" })
    }
}

// --- Request & Form Input Types ---

impl<T: OpenApiSchema> OpenApiSchema for Sometimes<T> {
    const IS_NULLABLE: bool = T::IS_NULLABLE;
    const IS_OPTIONAL_FIELD: bool = true;
    const IS_OMISSIBLE: bool = true;
    const IS_FILE_UPLOAD: bool = T::IS_FILE_UPLOAD;

    fn has_file_uploads() -> bool {
        T::has_file_uploads()
    }

    fn property_encodings(registry: &mut SchemaRegistry) -> IndexMap<String, EncodingSpec> {
        T::property_encodings(registry)
    }

    fn schema(registry: &mut SchemaRegistry) -> Value {
        T::schema_ref(registry)
    }
}

impl OpenApiSchema for UploadedFile {
    const IS_FILE_UPLOAD: bool = true;

    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "contentMediaType": "application/octet-stream" })
    }
}

impl OpenApiSchema for Password {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "format": "password" })
    }
}

impl OpenApiSchema for Html {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "contentMediaType": "text/html" })
    }
}

// --- Pagination ---

struct PaginatorLinkMarker;

fn paginator_link_schema(registry: &mut SchemaRegistry) -> Value {
    // In `laravel-rust`, `Link::Page` serializes `{ url, label, page: Option<u64>, active }`,
    // while `Link::Gap` omits `page`, making `page` intentionally optional and nullable.
    registry.register_named::<PaginatorLinkMarker>("PaginatorLink", |_| {
        json!({
            "type": "object",
            "properties": {
                "url": { "type": ["string", "null"] },
                "label": { "type": "string" },
                "page": { "type": ["integer", "null"] },
                "active": { "type": "boolean" }
            },
            "required": ["url", "label", "active"]
        })
    })
}

fn short_type_name<T: OpenApiSchema>() -> String {
    if let Some(name) = T::schema_name() {
        return name;
    }
    std::any::type_name::<T>()
        .rsplit("::")
        .next()
        .unwrap_or("Item")
        .to_owned()
}

impl<T: OpenApiSchema> OpenApiSchema for Paginator<T> {
    fn schema_name() -> Option<String> {
        Some(format!("{}Paginator", short_type_name::<T>()))
    }

    fn implicit_query_parameters() -> Vec<ParameterSpec> {
        vec![page_query_parameter()]
    }

    fn schema(registry: &mut SchemaRegistry) -> Value {
        let item = T::schema_ref(registry);
        let link = paginator_link_schema(registry);
        json!({
            "type": "object",
            "properties": {
                "current_page": { "type": "integer", "minimum": 1 },
                "data": { "type": "array", "items": item },
                "first_page_url": { "type": "string", "format": "uri" },
                "from": { "type": ["integer", "null"] },
                "last_page": { "type": "integer", "minimum": 1 },
                "last_page_url": { "type": "string", "format": "uri" },
                "links": { "type": "array", "items": link },
                "next_page_url": { "type": ["string", "null"], "format": "uri" },
                "path": { "type": "string" },
                "per_page": { "type": "integer", "minimum": 1 },
                "prev_page_url": { "type": ["string", "null"], "format": "uri" },
                "to": { "type": ["integer", "null"] },
                "total": { "type": "integer", "minimum": 0 }
            },
            "required": [
                "current_page",
                "data",
                "first_page_url",
                "from",
                "last_page",
                "last_page_url",
                "links",
                "next_page_url",
                "path",
                "per_page",
                "prev_page_url",
                "to",
                "total"
            ]
        })
    }
}

impl<T: OpenApiSchema> OpenApiSchema for SimplePaginator<T> {
    fn schema_name() -> Option<String> {
        Some(format!("{}SimplePaginator", short_type_name::<T>()))
    }

    fn implicit_query_parameters() -> Vec<ParameterSpec> {
        vec![page_query_parameter()]
    }

    fn schema(registry: &mut SchemaRegistry) -> Value {
        let item = T::schema_ref(registry);
        json!({
            "type": "object",
            "properties": {
                "current_page": { "type": "integer", "minimum": 1 },
                "current_page_url": { "type": "string", "format": "uri" },
                "data": { "type": "array", "items": item },
                "first_page_url": { "type": "string", "format": "uri" },
                "from": { "type": ["integer", "null"] },
                "next_page_url": { "type": ["string", "null"], "format": "uri" },
                "path": { "type": "string" },
                "per_page": { "type": "integer", "minimum": 1 },
                "prev_page_url": { "type": ["string", "null"], "format": "uri" },
                "to": { "type": ["integer", "null"] }
            },
            "required": [
                "current_page",
                "current_page_url",
                "data",
                "first_page_url",
                "from",
                "next_page_url",
                "path",
                "per_page",
                "prev_page_url",
                "to"
            ]
        })
    }
}

fn page_query_parameter() -> ParameterSpec {
    ParameterSpec::query(
        "page",
        json!({ "type": "integer", "minimum": 1, "default": 1 }),
    )
    .description("Page number for paginated results.")
}

// --- Database, Model Relations, and CursorPaginator ---
// Automatically activated whenever the downstream app enables a `laravel-rust` database feature.
laravel::__database! {
    use laravel::db::{Json as DbJson, Vector};
    use laravel::model::{
        BelongsTo, BelongsToMany, HasMany, HasManyThrough, HasOne, HasOneThrough, JoinItem, Joined,
        Morph, MorphKey, MorphMany, MorphOne, MorphTo, MorphToMany, MorphType, MorphedByMany,
    };
    use laravel::pagination::CursorPaginator;

    impl<E: Morph + 'static> OpenApiSchema for MorphType<E> {
        fn schema(_: &mut SchemaRegistry) -> Value {
            let names: Vec<&str> = E::__VARIANTS.iter().map(|v| v.morph_name()).collect();
            if names.is_empty() {
                json!({ "type": "string" })
            } else {
                json!({ "type": "string", "enum": names })
            }
        }
    }

    impl<E: Morph + 'static> OpenApiSchema for MorphKey<E>
    where
        E::Key: OpenApiSchema,
    {
        fn schema(registry: &mut SchemaRegistry) -> Value {
            json!({
                "type": "object",
                "properties": {
                    "type": <MorphType<E> as OpenApiSchema>::schema(registry),
                    "id": <E::Key as OpenApiSchema>::schema_ref(registry),
                },
                "required": ["type", "id"]
            })
        }
    }

    impl<T: OpenApiSchema> OpenApiSchema for DbJson<T> {
        const IS_NULLABLE: bool = T::IS_NULLABLE;
        const IS_OPTIONAL_FIELD: bool = T::IS_OPTIONAL_FIELD;
        const IS_OMISSIBLE: bool = T::IS_OMISSIBLE;

        fn schema(registry: &mut SchemaRegistry) -> Value {
            T::schema_ref(registry)
        }
    }

    impl OpenApiSchema for Vector {
        fn schema(_: &mut SchemaRegistry) -> Value {
            json!({ "type": "array", "items": { "type": "number" } })
        }
    }

    impl<T: OpenApiSchema> OpenApiSchema for CursorPaginator<T> {
        fn schema_name() -> Option<String> {
            Some(format!("{}CursorPaginator", short_type_name::<T>()))
        }

        fn implicit_query_parameters() -> Vec<ParameterSpec> {
            vec![
                ParameterSpec::query("cursor", json!({ "type": "string" }))
                    .description("Opaque cursor token for cursor-paginated results."),
            ]
        }

        fn schema(registry: &mut SchemaRegistry) -> Value {
            let item = T::schema_ref(registry);
            json!({
                "type": "object",
                "properties": {
                    "data": { "type": "array", "items": item },
                    "path": { "type": "string" },
                    "per_page": { "type": "integer", "minimum": 1 },
                    "next_cursor": { "type": ["string", "null"] },
                    "next_page_url": { "type": ["string", "null"], "format": "uri" },
                    "prev_cursor": { "type": ["string", "null"] },
                    "prev_page_url": { "type": ["string", "null"], "format": "uri" }
                },
                "required": [
                    "data",
                    "path",
                    "per_page",
                    "next_cursor",
                    "next_page_url",
                    "prev_cursor",
                    "prev_page_url"
                ]
            })
        }
    }

    impl<N: OpenApiSchema, J: OpenApiSchema> OpenApiSchema for Joined<N, J> {
        fn schema(registry: &mut SchemaRegistry) -> Value {
            json!({
                "allOf": [
                    N::schema_ref(registry),
                    {
                        "type": "object",
                        "properties": {
                            "join": J::schema_ref(registry)
                        },
                        "required": ["join"]
                    }
                ]
            })
        }
    }

    fn relation_aggregate_properties(field_name: &str) -> Vec<(String, Value)> {
        vec![
            (
                format!("{field_name}_count"),
                json!({ "type": "integer", "minimum": 0 }),
            ),
            (
                format!("{field_name}_exists"),
                json!({ "type": "boolean" }),
            ),
        ]
    }

    macro_rules! impl_single_relation {
        ($($rel:ident),+ $(,)?) => {
            $(
                impl<T: OpenApiSchema> OpenApiSchema for $rel<T> {
                    const IS_OPTIONAL_FIELD: bool = true;
                    const IS_NULLABLE: bool = T::IS_NULLABLE;

                    fn schema(registry: &mut SchemaRegistry) -> Value {
                        T::schema_ref(registry)
                    }

                    fn extra_object_properties(
                        field_name: &str,
                        _registry: &mut SchemaRegistry,
                    ) -> Vec<(String, Value)> {
                        relation_aggregate_properties(field_name)
                    }
                }
            )+
        };
    }

    impl_single_relation!(HasOne, BelongsTo, MorphOne, HasOneThrough);

    impl<T: OpenApiSchema> OpenApiSchema for MorphTo<T> {
        const IS_OPTIONAL_FIELD: bool = true;
        const IS_NULLABLE: bool = T::IS_NULLABLE;

        fn schema(registry: &mut SchemaRegistry) -> Value {
            T::schema_ref(registry)
        }
    }

    macro_rules! impl_many_relation {
        ($($rel:ident),+ $(,)?) => {
            $(
                impl<T: OpenApiSchema> OpenApiSchema for $rel<T> {
                    const IS_OPTIONAL_FIELD: bool = true;

                    fn schema(registry: &mut SchemaRegistry) -> Value {
                        json!({
                            "type": "array",
                            "items": T::schema_ref(registry),
                        })
                    }

                    fn extra_object_properties(
                        field_name: &str,
                        _registry: &mut SchemaRegistry,
                    ) -> Vec<(String, Value)> {
                        relation_aggregate_properties(field_name)
                    }
                }
            )+
        };
    }

    impl_many_relation!(HasMany, MorphMany, HasManyThrough);

    macro_rules! impl_many_to_many_relation {
        ($($rel:ident),+ $(,)?) => {
            $(
                impl<T: 'static, J: 'static> OpenApiSchema for $rel<T, J>
                where
                    J: JoinItem<T>,
                    <J as JoinItem<T>>::Item: OpenApiSchema,
                {
                    const IS_OPTIONAL_FIELD: bool = true;

                    fn schema(registry: &mut SchemaRegistry) -> Value {
                        json!({
                            "type": "array",
                            "items": <<J as JoinItem<T>>::Item as OpenApiSchema>::schema_ref(registry),
                        })
                    }

                    fn extra_object_properties(
                        field_name: &str,
                        _registry: &mut SchemaRegistry,
                    ) -> Vec<(String, Value)> {
                        relation_aggregate_properties(field_name)
                    }
                }
            )+
        };
    }

    impl_many_to_many_relation!(BelongsToMany, MorphToMany, MorphedByMany);
}
