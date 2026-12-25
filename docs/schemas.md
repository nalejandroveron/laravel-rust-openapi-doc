# Schemas, Validation & Models

`#[derive(OpenApiSchema)]` works directly below `#[laravel::input]`, `#[laravel::query]`, `#[model]`, or on plain DTOs and enums. It translates `#[validate(...)]`, `#[serde(...)]`, `#[default]`, `///` doc comments, and Laravel built-in types into OpenAPI 3.1.0 / JSON Schema 2020-12.

```rust
use laravel::prelude::*;
use laravel_rust_openapi_doc::prelude::*;

/// Create a new project.
#[laravel::input]
#[derive(OpenApiSchema)]
#[validate(anyone)]
pub struct CreateProject {
    #[validate(required, min_length(3), max_length(100))]
    pub name: String,
    #[validate(required, email)]
    pub owner_email: String,
}
```

Built-in Laravel types are handled out of the box: `Uuid`, `Timestamp`, `ExactDuration`, `Password`, `Sometimes<T>`, `UploadedFile`, `Paginator<T>`, `SimplePaginator<T>`, `CursorPaginator<T>`, `MorphType<E>` / `MorphKey<E>` (using exact `#[morph]` name enums), and model relations (`Joined`, `HasOne`, `HasMany`, `BelongsTo`, `BelongsToMany`, etc.).

## Nullability, Optionality & Wire Semantics

In OpenAPI 3.1 / JSON Schema 2020-12, a property that is both nullable and omitted from `required` has **three** states (`value`, `null`, or key omitted), which causes strict client generators to emit tri-state types such as `Option<Option<T>>` or `T | null | undefined`.

`#[derive(OpenApiSchema)]` decouples **nullability** (`IS_NULLABLE`) from **omissibility** (`IS_OPTIONAL_FIELD`) to match `serde` and `laravel-rust` wire semantics:

| Field Type / Attributes | In `required`? | JSON Schema | Wire States |
| --- | --- | --- | --- |
| `T` | Yes | `T` | Value |
| `Option<T>` | Yes | `T \| null` | Value or `null` (2 states) |
| `Option<T>` + `#[serde(skip_serializing_if = "Option::is_none")]` (or `std::option::Option::is_none` / `core::option::Option::is_none`) | No | `T` (non-null) | Value or omitted (2 states) |
| `Option<T>` + `#[serde(default)]` / `#[default]` / `#[openapi(optional)]` | No | `T \| null` | Value, `null`, or omitted |
| `Sometimes<T>` (with or without `#[validate(required)]`) | No | `T` (non-null) | Value or omitted (2 states) |
| `Sometimes<Option<T>>` | No | `T \| null` | Value, `null`, or omitted (intentional 3-state) |
| `Vec<T>` / other `T` + `#[serde(skip_serializing_if = "...")]` (e.g. `Vec::is_empty`) | No | `T` (preserved) | Value or omitted |
| Model relations (`HasOne`, `BelongsTo`, `HasMany`, etc.) | No | Relation schema | Loaded value or omitted |
| `Query<T>` field `Option<T>` | `required: false` | `T` (non-null) | Present or absent query param (unless `#[openapi(required)]` or `#[validate(required)]`) |

- `#[openapi(required)]` and `#[openapi(optional)]` always override the inferred requirement.
- Wrapper types (`Box<T>`, `Arc<T>`, `Rc<T>`, `Cow<T>`, `DbJson<T>`, and 1-field newtype structs) forward `IS_NULLABLE`, `IS_OPTIONAL_FIELD`, and `IS_OMISSIBLE`.
- **Breaking change note for request DTOs**: bare `Option<T>` fields in `#[laravel::input]` or `Json<T>` structs are now included in `required` (nullable) rather than omitted from `required`. If a JSON request field may be omitted by callers, use `Sometimes<T>` (or `Sometimes<Option<T>>` for tri-state `PATCH` payloads), `#[serde(default)]`, or `#[openapi(optional)]`. `Query<T>` structs are unaffected—`Option<T>` query fields remain `required: false` with non-null schemas.

## Validation Rules (`#[validate]` & `#[transform]`)

`#[validate(...)]` rules are translated into JSON Schema 2020-12 keywords and readable validation notes:

| Category | Supported Rules |
| --- | --- |
| **Text & formats** | `email`, `url` / `url("https", ...)`, `uuid` / `uuid(7)`, `ulid`, `ip`/`ipv4`/`ipv6`, `mac_address`, `json` (`contentMediaType: "application/json"`), `base64` (`contentEncoding: "base64"`), `hex_color`, `min_length`/`max_length`, `digits`/`digits_between`/`min_digits`/`max_digits`, `one_of([...])` (`enum`, auto-appending `null` on `Option<T>`), `not_one_of([...])` (`not.enum`), `regex(...)` (normalizes `\A`/`\z` to `^`/`$`), `not_regex(...)`, `alpha`/`alpha_num`/`alpha_dash` (Unicode by default; ASCII when paired with `ascii`), `starts_with`/`ends_with`/`doesnt_start_with`/`doesnt_end_with`, `same`/`different`, `lowercase`/`uppercase`, `password` / `password(...)` / `current_password` |
| **Numbers & dates** | `min_value`/`max_value`/`between`/`multiple_of`, `decimal(n)` / `decimal(min, max)`, `gt`/`gte`/`lt`/`lte`, `date`/`datetime`/`date_format(...)`/`timezone`, `after*`/`before*`/`date_equals`, `after_today`/`today_or_after`/`before_today`/`today_or_before` |
| **Files** | `file`, `image` (`contentMediaType: "image/*"`), `mimes(...)`, `extensions(...)`, `min_kilobytes(n)`, `max_kilobytes(n)` |
| **Lists & maps** | `min_items`/`max_items`/`distinct`/`list`, `contains([...])`, `doesnt_contain([...])`, `allowed_keys(...)` (`propertyNames`), `required_keys(...)` (`required`), recursive `each(...)` (including `.label(...)` on `items` or `additionalProperties`) |
| **Presence & conditionals** | `required`, `confirmed`, `filled`/`present`/`missing`/`prohibited`, `accepted`/`declined`/`accepted_if`/`declined_if`, `required_if*`/`required_unless`/`required_with*`/`required_without*`, `prohibited_if*`/`prohibited_unless`/`prohibits`, `present_if*`/`present_unless`/`present_with*`, `missing_if*`/`missing_unless`/`missing_with*`, `unique`/`exists`, `label = "..."` (`title`), `#[transform(lowercase \| uppercase)]` |
| **Container auth** | `#[validate(authenticated)]` sets `REQUIRES_AUTH` (marks operation authenticated + `401`); `#[validate(authorize(...))]` sets `REQUIRES_AUTHORIZATION` (`403`) |

Notes:
- **`Sometimes<T>` (`PATCH` inputs)** stays omissible (not in `required`) even when paired with `#[validate(required)]`, matching Laravel's "non-empty if present" semantics.
- Chained `.message(...)`, `ignore = ...`, `filter = ...`, and custom rule expressions are tolerated without dropping sibling rules.

## Serde Attributes

`#[derive(OpenApiSchema)]` respects standard `#[serde(...)]` attributes:
- `rename` and `rename_all` (also applied to relation aggregate fields such as `blogPostsCount` / `blogPostsExists`)
- `skip`, `skip_serializing`, `skip_deserializing` (`readOnly: true`), `skip_serializing_if` (omits from `required` on both structs and enum struct variants, and strips `null` when targeting `Option::is_none` / `std::option::Option::is_none` / `core::option::Option::is_none`), `default` (container and field, on both structs and enum struct variants)
- `deny_unknown_fields` (`"additionalProperties": false` on structs and struct variants)
- `flatten`, `transparent`, and internally/adjacently/externally/untagged enums

## Models & Custom Route Keys

Placing `#[derive(OpenApiSchema)]` below `#[model]` automatically implements `OpenApiInput` on the model:
- Handlers can extract `post: Post` directly (not only `Bound<Post>`), inferring the typed path parameter and `404` response.
- Custom route keys like `/blog/{post:slug}` or `/posts/{post:uuid}` resolve their schema from the named model field instead of `RouteModel::Key`.
- For manual `RouteModel` types without `#[model]`, add `#[openapi(model)]`.

## OpenAPI 3.1.0 & JSON Schema 2020-12 Keywords

Both container-level and field-level `#[openapi(...)]` (as well as `FieldConstraints`) support OpenAPI 3.1.0 schema metadata and JSON Schema 2020-12 keywords:

- **OpenAPI schema metadata**: `deprecated`, `xml(...)` (`XmlSpec`), `external_docs(...)` (`ExternalDocumentation`), `discriminator`, `extension(key = "x-...", value = ...)`
- **JSON Schema 2020-12**: `example` / `examples` (always emits `"examples": [...]` rather than deprecated 3.0 `"example"`), `exclusive_minimum`, `exclusive_maximum`, `content_encoding`, `content_media_type`, `content_schema`, `min_properties`, `max_properties`, `additional_properties`, `pattern_property(...)`, `dependent_required(...)`, `dependent_schema(...)`

```rust
#[derive(serde::Serialize, serde::Deserialize, OpenApiSchema)]
#[serde(deny_unknown_fields)]
#[openapi(
    xml(name = "Checkout", namespace = "https://example.com/ns/checkout", prefix = "chk"),
    external_docs(url = "https://docs.example.com/checkout", description = "Checkout schema"),
    examples = [{ "amount": 25.5, "encoded_config": "e30=" }],
    min_properties = 2,
    max_properties = 10,
    pattern_property(pattern = "^x_meta_", schema = String),
    dependent_required(field = "credit_card", requires = ["billing_zip"]),
    dependent_schema(field = "credit_card", schema = BillingRequirement),
    extension(key = "x-schema-tier", value = "pci"),
)]
pub struct StrictCheckout {
    #[openapi(exclusive_minimum = 0, exclusive_maximum = 10000.0, examples = [9.99, 49.99], xml(attribute))]
    pub amount: f64,
    #[openapi(content_encoding = "base64url", content_media_type = "application/json", content_schema = EmbeddedConfig)]
    pub encoded_config: String,
    pub credit_card: Option<String>,
    pub billing_zip: Option<String>,
}
```

## Tagged Enum Discriminators

How `discriminator` is emitted depends on the serde enum representation:

| Enum Representation | Emitted OpenAPI Output |
| --- | --- |
| Internally tagged (`#[serde(tag = "...")]`) with `$ref` newtype variants (including via `Box<T>`, `Arc<T>`, `#[serde(transparent)]`, or generics) | `oneOf` (each variant wrapped in `allOf` with the tag `const`) + `discriminator.propertyName` + `discriminator.mapping` using serialized wire names |
| Internally tagged with inline variants, or adjacently tagged (`#[serde(tag = "...", content = "...")]`) | `oneOf` + `discriminator.propertyName` (no `mapping`) |
| Unit, externally tagged, or `#[serde(untagged)]` enums | No `discriminator` |

```rust
#[derive(serde::Serialize, OpenApiSchema)]
pub struct CardPayment { pub last4: String }

#[derive(serde::Serialize, OpenApiSchema)]
pub struct BankPayment { pub iban: String }

#[derive(serde::Serialize, OpenApiSchema)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum PaymentMethod {
    Card(CardPayment),
    Bank(BankPayment),
}
// Emits `oneOf` + `discriminator`:
// { "propertyName": "method", "mapping": { "card": "#/components/schemas/CardPayment", "bank": "#/components/schemas/BankPayment" } }
```

---

[Back to README](../README.md)
