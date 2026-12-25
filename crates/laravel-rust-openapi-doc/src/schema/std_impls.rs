//! Standard library & common serde/JSON implementations of [`OpenApiSchema`].

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::num::{
    NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroIsize, NonZeroU8, NonZeroU16, NonZeroU32,
    NonZeroU64, NonZeroUsize,
};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use indexmap::IndexMap;
use serde_json::{Value, json};

use crate::schema::{OpenApiSchema, SchemaRegistry, make_nullable};
use crate::spec::EncodingSpec;

impl OpenApiSchema for () {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "null" })
    }

    fn as_positional_path_schemas(_: &mut SchemaRegistry) -> Option<Vec<(Value, bool)>> {
        Some(Vec::new())
    }
}

impl OpenApiSchema for bool {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "boolean" })
    }
}

impl OpenApiSchema for char {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "minLength": 1, "maxLength": 1 })
    }
}

impl OpenApiSchema for String {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string" })
    }
}

impl OpenApiSchema for str {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string" })
    }
}

impl OpenApiSchema for &'static str {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string" })
    }
}

impl OpenApiSchema for Path {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string" })
    }
}

impl OpenApiSchema for PathBuf {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string" })
    }
}

impl OpenApiSchema for IpAddr {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string" })
    }
}

impl OpenApiSchema for Ipv4Addr {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "format": "ipv4" })
    }
}

impl OpenApiSchema for Ipv6Addr {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "string", "format": "ipv6" })
    }
}

macro_rules! impl_signed_int {
    ($($ty:ty => $fmt:literal),* $(,)?) => {
        $(
            impl OpenApiSchema for $ty {
                fn schema(_: &mut SchemaRegistry) -> Value {
                    json!({ "type": "integer", "format": $fmt })
                }
            }
        )*
    };
}

impl_signed_int!(
    i8 => "int8",
    i16 => "int16",
    i32 => "int32",
    i64 => "int64",
    i128 => "int128",
    isize => "int64",
);

macro_rules! impl_unsigned_int {
    ($($ty:ty => $fmt:literal),* $(,)?) => {
        $(
            impl OpenApiSchema for $ty {
                fn schema(_: &mut SchemaRegistry) -> Value {
                    json!({ "type": "integer", "format": $fmt, "minimum": 0 })
                }
            }
        )*
    };
}

impl_unsigned_int!(
    u8 => "uint8",
    u16 => "uint16",
    u32 => "uint32",
    u64 => "uint64",
    u128 => "uint128",
    usize => "uint64",
);

macro_rules! impl_nonzero_unsigned {
    ($($ty:ty => $fmt:literal),* $(,)?) => {
        $(
            impl OpenApiSchema for $ty {
                fn schema(_: &mut SchemaRegistry) -> Value {
                    json!({ "type": "integer", "format": $fmt, "minimum": 1 })
                }
            }
        )*
    };
}

impl_nonzero_unsigned!(
    NonZeroU8 => "uint8",
    NonZeroU16 => "uint16",
    NonZeroU32 => "uint32",
    NonZeroU64 => "uint64",
    NonZeroUsize => "uint64",
);

macro_rules! impl_nonzero_signed {
    ($($ty:ty => $fmt:literal),* $(,)?) => {
        $(
            impl OpenApiSchema for $ty {
                fn schema(_: &mut SchemaRegistry) -> Value {
                    json!({ "type": "integer", "format": $fmt })
                }
            }
        )*
    };
}

impl_nonzero_signed!(
    NonZeroI8 => "int8",
    NonZeroI16 => "int16",
    NonZeroI32 => "int32",
    NonZeroI64 => "int64",
    NonZeroIsize => "int64",
);

impl OpenApiSchema for f32 {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "number", "format": "float" })
    }
}

impl OpenApiSchema for f64 {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "number", "format": "double" })
    }
}

impl OpenApiSchema for std::time::Duration {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({
            "type": "object",
            "properties": {
                "secs": { "type": "integer", "format": "uint64", "minimum": 0 },
                "nanos": { "type": "integer", "format": "uint32", "minimum": 0, "maximum": 999_999_999 }
            },
            "required": ["secs", "nanos"]
        })
    }
}

impl OpenApiSchema for Value {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({})
    }
}

impl OpenApiSchema for serde_json::Map<String, Value> {
    fn schema(_: &mut SchemaRegistry) -> Value {
        json!({ "type": "object", "additionalProperties": true })
    }
}

impl<T: OpenApiSchema> OpenApiSchema for Option<T> {
    const IS_NULLABLE: bool = true;
    const IS_OPTIONAL_FIELD: bool = false;
    const IS_FILE_UPLOAD: bool = T::IS_FILE_UPLOAD;

    fn has_file_uploads() -> bool {
        T::has_file_uploads()
    }

    fn property_encodings(registry: &mut SchemaRegistry) -> IndexMap<String, EncodingSpec> {
        T::property_encodings(registry)
    }

    fn schema(registry: &mut SchemaRegistry) -> Value {
        make_nullable(T::schema_ref(registry))
    }

    fn as_positional_path_schemas(registry: &mut SchemaRegistry) -> Option<Vec<(Value, bool)>> {
        Some(vec![(T::schema_ref(registry), false)])
    }
}

impl<T: OpenApiSchema> OpenApiSchema for Vec<T> {
    const IS_FILE_UPLOAD: bool = T::IS_FILE_UPLOAD;

    fn has_file_uploads() -> bool {
        T::has_file_uploads()
    }

    fn schema(registry: &mut SchemaRegistry) -> Value {
        json!({
            "type": "array",
            "items": T::schema_ref(registry),
        })
    }
}

impl<T: OpenApiSchema, const N: usize> OpenApiSchema for [T; N] {
    const IS_FILE_UPLOAD: bool = T::IS_FILE_UPLOAD;

    fn has_file_uploads() -> bool {
        T::has_file_uploads()
    }

    fn schema(registry: &mut SchemaRegistry) -> Value {
        json!({
            "type": "array",
            "items": T::schema_ref(registry),
            "minItems": N,
            "maxItems": N,
        })
    }
}

impl<T: OpenApiSchema, S: std::hash::BuildHasher + 'static> OpenApiSchema for HashSet<T, S> {
    fn schema(registry: &mut SchemaRegistry) -> Value {
        json!({
            "type": "array",
            "items": T::schema_ref(registry),
            "uniqueItems": true,
        })
    }
}

impl<T: OpenApiSchema> OpenApiSchema for BTreeSet<T> {
    fn schema(registry: &mut SchemaRegistry) -> Value {
        json!({
            "type": "array",
            "items": T::schema_ref(registry),
            "uniqueItems": true,
        })
    }
}

impl<K: 'static, V: OpenApiSchema, S: std::hash::BuildHasher + 'static> OpenApiSchema
    for HashMap<K, V, S>
{
    fn schema(registry: &mut SchemaRegistry) -> Value {
        json!({
            "type": "object",
            "additionalProperties": V::schema_ref(registry),
        })
    }
}

impl<K: 'static, V: OpenApiSchema> OpenApiSchema for BTreeMap<K, V> {
    fn schema(registry: &mut SchemaRegistry) -> Value {
        json!({
            "type": "object",
            "additionalProperties": V::schema_ref(registry),
        })
    }
}

impl<K: 'static, V: OpenApiSchema> OpenApiSchema for IndexMap<K, V> {
    fn schema(registry: &mut SchemaRegistry) -> Value {
        json!({
            "type": "object",
            "additionalProperties": V::schema_ref(registry),
        })
    }
}

impl<T: OpenApiSchema + ?Sized> OpenApiSchema for Box<T> {
    const IS_NULLABLE: bool = T::IS_NULLABLE;
    const IS_OPTIONAL_FIELD: bool = T::IS_OPTIONAL_FIELD;
    const IS_OMISSIBLE: bool = T::IS_OMISSIBLE;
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

impl<T: OpenApiSchema + ?Sized> OpenApiSchema for Arc<T> {
    const IS_NULLABLE: bool = T::IS_NULLABLE;
    const IS_OPTIONAL_FIELD: bool = T::IS_OPTIONAL_FIELD;
    const IS_OMISSIBLE: bool = T::IS_OMISSIBLE;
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

impl<T: OpenApiSchema + ?Sized> OpenApiSchema for Rc<T> {
    const IS_NULLABLE: bool = T::IS_NULLABLE;
    const IS_OPTIONAL_FIELD: bool = T::IS_OPTIONAL_FIELD;
    const IS_OMISSIBLE: bool = T::IS_OMISSIBLE;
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

impl<T: OpenApiSchema + ToOwned + ?Sized + 'static> OpenApiSchema for Cow<'static, T> {
    const IS_NULLABLE: bool = T::IS_NULLABLE;
    const IS_OPTIONAL_FIELD: bool = T::IS_OPTIONAL_FIELD;
    const IS_OMISSIBLE: bool = T::IS_OMISSIBLE;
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

macro_rules! impl_tuple_schema {
    ($($T:ident),+) => {
        impl<$($T: OpenApiSchema),+> OpenApiSchema for ($($T,)+) {
            fn schema(registry: &mut SchemaRegistry) -> Value {
                let items = vec![$($T::schema_ref(registry)),+];
                let len = items.len();
                json!({
                    "type": "array",
                    "prefixItems": items,
                    "minItems": len,
                    "maxItems": len,
                })
            }

            fn as_positional_path_schemas(
                registry: &mut SchemaRegistry,
            ) -> Option<Vec<(Value, bool)>> {
                let mut out = Vec::new();
                $(
                    if let Some(parts) = $T::as_positional_path_schemas(registry) {
                        out.extend(parts);
                    } else {
                        out.push(($T::schema_ref(registry), !$T::IS_NULLABLE));
                    }
                )+
                Some(out)
            }
        }
    };
}

impl_tuple_schema!(A);
impl_tuple_schema!(A, B);
impl_tuple_schema!(A, B, C);
impl_tuple_schema!(A, B, C, D);
impl_tuple_schema!(A, B, C, D, E);
impl_tuple_schema!(A, B, C, D, E, F);
impl_tuple_schema!(A, B, C, D, E, F, G);
impl_tuple_schema!(A, B, C, D, E, F, G, H);
