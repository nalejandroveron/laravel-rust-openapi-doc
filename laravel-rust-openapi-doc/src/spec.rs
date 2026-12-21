//! Typed OpenAPI 3.1.0 document model.

use indexmap::IndexMap;
use serde::Serialize;
use serde_json::Value;

/// OpenAPI 3.1.0 specification version string.
pub const OPENAPI_VERSION: &str = "3.1.0";

/// Default JSON Schema 2020-12 dialect URI (`jsonSchemaDialect` default in OpenAPI 3.1.0).
pub const JSON_SCHEMA_DIALECT_2020_12: &str = "https://json-schema.org/draft/2020-12/schema";

/// Official OpenAPI 3.1.0 base JSON Schema dialect URI.
pub const OPENAPI_JSON_SCHEMA_DIALECT: &str = "https://spec.openapis.org/oas/3.1/dialect/base";

/// Normalize an OpenAPI specification extension key so it always begins with `"x-"`.
pub(crate) fn normalize_extension_key(key: impl Into<String>) -> String {
    let key = key.into();
    if key.starts_with("x-") {
        key
    } else {
        format!("x-{key}")
    }
}

/// OpenAPI 3.1.0 External Documentation Object (`externalDocs`).
///
/// Allowed on the root [`OpenApiSpec`], [`OperationSpec`], [`Tag`], and schema objects.
///
/// ```
/// use laravel_rust_openapi_doc::ExternalDocumentation;
///
/// let docs = ExternalDocumentation::new("https://docs.example.com/api")
///     .description("Complete API reference guide");
/// assert_eq!(docs.url, "https://docs.example.com/api");
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExternalDocumentation {
    /// URL for the target documentation (must be a valid URL).
    pub url: String,
    /// Optional short description of the target documentation (supports CommonMark).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl ExternalDocumentation {
    /// Create an external documentation link with a URL.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            description: None,
            extensions: IndexMap::new(),
        }
    }

    /// Attach a human-readable description (supports CommonMark).
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// OpenAPI 3.1.0 Reference Object (`$ref` with optional sibling `summary` and `description`).
///
/// Used to reference reusable non-schema objects in `components` (`responses`, `parameters`,
/// `examples`, `requestBodies`, `headers`, `securitySchemes`, `links`, `callbacks`).
///
/// ```
/// use laravel_rust_openapi_doc::Reference;
///
/// let not_found = Reference::response("NotFound")
///     .summary("Missing resource")
///     .description("Returned when the requested record does not exist.");
/// assert_eq!(not_found.ref_path, "#/components/responses/NotFound");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reference {
    /// Reference identifier URI (e.g. `"#/components/responses/NotFound"`).
    #[serde(rename = "$ref")]
    pub ref_path: String,
    /// Short summary overriding the referenced component's summary (OpenAPI 3.1.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Description overriding the referenced component's description (OpenAPI 3.1.0, CommonMark).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Reference {
    /// Create a `$ref` Reference Object pointing to an arbitrary URI/JSON Pointer.
    pub fn new(ref_path: impl Into<String>) -> Self {
        Self {
            ref_path: ref_path.into(),
            summary: None,
            description: None,
        }
    }

    /// Create a `$ref` pointing to `#/components/<section>/<name>`.
    pub fn component(section: &str, name: impl AsRef<str>) -> Self {
        Self::new(format!("#/components/{section}/{}", name.as_ref()))
    }

    /// Create a `$ref` pointing to `#/components/responses/<name>`.
    pub fn response(name: impl AsRef<str>) -> Self {
        Self::component("responses", name)
    }

    /// Create a `$ref` pointing to `#/components/parameters/<name>`.
    pub fn parameter(name: impl AsRef<str>) -> Self {
        Self::component("parameters", name)
    }

    /// Create a `$ref` pointing to `#/components/examples/<name>`.
    pub fn example(name: impl AsRef<str>) -> Self {
        Self::component("examples", name)
    }

    /// Create a `$ref` pointing to `#/components/requestBodies/<name>`.
    pub fn request_body(name: impl AsRef<str>) -> Self {
        Self::component("requestBodies", name)
    }

    /// Create a `$ref` pointing to `#/components/headers/<name>`.
    pub fn header(name: impl AsRef<str>) -> Self {
        Self::component("headers", name)
    }

    /// Create a `$ref` pointing to `#/components/securitySchemes/<name>`.
    pub fn security_scheme(name: impl AsRef<str>) -> Self {
        Self::component("securitySchemes", name)
    }

    /// Create a `$ref` pointing to `#/components/links/<name>`.
    pub fn link(name: impl AsRef<str>) -> Self {
        Self::component("links", name)
    }

    /// Create a `$ref` pointing to `#/components/callbacks/<name>`.
    pub fn callback(name: impl AsRef<str>) -> Self {
        Self::component("callbacks", name)
    }

    /// Set a sibling `summary` overriding the referenced component's summary (OpenAPI 3.1.0).
    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// Set a sibling `description` overriding the referenced component's description (OpenAPI 3.1.0).
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

/// Either an inline OpenAPI object `T` or an OpenAPI 3.1.0 [`Reference`] object.
///
/// Serializes transparently via `#[serde(untagged)]` as either `{ "$ref": "...", ... }` or the
/// inline object `T`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum RefOr<T> {
    /// A `$ref` Reference Object.
    Ref(Reference),
    /// An inline component object.
    Item(T),
}

impl<T> RefOr<T> {
    /// Construct a [`RefOr::Ref`] pointing to `ref_path`.
    pub fn reference(ref_path: impl Into<String>) -> Self {
        Self::Ref(Reference::new(ref_path))
    }

    /// Returns `true` if this entry is a [`Reference`].
    pub fn is_ref(&self) -> bool {
        matches!(self, Self::Ref(_))
    }

    /// Borrow the underlying [`Reference`] if this is [`RefOr::Ref`].
    pub fn as_reference(&self) -> Option<&Reference> {
        match self {
            Self::Ref(r) => Some(r),
            Self::Item(_) => None,
        }
    }

    /// Mutably borrow the underlying [`Reference`] if this is [`RefOr::Ref`].
    pub fn as_reference_mut(&mut self) -> Option<&mut Reference> {
        match self {
            Self::Ref(r) => Some(r),
            Self::Item(_) => None,
        }
    }

    /// Borrow the inline item `T` if this is [`RefOr::Item`].
    pub fn as_item(&self) -> Option<&T> {
        match self {
            Self::Item(item) => Some(item),
            Self::Ref(_) => None,
        }
    }

    /// Mutably borrow the inline item `T` if this is [`RefOr::Item`].
    pub fn as_item_mut(&mut self) -> Option<&mut T> {
        match self {
            Self::Item(item) => Some(item),
            Self::Ref(_) => None,
        }
    }
}

impl<T> From<Reference> for RefOr<T> {
    fn from(reference: Reference) -> Self {
        Self::Ref(reference)
    }
}

macro_rules! impl_from_item_for_ref_or {
    ($($ty:ty),* $(,)?) => {
        $(
            impl From<$ty> for RefOr<$ty> {
                fn from(item: $ty) -> Self {
                    Self::Item(item)
                }
            }
        )*
    };
}

impl_from_item_for_ref_or!(
    ResponseSpec,
    ParameterSpec,
    ExampleSpec,
    RequestBodySpec,
    HeaderSpec,
    SecuritySchemeSpec,
    LinkSpec,
    CallbackSpec,
);

/// Root OpenAPI 3.1.0 specification document.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OpenApiSpec {
    /// OpenAPI Specification version (`"3.1.0"`).
    pub openapi: String,
    /// Metadata about the API.
    pub info: Info,
    /// Default value for the `$schema` keyword within Schema Objects (OpenAPI 3.1.0).
    #[serde(rename = "jsonSchemaDialect", skip_serializing_if = "Option::is_none")]
    pub json_schema_dialect: Option<String>,
    /// Connectivity information for target servers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub servers: Vec<Server>,
    /// Available paths and operations for the API.
    pub paths: IndexMap<String, PathItem>,
    /// Incoming webhooks that may be received as part of this API (OpenAPI 3.1.0).
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub webhooks: IndexMap<String, PathItem>,
    /// Reusable schemas, responses, parameters, examples, request bodies, headers, security
    /// schemes, links, callbacks, and path items.
    #[serde(skip_serializing_if = "Components::is_empty")]
    pub components: Components,
    /// Global security requirements applied to all operations unless overridden.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub security: Vec<IndexMap<String, Vec<String>>>,
    /// Metadata for tags used by operations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Tag>,
    /// Additional external documentation for the API.
    #[serde(rename = "externalDocs", skip_serializing_if = "Option::is_none")]
    pub external_docs: Option<ExternalDocumentation>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl OpenApiSpec {
    /// Set the default JSON Schema dialect URI (`jsonSchemaDialect`, OpenAPI 3.1.0).
    pub fn json_schema_dialect(mut self, dialect: impl Into<String>) -> Self {
        self.json_schema_dialect = Some(dialect.into());
        self
    }

    /// Attach root-level [`ExternalDocumentation`] (`externalDocs`).
    pub fn external_docs(mut self, docs: ExternalDocumentation) -> Self {
        self.external_docs = Some(docs);
        self
    }

    /// Attach a specification extension (`x-*` field) at the document root.
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields) at the document root.
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }

    /// Serialize the document as pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Serialize the document as compact JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Convert the document to a [`serde_json::Value`].
    pub fn to_value(&self) -> Result<Value, serde_json::Error> {
        serde_json::to_value(self)
    }
}

/// API metadata (`info` object).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Info {
    /// Title of the API.
    pub title: String,
    /// Version of the OpenAPI document.
    pub version: String,
    /// Short summary of the API.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Detailed description of the API (supports CommonMark).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// URL to the Terms of Service.
    #[serde(rename = "termsOfService", skip_serializing_if = "Option::is_none")]
    pub terms_of_service: Option<String>,
    /// Contact information for the exposed API.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contact: Option<Contact>,
    /// License information for the exposed API.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<License>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl Info {
    /// Create API metadata with the required `title` and `version`.
    pub fn new(title: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            version: version.into(),
            summary: None,
            description: None,
            terms_of_service: None,
            contact: None,
            license: None,
            extensions: IndexMap::new(),
        }
    }

    /// Set a short summary of the API.
    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// Set a detailed description of the API.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Set the URL to the Terms of Service.
    pub fn terms_of_service(mut self, url: impl Into<String>) -> Self {
        self.terms_of_service = Some(url.into());
        self
    }

    /// Attach contact metadata.
    pub fn contact(mut self, contact: Contact) -> Self {
        self.contact = Some(contact);
        self
    }

    /// Attach license metadata.
    pub fn license(mut self, license: License) -> Self {
        self.license = Some(license);
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// Contact information (`info.contact`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Contact {
    /// Identifying name of the contact person/organization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// URL pointing to contact information.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Email address of the contact person/organization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl Contact {
    /// Create an empty [`Contact`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the contact name.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Set the contact URL.
    pub fn url(mut self, url: impl Into<String>) -> Self {
        self.url = Some(url.into());
        self
    }

    /// Set the contact email address.
    pub fn email(mut self, email: impl Into<String>) -> Self {
        self.email = Some(email.into());
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// Mutually exclusive license terms locator (`identifier` or `url`) on [`License`].
///
/// OpenAPI 3.1.0 forbids setting both `license.identifier` and `license.url` simultaneously on
/// the same License Object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LicenseSource {
    /// SPDX license expression (`identifier`).
    Identifier(String),
    /// URL pointing to the license text (`url`).
    Url(String),
}

/// License information (`info.license`).
///
/// Enforces OpenAPI 3.1.0's mutual exclusivity between `identifier` (SPDX expression) and `url`
/// via [`LicenseSource`]: calling [`License::identifier`] clears any previously set `url`, and
/// calling [`License::url`] clears any previously set `identifier`.
///
/// ```
/// use laravel_rust_openapi_doc::License;
///
/// let mit = License::new("MIT").identifier("MIT");
/// assert_eq!(mit.spdx_identifier(), Some("MIT"));
/// assert_eq!(mit.license_url(), None);
///
/// // Switching to a URL replaces `identifier` so both can never be serialized together.
/// let mit_url = mit.url("https://opensource.org/licenses/MIT");
/// assert_eq!(mit_url.spdx_identifier(), None);
/// assert_eq!(mit_url.license_url(), Some("https://opensource.org/licenses/MIT"));
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct License {
    /// License name used for the API.
    pub name: String,
    /// Optional mutually exclusive SPDX `identifier` or license `url`.
    #[serde(flatten)]
    pub source: Option<LicenseSource>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl License {
    /// Create a [`License`] with the required license name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            source: None,
            extensions: IndexMap::new(),
        }
    }

    /// Create a [`License`] with an SPDX license expression (`identifier`).
    pub fn with_identifier(name: impl Into<String>, identifier: impl Into<String>) -> Self {
        Self::new(name).identifier(identifier)
    }

    /// Create a [`License`] with a URL pointing to the license text (`url`).
    pub fn with_url(name: impl Into<String>, url: impl Into<String>) -> Self {
        Self::new(name).url(url)
    }

    /// Set the SPDX license expression (`identifier`), replacing any previously set `url` to
    /// uphold OpenAPI 3.1.0 mutual exclusivity.
    pub fn identifier(mut self, identifier: impl Into<String>) -> Self {
        self.source = Some(LicenseSource::Identifier(identifier.into()));
        self
    }

    /// Set the URL to the license (`url`), replacing any previously set `identifier` to uphold
    /// OpenAPI 3.1.0 mutual exclusivity.
    pub fn url(mut self, url: impl Into<String>) -> Self {
        self.source = Some(LicenseSource::Url(url.into()));
        self
    }

    /// Return the SPDX license expression if `source` is [`LicenseSource::Identifier`].
    pub fn spdx_identifier(&self) -> Option<&str> {
        match &self.source {
            Some(LicenseSource::Identifier(id)) => Some(id.as_str()),
            _ => None,
        }
    }

    /// Return the license URL if `source` is [`LicenseSource::Url`].
    pub fn license_url(&self) -> Option<&str> {
        match &self.source {
            Some(LicenseSource::Url(url)) => Some(url.as_str()),
            _ => None,
        }
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// Target server description (`servers[]`).
///
/// Supports OpenAPI 3.1.0 URL templates and [`ServerVariable`] definitions:
///
/// ```
/// use laravel_rust_openapi_doc::{Server, ServerVariable};
///
/// let server = Server::new("https://{account}.example.com")
///     .description("Tenant API")
///     .variable(
///         "account",
///         ServerVariable::new("demo")
///             .enum_values(["demo", "acme"])
///             .description("Tenant subdomain"),
///     );
/// assert_eq!(server.variables["account"].default, "demo");
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Server {
    /// Target host URL (may contain `{variable}` templates).
    pub url: String,
    /// Optional human-readable description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Optional map of server variable names to substitution definitions.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub variables: IndexMap<String, ServerVariable>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl Server {
    /// Create a server entry with just a URL.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            description: None,
            variables: IndexMap::new(),
            extensions: IndexMap::new(),
        }
    }

    /// Attach a description to this server entry.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Register a single URL template variable on this server.
    pub fn variable(mut self, name: impl Into<String>, variable: ServerVariable) -> Self {
        self.variables.insert(name.into(), variable);
        self
    }

    /// Register multiple URL template variables from an iterator of `(name, variable)` pairs.
    pub fn variables<I, K>(mut self, variables: I) -> Self
    where
        I: IntoIterator<Item = (K, ServerVariable)>,
        K: Into<String>,
    {
        for (name, variable) in variables {
            self.variables.insert(name.into(), variable);
        }
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// Server variable substitution definition (`servers[].variables.<name>`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ServerVariable {
    /// Optional enumeration of allowed string values for this variable.
    #[serde(rename = "enum", default, skip_serializing_if = "Vec::is_empty")]
    pub enum_values: Vec<String>,
    /// Default value used for substitution if no alternate value is supplied.
    pub default: String,
    /// Optional human-readable description of the server variable (supports CommonMark).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl ServerVariable {
    /// Create a server variable with its required `default` value.
    pub fn new(default: impl Into<String>) -> Self {
        Self {
            enum_values: Vec::new(),
            default: default.into(),
            description: None,
            extensions: IndexMap::new(),
        }
    }

    /// Restrict the allowed values for this server variable (`enum`).
    pub fn enum_values<I, S>(mut self, values: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.enum_values = values.into_iter().map(Into::into).collect();
        self
    }

    /// Attach a human-readable description to this server variable.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// Tag metadata (`tags[]`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tag {
    /// Name of the tag.
    pub name: String,
    /// Optional description of the tag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Optional external documentation for this tag.
    #[serde(rename = "externalDocs", skip_serializing_if = "Option::is_none")]
    pub external_docs: Option<ExternalDocumentation>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl Tag {
    /// Create a new tag with a name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: None,
            external_docs: None,
            extensions: IndexMap::new(),
        }
    }

    /// Attach a description to this tag.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Attach external documentation to this tag (`externalDocs`).
    pub fn external_docs(mut self, docs: ExternalDocumentation) -> Self {
        self.external_docs = Some(docs);
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// Operations available on a single path (`paths[uri]`), webhook (`webhooks[name]`), or
/// callback expression (`callbacks[name][expression]`).
///
/// ```
/// use laravel_rust_openapi_doc::{OperationSpec, PathItem, RequestBodySpec, ResponseSpec};
/// use serde_json::json;
///
/// let webhook = PathItem::new()
///     .summary("Order lifecycle webhook")
///     .post(
///         OperationSpec::new()
///             .summary("Order created")
///             .request_body(RequestBodySpec::json(json!({ "type": "object" })))
///             .response("200", ResponseSpec::empty("Webhook received")),
///     );
/// assert!(webhook.post.is_some());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PathItem {
    /// Optional `$ref` pointer to a reusable path item (e.g. `#/components/pathItems/NewOrder`).
    #[serde(rename = "$ref", skip_serializing_if = "Option::is_none")]
    pub ref_path: Option<String>,
    /// Optional short summary intended to apply to all operations in this path item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Optional description intended to apply to all operations in this path item (CommonMark).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Alternative servers to service all operations on this path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub servers: Vec<Server>,
    /// Parameters applicable to all operations described under this path item.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<RefOr<ParameterSpec>>,
    /// `GET` operation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub get: Option<OperationSpec>,
    /// `POST` operation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post: Option<OperationSpec>,
    /// `PUT` operation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub put: Option<OperationSpec>,
    /// `PATCH` operation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<OperationSpec>,
    /// `DELETE` operation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delete: Option<OperationSpec>,
    /// `OPTIONS` operation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<OperationSpec>,
    /// `HEAD` operation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<OperationSpec>,
    /// `TRACE` operation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<OperationSpec>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl PathItem {
    /// Create an empty [`PathItem`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a `$ref` path item pointing to `ref_path` (e.g. `"#/components/pathItems/NewOrder"`).
    pub fn reference(ref_path: impl Into<String>) -> Self {
        Self {
            ref_path: Some(ref_path.into()),
            ..Self::default()
        }
    }

    /// Create a `$ref` path item referencing `#/components/pathItems/<name>`.
    pub fn component(name: impl AsRef<str>) -> Self {
        Self::reference(format!("#/components/pathItems/{}", name.as_ref()))
    }

    /// Set the short summary for this path item.
    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// Set the description for this path item.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Attach an alternative server to service all operations on this path.
    pub fn server(mut self, server: Server) -> Self {
        self.servers.push(server);
        self
    }

    /// Attach multiple alternative servers to service all operations on this path.
    pub fn servers<I>(mut self, servers: I) -> Self
    where
        I: IntoIterator<Item = Server>,
    {
        self.servers.extend(servers);
        self
    }

    /// Attach a parameter applicable to all operations on this path item (inline or [`Reference`]).
    pub fn parameter(mut self, parameter: impl Into<RefOr<ParameterSpec>>) -> Self {
        self.parameters.push(parameter.into());
        self
    }

    /// Attach multiple parameters applicable to all operations on this path item.
    pub fn parameters<I, P>(mut self, parameters: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<RefOr<ParameterSpec>>,
    {
        self.parameters
            .extend(parameters.into_iter().map(Into::into));
        self
    }

    /// Set the `GET` operation on this path item.
    pub fn get(mut self, op: OperationSpec) -> Self {
        self.get = Some(op);
        self
    }

    /// Set the `POST` operation on this path item.
    pub fn post(mut self, op: OperationSpec) -> Self {
        self.post = Some(op);
        self
    }

    /// Set the `PUT` operation on this path item.
    pub fn put(mut self, op: OperationSpec) -> Self {
        self.put = Some(op);
        self
    }

    /// Set the `PATCH` operation on this path item.
    pub fn patch(mut self, op: OperationSpec) -> Self {
        self.patch = Some(op);
        self
    }

    /// Set the `DELETE` operation on this path item.
    pub fn delete(mut self, op: OperationSpec) -> Self {
        self.delete = Some(op);
        self
    }

    /// Set the `OPTIONS` operation on this path item.
    pub fn options(mut self, op: OperationSpec) -> Self {
        self.options = Some(op);
        self
    }

    /// Set the `HEAD` operation on this path item.
    pub fn head(mut self, op: OperationSpec) -> Self {
        self.head = Some(op);
        self
    }

    /// Set the `TRACE` operation on this path item.
    pub fn trace(mut self, op: OperationSpec) -> Self {
        self.trace = Some(op);
        self
    }

    /// Insert or replace an operation for an HTTP method name (case-insensitive).
    pub fn set_method(&mut self, method: &str, op: OperationSpec) -> bool {
        match method.to_ascii_lowercase().as_str() {
            "get" => self.get = Some(op),
            "post" => self.post = Some(op),
            "put" => self.put = Some(op),
            "patch" => self.patch = Some(op),
            "delete" => self.delete = Some(op),
            "options" => self.options = Some(op),
            "head" => self.head = Some(op),
            "trace" => self.trace = Some(op),
            _ => return false,
        }
        true
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }

    /// Whether this path item has no `$ref`, metadata, servers, parameters, operations, or extensions.
    pub fn is_empty(&self) -> bool {
        self.ref_path.is_none()
            && self.summary.is_none()
            && self.description.is_none()
            && self.servers.is_empty()
            && self.parameters.is_empty()
            && self.get.is_none()
            && self.post.is_none()
            && self.put.is_none()
            && self.patch.is_none()
            && self.delete.is_none()
            && self.options.is_none()
            && self.head.is_none()
            && self.trace.is_none()
            && self.extensions.is_empty()
    }
}

/// Out-of-band callback definition (`operations.callbacks.<name>` or
/// `components.callbacks.<name>`).
///
/// Maps OpenAPI runtime URL expressions (such as `"{$request.body#/callbackUrl}"`) to
/// [`PathItem`] objects, or references a reusable callback in `components.callbacks` via `$ref`.
///
/// ```
/// use laravel_rust_openapi_doc::{CallbackSpec, OperationSpec, RequestBodySpec, ResponseSpec};
/// use serde_json::json;
///
/// let callback = CallbackSpec::post(
///     "{$request.body#/callbackUrl}",
///     OperationSpec::new()
///         .summary("Order status updated")
///         .request_body(RequestBodySpec::json(json!({ "type": "object" })))
///         .response("200", ResponseSpec::empty("Callback received")),
/// );
/// assert!(callback.expressions.contains_key("{$request.body#/callbackUrl}"));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CallbackSpec {
    /// Optional `$ref` pointer to a reusable callback (e.g. `#/components/callbacks/OrderStatus`).
    #[serde(rename = "$ref", skip_serializing_if = "Option::is_none")]
    pub ref_path: Option<String>,
    /// Optional summary overriding the referenced callback's summary (OpenAPI 3.1.0 Reference Object).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Optional description overriding the referenced callback's description (OpenAPI 3.1.0 Reference Object).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Map of OpenAPI runtime URL expressions to [`PathItem`] definitions.
    #[serde(flatten)]
    pub expressions: IndexMap<String, PathItem>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl CallbackSpec {
    /// Create an empty [`CallbackSpec`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a `$ref` callback pointing to `ref_path` (e.g. `"#/components/callbacks/OrderStatus"`).
    pub fn reference(ref_path: impl Into<String>) -> Self {
        Self {
            ref_path: Some(ref_path.into()),
            ..Self::default()
        }
    }

    /// Create a `$ref` callback referencing `#/components/callbacks/<name>`.
    pub fn component(name: impl AsRef<str>) -> Self {
        Self::reference(format!("#/components/callbacks/{}", name.as_ref()))
    }

    /// Create a callback with a single runtime URL expression and [`PathItem`].
    pub fn on(expression: impl Into<String>, path_item: PathItem) -> Self {
        Self::new().expression(expression, path_item)
    }

    /// Create a callback with a single `POST` operation at `expression`.
    pub fn post(expression: impl Into<String>, op: OperationSpec) -> Self {
        Self::on(expression, PathItem::new().post(op))
    }

    /// Set an overriding summary on a `$ref` callback (OpenAPI 3.1.0 Reference Object).
    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// Set an overriding description on a `$ref` callback (OpenAPI 3.1.0 Reference Object).
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Add or replace a runtime URL expression and its [`PathItem`].
    pub fn expression(mut self, expression: impl Into<String>, path_item: PathItem) -> Self {
        self.expressions.insert(expression.into(), path_item);
        self
    }

    /// Add or replace a `POST` operation for a runtime URL expression.
    pub fn with_post(mut self, expression: impl Into<String>, op: OperationSpec) -> Self {
        self.expressions.entry(expression.into()).or_default().post = Some(op);
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }

    /// Whether this callback has neither a `$ref`, any runtime expressions, nor any extensions.
    pub fn is_empty(&self) -> bool {
        self.ref_path.is_none() && self.expressions.is_empty() && self.extensions.is_empty()
    }
}

/// A single API operation on a path, webhook, or callback.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct OperationSpec {
    /// Unique string used to identify the operation.
    #[serde(rename = "operationId", skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
    /// Short summary of what the operation does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Verbose explanation of the operation behavior.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Additional external documentation for this operation.
    #[serde(rename = "externalDocs", skip_serializing_if = "Option::is_none")]
    pub external_docs: Option<ExternalDocumentation>,
    /// List of tags for API documentation control.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Declares this operation to be deprecated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<bool>,
    /// List of parameters applicable for this operation (inline or [`Reference`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<RefOr<ParameterSpec>>,
    /// Request body applicable for this operation (inline or [`Reference`]).
    #[serde(rename = "requestBody", skip_serializing_if = "Option::is_none")]
    pub request_body: Option<RefOr<RequestBodySpec>>,
    /// List of possible responses keyed by HTTP status code or `"default"`.
    pub responses: IndexMap<String, RefOr<ResponseSpec>>,
    /// Map of possible out-of-band callbacks related to this operation, keyed by callback name.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub callbacks: IndexMap<String, RefOr<CallbackSpec>>,
    /// Security requirements overriding top-level security.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub security: Option<Vec<IndexMap<String, Vec<String>>>>,
    /// Alternative servers overriding path-level and top-level servers for this operation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub servers: Vec<Server>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl OperationSpec {
    /// Create an empty [`OperationSpec`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the `operationId` of this operation.
    pub fn operation_id(mut self, id: impl Into<String>) -> Self {
        self.operation_id = Some(id.into());
        self
    }

    /// Set the short summary of this operation.
    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// Set the verbose description of this operation.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Attach external documentation to this operation (`externalDocs`).
    pub fn external_docs(mut self, docs: ExternalDocumentation) -> Self {
        self.external_docs = Some(docs);
        self
    }

    /// Append a tag to this operation.
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    /// Append multiple tags to this operation.
    pub fn tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.tags.extend(tags.into_iter().map(Into::into));
        self
    }

    /// Mark this operation as deprecated or active.
    pub fn deprecated(mut self, deprecated: bool) -> Self {
        self.deprecated = Some(deprecated);
        self
    }

    /// Append a parameter to this operation (inline [`ParameterSpec`] or [`Reference`]).
    pub fn parameter(mut self, parameter: impl Into<RefOr<ParameterSpec>>) -> Self {
        self.parameters.push(parameter.into());
        self
    }

    /// Set the request body for this operation (inline [`RequestBodySpec`] or [`Reference`]).
    pub fn request_body(mut self, body: impl Into<RefOr<RequestBodySpec>>) -> Self {
        self.request_body = Some(body.into());
        self
    }

    /// Insert or replace a response keyed by status code or `"default"` (inline [`ResponseSpec`]
    /// or [`Reference`]).
    pub fn response(
        mut self,
        status: impl Into<String>,
        response: impl Into<RefOr<ResponseSpec>>,
    ) -> Self {
        self.responses.insert(status.into(), response.into());
        self
    }

    /// Insert or replace a named callback on this operation (inline [`CallbackSpec`] or
    /// [`Reference`]).
    pub fn callback(
        mut self,
        name: impl Into<String>,
        callback: impl Into<RefOr<CallbackSpec>>,
    ) -> Self {
        self.callbacks.insert(name.into(), callback.into());
        self
    }

    /// Insert multiple named callbacks from an iterator of `(name, callback)` pairs.
    pub fn callbacks<I, K, C>(mut self, callbacks: I) -> Self
    where
        I: IntoIterator<Item = (K, C)>,
        K: Into<String>,
        C: Into<RefOr<CallbackSpec>>,
    {
        for (name, callback) in callbacks {
            self.callbacks.insert(name.into(), callback.into());
        }
        self
    }

    /// Append a security requirement map to this operation.
    pub fn security(mut self, requirement: IndexMap<String, Vec<String>>) -> Self {
        self.security.get_or_insert_with(Vec::new).push(requirement);
        self
    }

    /// Attach an alternative server to this operation.
    pub fn server(mut self, server: Server) -> Self {
        self.servers.push(server);
        self
    }

    /// Attach multiple alternative servers to this operation.
    pub fn servers<I>(mut self, servers: I) -> Self
    where
        I: IntoIterator<Item = Server>,
    {
        self.servers.extend(servers);
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// Location of an OpenAPI parameter (`in` field).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ParameterLocation {
    /// URI path parameter (`{id}`).
    Path,
    /// Query string parameter (`?page=1`).
    Query,
    /// HTTP request header (`X-Request-Id`).
    Header,
    /// HTTP cookie parameter.
    Cookie,
}

/// Serialization style for an OpenAPI 3.1.0 parameter (`parameters[].style`).
///
/// Controls how primitive, array, and object values are formatted across `path`, `query`,
/// `header`, and `cookie` parameters per RFC 6570 / OpenAPI 3.1.0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ParameterStyle {
    /// Path-style parameters defined by RFC 6570 (`;color=blue`) — valid for `path`.
    Matrix,
    /// Label-style parameters defined by RFC 6570 (`.blue`) — valid for `path`.
    Label,
    /// Form-style parameters defined by RFC 6570 (`color=blue&color=black`) — valid for `query` and `cookie`.
    Form,
    /// Simple-style parameters defined by RFC 6570 (`blue,black`) — valid for `path` and `header`.
    Simple,
    /// Space-separated array values (`%20`) — valid for `query`.
    SpaceDelimited,
    /// Pipe-separated array values (`|`) — valid for `query`.
    PipeDelimited,
    /// Nested object rendering using bracket notation (`filter[color]=blue`) — valid for `query`.
    DeepObject,
}

/// OpenAPI 3.1.0 Example Object (`examples.<name>` on parameters, headers, or media types).
///
/// Supports inline literal `value`, out-of-band `externalValue` URIs, or `$ref` pointers to
/// reusable examples under `#/components/examples/<Name>`.
///
/// ```
/// use laravel_rust_openapi_doc::ExampleSpec;
/// use serde_json::json;
///
/// let ex = ExampleSpec::new(json!(["rust", "openapi"]))
///     .summary("Multiple tags")
///     .description("Filter by both tags");
/// assert_eq!(ex.summary.as_deref(), Some("Multiple tags"));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ExampleSpec {
    /// Optional `$ref` pointer to a reusable example (e.g. `#/components/examples/Sample`).
    #[serde(rename = "$ref", skip_serializing_if = "Option::is_none")]
    pub ref_path: Option<String>,
    /// Short description for the example.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Long description for the example (supports CommonMark).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Embedded literal example value (mutually exclusive with `external_value`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    /// URI pointing to the literal example (mutually exclusive with `value`).
    #[serde(rename = "externalValue", skip_serializing_if = "Option::is_none")]
    pub external_value: Option<String>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl ExampleSpec {
    /// Create an inline example with a literal JSON `value`.
    pub fn new(value: Value) -> Self {
        Self {
            value: Some(value),
            ..Self::default()
        }
    }

    /// Create an example referencing an external URI (`externalValue`).
    pub fn external(url: impl Into<String>) -> Self {
        Self {
            external_value: Some(url.into()),
            ..Self::default()
        }
    }

    /// Create a `$ref` example pointing to `ref_path` (e.g. `"#/components/examples/Sample"`).
    pub fn reference(ref_path: impl Into<String>) -> Self {
        Self {
            ref_path: Some(ref_path.into()),
            ..Self::default()
        }
    }

    /// Create a `$ref` example referencing `#/components/examples/<name>`.
    pub fn component(name: impl AsRef<str>) -> Self {
        Self::reference(format!("#/components/examples/{}", name.as_ref()))
    }

    /// Set the short summary for this example.
    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// Set the detailed description for this example.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Set the inline literal `value` (clears any `ref_path` or `external_value`).
    pub fn value(mut self, value: Value) -> Self {
        self.ref_path = None;
        self.external_value = None;
        self.value = Some(value);
        self
    }

    /// Set the `externalValue` URI (clears any `ref_path` or inline `value`).
    pub fn external_value(mut self, url: impl Into<String>) -> Self {
        self.ref_path = None;
        self.value = None;
        self.external_value = Some(url.into());
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }

    /// Whether no fields or extensions are set on this example object.
    pub fn is_empty(&self) -> bool {
        self.ref_path.is_none()
            && self.summary.is_none()
            && self.description.is_none()
            && self.value.is_none()
            && self.external_value.is_none()
            && self.extensions.is_empty()
    }
}

/// OpenAPI 3.1.0 parameter specification (`parameters[]`).
///
/// Supports both `schema`-based serialization (`style`, `explode`, `allowReserved`,
/// `allowEmptyValue`) and OpenAPI 3.1.0 `content`-based parameter representations (alternative to
/// `schema`), as well as `example` and named `examples`.
///
/// ```
/// use laravel_rust_openapi_doc::{ExampleSpec, MediaTypeSpec, ParameterSpec, ParameterStyle};
/// use serde_json::json;
///
/// let tags = ParameterSpec::query("tags", json!({ "type": "array", "items": { "type": "string" } }))
///     .description("Filter by tags")
///     .style(ParameterStyle::PipeDelimited)
///     .explode(false)
///     .allow_reserved(true)
///     .named_example("rust", ExampleSpec::new(json!(["rust"])).summary("Rust only"));
/// assert_eq!(tags.style, Some(ParameterStyle::PipeDelimited));
///
/// let filter = ParameterSpec::with_content(
///     "filter",
///     laravel_rust_openapi_doc::ParameterLocation::Query,
///     "application/json",
///     MediaTypeSpec::new(json!({ "type": "object" })),
/// );
/// assert!(filter.schema.is_none());
/// assert!(filter.content.contains_key("application/json"));
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParameterSpec {
    /// Name of the parameter.
    pub name: String,
    /// Location of the parameter (`path`, `query`, `header`, `cookie`).
    #[serde(rename = "in")]
    pub location: ParameterLocation,
    /// Brief description of the parameter (supports CommonMark).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Whether the parameter is mandatory (`true` for path parameters).
    pub required: bool,
    /// Specifies that a parameter is deprecated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<bool>,
    /// Allows sending an empty-valued query parameter (`allowEmptyValue`).
    #[serde(rename = "allowEmptyValue", skip_serializing_if = "Option::is_none")]
    pub allow_empty_value: Option<bool>,
    /// Describes how the parameter value will be serialized (`style`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<ParameterStyle>,
    /// When `true`, array/object parameter values generate separate parameters per item/key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explode: Option<bool>,
    /// Whether RFC 3986 reserved characters (`:/?#[]@!$&'()*+,;=`) are allowed without
    /// percent-encoding (`allowReserved`, query parameters only).
    #[serde(rename = "allowReserved", skip_serializing_if = "Option::is_none")]
    pub allow_reserved: Option<bool>,
    /// JSON Schema defining the parameter's type (mutually exclusive with `content`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema: Option<Value>,
    /// Map containing the representation for the parameter (OpenAPI 3.1.0 alternative to `schema`;
    /// must contain a single entry).
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub content: IndexMap<String, MediaTypeSpec>,
    /// Single example of the parameter's potential value (mutually exclusive with `examples`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example: Option<Value>,
    /// Named examples of the parameter's potential value (mutually exclusive with `example`).
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub examples: IndexMap<String, RefOr<ExampleSpec>>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl ParameterSpec {
    /// Create a schema-backed parameter at the given [`ParameterLocation`].
    ///
    /// Path parameters default to `required: true`; all other locations default to `required: false`.
    pub fn new(name: impl Into<String>, location: ParameterLocation, schema: Value) -> Self {
        Self {
            name: name.into(),
            location,
            description: None,
            required: location == ParameterLocation::Path,
            deprecated: None,
            allow_empty_value: None,
            style: None,
            explode: None,
            allow_reserved: None,
            schema: Some(schema),
            content: IndexMap::new(),
            example: None,
            examples: IndexMap::new(),
            extensions: IndexMap::new(),
        }
    }

    /// Create a `content`-backed parameter (OpenAPI 3.1.0 alternative to `schema`), such as a
    /// JSON-encoded query parameter.
    pub fn with_content(
        name: impl Into<String>,
        location: ParameterLocation,
        media_type: impl Into<String>,
        media: MediaTypeSpec,
    ) -> Self {
        let mut content = IndexMap::new();
        content.insert(media_type.into(), media);
        Self {
            name: name.into(),
            location,
            description: None,
            required: location == ParameterLocation::Path,
            deprecated: None,
            allow_empty_value: None,
            style: None,
            explode: None,
            allow_reserved: None,
            schema: None,
            content,
            example: None,
            examples: IndexMap::new(),
            extensions: IndexMap::new(),
        }
    }

    /// Create a required URI path parameter with a schema.
    pub fn path(name: impl Into<String>, schema: Value) -> Self {
        Self::new(name, ParameterLocation::Path, schema)
    }

    /// Create an optional query parameter with a schema.
    pub fn query(name: impl Into<String>, schema: Value) -> Self {
        Self::new(name, ParameterLocation::Query, schema)
    }

    /// Create an optional HTTP header parameter with a schema.
    pub fn header(name: impl Into<String>, schema: Value) -> Self {
        Self::new(name, ParameterLocation::Header, schema)
    }

    /// Create an optional HTTP cookie parameter with a schema.
    pub fn cookie(name: impl Into<String>, schema: Value) -> Self {
        Self::new(name, ParameterLocation::Cookie, schema)
    }

    /// Attach a human-readable description to this parameter.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Mark whether this parameter is required.
    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    /// Mark whether this parameter is deprecated.
    pub fn deprecated(mut self, deprecated: bool) -> Self {
        self.deprecated = Some(deprecated);
        self
    }

    /// Set whether empty values are allowed for this query parameter (`allowEmptyValue`).
    pub fn allow_empty_value(mut self, allow: bool) -> Self {
        self.allow_empty_value = Some(allow);
        self
    }

    /// Set the serialization [`ParameterStyle`] for this parameter (`style`).
    pub fn style(mut self, style: ParameterStyle) -> Self {
        self.style = Some(style);
        self
    }

    /// Set whether array/object values generate separate parameters per item/key (`explode`).
    pub fn explode(mut self, explode: bool) -> Self {
        self.explode = Some(explode);
        self
    }

    /// Set whether RFC 3986 reserved characters are allowed without percent-encoding
    /// (`allowReserved`).
    pub fn allow_reserved(mut self, allow: bool) -> Self {
        self.allow_reserved = Some(allow);
        self
    }

    /// Set the parameter's JSON Schema (clears `content` to maintain OpenAPI 3.1.0 exclusivity).
    pub fn schema(mut self, schema: Value) -> Self {
        self.content.clear();
        self.schema = Some(schema);
        self
    }

    /// Set the parameter's `content` representation (clears `schema` and replaces any previous
    /// `content` entry so the map contains exactly one media type per OpenAPI 3.1.0).
    pub fn content(mut self, media_type: impl Into<String>, media: MediaTypeSpec) -> Self {
        self.schema = None;
        self.content.clear();
        self.content.insert(media_type.into(), media);
        self
    }

    /// Shorthand for [`Self::content`] wrapping `schema` in [`MediaTypeSpec::new`].
    pub fn content_schema(mut self, media_type: impl Into<String>, schema: Value) -> Self {
        self = self.content(media_type, MediaTypeSpec::new(schema));
        self
    }

    /// Attach a singular example value (clears `examples` to maintain OpenAPI 3.1.0 exclusivity).
    pub fn example(mut self, example: Value) -> Self {
        self.examples.clear();
        self.example = Some(example);
        self
    }

    /// Add or replace a named [`ExampleSpec`] or [`Reference`] in `examples` (clears singular
    /// `example`).
    pub fn named_example(
        mut self,
        name: impl Into<String>,
        example: impl Into<RefOr<ExampleSpec>>,
    ) -> Self {
        self.example = None;
        self.examples.insert(name.into(), example.into());
        self
    }

    /// Add or replace multiple named [`ExampleSpec`] / [`Reference`] entries in `examples`
    /// (clears singular `example`).
    pub fn examples<I, K, E>(mut self, examples: I) -> Self
    where
        I: IntoIterator<Item = (K, E)>,
        K: Into<String>,
        E: Into<RefOr<ExampleSpec>>,
    {
        self.example = None;
        for (name, example) in examples {
            self.examples.insert(name.into(), example.into());
        }
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// OpenAPI request body specification.
///
/// ```
/// use laravel_rust_openapi_doc::{ExampleSpec, RequestBodySpec};
/// use serde_json::json;
///
/// let body = RequestBodySpec::json(json!({ "$ref": "#/components/schemas/CreateProject" }))
///     .description("Project creation payload")
///     .named_example(
///         "minimal",
///         ExampleSpec::new(json!({ "name": "Acme" })).summary("Minimal payload"),
///     );
/// assert_eq!(body.description.as_deref(), Some("Project creation payload"));
/// assert!(body.content["application/json"].examples.contains_key("minimal"));
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RequestBodySpec {
    /// Brief description of the request body.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Determines if the request body is required in the request.
    pub required: bool,
    /// Content of the request body keyed by media type (e.g. `application/json`).
    pub content: IndexMap<String, MediaTypeSpec>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl RequestBodySpec {
    /// Create a required `application/json` request body with a schema.
    pub fn json(schema: Value) -> Self {
        Self::media("application/json", schema)
    }

    /// Create a required `multipart/form-data` request body with a schema.
    pub fn multipart(schema: Value) -> Self {
        Self::media("multipart/form-data", schema)
    }

    /// Create a required `application/x-www-form-urlencoded` request body with a schema.
    pub fn form_urlencoded(schema: Value) -> Self {
        Self::media("application/x-www-form-urlencoded", schema)
    }

    /// Create a required request body with an explicit media type and schema.
    pub fn media(media_type: impl Into<String>, schema: Value) -> Self {
        Self::from_media(media_type, MediaTypeSpec::new(schema))
    }

    /// Create a required request body with an explicit media type and [`MediaTypeSpec`].
    pub fn from_media(media_type: impl Into<String>, media: MediaTypeSpec) -> Self {
        let mut content = IndexMap::new();
        content.insert(media_type.into(), media);
        Self {
            description: None,
            required: true,
            content,
            extensions: IndexMap::new(),
        }
    }

    /// Attach a human-readable description to this request body.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Mark whether this request body is required.
    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    /// Add or replace a media type entry in `content`.
    pub fn content(mut self, media_type: impl Into<String>, media: MediaTypeSpec) -> Self {
        self.content.insert(media_type.into(), media);
        self
    }

    /// Attach a singular `example` payload to this request body's primary media type (the sole
    /// entry, `"application/json"` when present, or the first entry), clearing any named `examples`
    /// on that media type.
    pub fn example(mut self, example: Value) -> Self {
        self.apply_example(example);
        self
    }

    /// Add or replace a named [`ExampleSpec`] or [`Reference`] in `examples` on this request
    /// body's primary media type, clearing any singular `example` on that media type.
    pub fn named_example(
        mut self,
        name: impl Into<String>,
        example: impl Into<RefOr<ExampleSpec>>,
    ) -> Self {
        self.apply_named_example(name.into(), example.into());
        self
    }

    /// Add or replace multiple named [`ExampleSpec`] / [`Reference`] entries in `examples` on this
    /// request body's primary media type, clearing any singular `example` on that media type.
    pub fn examples<I, K, E>(mut self, examples: I) -> Self
    where
        I: IntoIterator<Item = (K, E)>,
        K: Into<String>,
        E: Into<RefOr<ExampleSpec>>,
    {
        for (name, example) in examples {
            self.apply_named_example(name.into(), example.into());
        }
        self
    }

    /// Mutably attach a singular `example` onto this request body's primary media type.
    pub fn apply_example(&mut self, example: Value) {
        if let Some(media) = primary_media_type_mut(&mut self.content) {
            media.examples.clear();
            media.example = Some(example);
        }
    }

    /// Mutably attach a named [`ExampleSpec`] or [`Reference`] onto this request body's primary
    /// media type.
    pub fn apply_named_example(&mut self, name: String, example: impl Into<RefOr<ExampleSpec>>) {
        if let Some(media) = primary_media_type_mut(&mut self.content) {
            media.example = None;
            media.examples.insert(name, example.into());
        }
    }

    /// Attach a property [`EncodingSpec`] to this request body's `multipart/*` or
    /// `application/x-www-form-urlencoded` media types (or to its sole media type if only one
    /// entry is present).
    pub fn encoding(mut self, property: impl Into<String>, encoding: EncodingSpec) -> Self {
        let property = property.into();
        if self.content.len() == 1 {
            if let Some((_, media)) = self.content.first_mut() {
                media.encoding.insert(property, encoding);
            }
        } else {
            for (media_type, media) in &mut self.content {
                if supports_encoding_media_type(media_type) {
                    media.encoding.insert(property.clone(), encoding.clone());
                }
            }
        }
        self
    }

    /// Attach multiple property [`EncodingSpec`] entries from an iterator of `(property, encoding)`
    /// pairs.
    pub fn encodings<I, K>(mut self, encodings: I) -> Self
    where
        I: IntoIterator<Item = (K, EncodingSpec)>,
        K: Into<String>,
    {
        for (property, encoding) in encodings {
            self = self.encoding(property, encoding);
        }
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// Select the primary media type in a `content` map (`"application/json"` when multiple entries
/// are present, otherwise the first/sole entry).
fn primary_media_type_mut(
    content: &mut IndexMap<String, MediaTypeSpec>,
) -> Option<&mut MediaTypeSpec> {
    if content.len() > 1 && content.contains_key("application/json") {
        content.get_mut("application/json")
    } else {
        content.first_mut().map(|(_, media)| media)
    }
}

/// Whether an OpenAPI media type supports the `encoding` object (`multipart/*` or
/// `application/x-www-form-urlencoded`).
pub(crate) fn supports_encoding_media_type(media_type: &str) -> bool {
    let base = media_type
        .split(';')
        .next()
        .unwrap_or(media_type)
        .trim()
        .to_ascii_lowercase();
    base.starts_with("multipart/") || base == "application/x-www-form-urlencoded"
}

/// Serialization style for a property in an [`EncodingSpec`] (`encoding.<property>.style`).
///
/// Mirrors the OpenAPI 3.1.0 query parameter styles applicable to
/// `application/x-www-form-urlencoded` and `multipart/form-data` request bodies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EncodingStyle {
    /// Form-style parameters defined by RFC 6570 (`color=blue&color=black` when exploded).
    Form,
    /// Space-separated array values (`%20`).
    SpaceDelimited,
    /// Pipe-separated array values (`|`).
    PipeDelimited,
    /// Nested object rendering using bracket notation (`filter[color]=blue`).
    DeepObject,
}

/// Encoding definition applied to a single schema property (`content[media_type].encoding.<name>`).
///
/// Applies to `multipart/*` and `application/x-www-form-urlencoded` request bodies in OpenAPI
/// 3.1.0.
///
/// ```
/// use laravel_rust_openapi_doc::{EncodingSpec, EncodingStyle, HeaderSpec};
/// use serde_json::json;
///
/// let avatar = EncodingSpec::new()
///     .content_type("image/png, image/jpeg")
///     .header(
///         "X-File-Checksum",
///         HeaderSpec::new(json!({ "type": "string" })).description("SHA-256 hex digest"),
///     );
/// assert_eq!(avatar.content_type.as_deref(), Some("image/png, image/jpeg"));
///
/// let tags = EncodingSpec::new()
///     .style(EncodingStyle::PipeDelimited)
///     .explode(false)
///     .allow_reserved(true);
/// assert_eq!(tags.style, Some(EncodingStyle::PipeDelimited));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct EncodingSpec {
    /// `Content-Type` for encoding this specific property (e.g. `"image/png, image/jpeg"` or
    /// `"application/json"`).
    #[serde(rename = "contentType", skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// Additional part headers (e.g. `Content-Disposition`, `X-Checksum`). `Content-Type` should
    /// be set via [`Self::content_type`], and this map applies only to `multipart/*` media types.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub headers: IndexMap<String, RefOr<HeaderSpec>>,
    /// Describes how this property value is serialized (`form`, `spaceDelimited`,
    /// `pipeDelimited`, or `deepObject`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<EncodingStyle>,
    /// When `true`, array/object property values generate separate parameters per item/key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explode: Option<bool>,
    /// Whether RFC 3986 reserved characters (`:/?#[]@!$&'()*+,;=`) are allowed without
    /// percent-encoding.
    #[serde(rename = "allowReserved", skip_serializing_if = "Option::is_none")]
    pub allow_reserved: Option<bool>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl EncodingSpec {
    /// Create an empty [`EncodingSpec`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the `contentType` for encoding this property (supports single types, wildcards, or
    /// comma-separated media types such as `"image/png, image/jpeg"`).
    pub fn content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }

    /// Add or replace an additional part header (`headers.<name>`, inline [`HeaderSpec`] or
    /// [`Reference`]).
    pub fn header(mut self, name: impl Into<String>, header: impl Into<RefOr<HeaderSpec>>) -> Self {
        self.headers.insert(name.into(), header.into());
        self
    }

    /// Add or replace multiple part headers from an iterator of `(name, header)` pairs.
    pub fn headers<I, K, H>(mut self, headers: I) -> Self
    where
        I: IntoIterator<Item = (K, H)>,
        K: Into<String>,
        H: Into<RefOr<HeaderSpec>>,
    {
        for (name, header) in headers {
            self.headers.insert(name.into(), header.into());
        }
        self
    }

    /// Set the serialization [`EncodingStyle`] for this property.
    pub fn style(mut self, style: EncodingStyle) -> Self {
        self.style = Some(style);
        self
    }

    /// Set whether array/object values generate separate parameters (`explode`).
    pub fn explode(mut self, explode: bool) -> Self {
        self.explode = Some(explode);
        self
    }

    /// Set whether RFC 3986 reserved characters are allowed without percent-encoding
    /// (`allowReserved`).
    pub fn allow_reserved(mut self, allow_reserved: bool) -> Self {
        self.allow_reserved = Some(allow_reserved);
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }

    /// Whether no encoding properties or extensions are set.
    pub fn is_empty(&self) -> bool {
        self.content_type.is_none()
            && self.headers.is_empty()
            && self.style.is_none()
            && self.explode.is_none()
            && self.allow_reserved.is_none()
            && self.extensions.is_empty()
    }
}

/// Media type specification (`content[media_type]`).
///
/// ```
/// use laravel_rust_openapi_doc::{EncodingSpec, MediaTypeSpec};
/// use serde_json::json;
///
/// let media = MediaTypeSpec::new(json!({
///     "type": "object",
///     "properties": {
///         "avatar": { "type": "string", "contentMediaType": "application/octet-stream" }
///     }
/// }))
/// .encoding("avatar", EncodingSpec::new().content_type("image/png, image/jpeg"));
///
/// assert!(media.encoding.contains_key("avatar"));
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MediaTypeSpec {
    /// Schema defining the content.
    pub schema: Value,
    /// Optional example payload (mutually exclusive with `examples`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example: Option<Value>,
    /// Optional named examples of the media type (mutually exclusive with `example`).
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub examples: IndexMap<String, RefOr<ExampleSpec>>,
    /// Map between schema property names and their [`EncodingSpec`] definitions
    /// (for `multipart/*` and `application/x-www-form-urlencoded` request bodies).
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub encoding: IndexMap<String, EncodingSpec>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl MediaTypeSpec {
    /// Create a [`MediaTypeSpec`] with a schema and no examples or encodings.
    pub fn new(schema: Value) -> Self {
        Self {
            schema,
            example: None,
            examples: IndexMap::new(),
            encoding: IndexMap::new(),
            extensions: IndexMap::new(),
        }
    }

    /// Attach a singular example payload to this media type (clears `examples`).
    pub fn example(mut self, example: Value) -> Self {
        self.examples.clear();
        self.example = Some(example);
        self
    }

    /// Add or replace a named [`ExampleSpec`] or [`Reference`] in `examples` (clears singular
    /// `example`).
    pub fn named_example(
        mut self,
        name: impl Into<String>,
        example: impl Into<RefOr<ExampleSpec>>,
    ) -> Self {
        self.example = None;
        self.examples.insert(name.into(), example.into());
        self
    }

    /// Add or replace multiple named [`ExampleSpec`] / [`Reference`] entries in `examples`
    /// (clears singular `example`).
    pub fn examples<I, K, E>(mut self, examples: I) -> Self
    where
        I: IntoIterator<Item = (K, E)>,
        K: Into<String>,
        E: Into<RefOr<ExampleSpec>>,
    {
        self.example = None;
        for (name, example) in examples {
            self.examples.insert(name.into(), example.into());
        }
        self
    }

    /// Add or replace an [`EncodingSpec`] for a schema property.
    pub fn encoding(mut self, property: impl Into<String>, encoding: EncodingSpec) -> Self {
        self.encoding.insert(property.into(), encoding);
        self
    }

    /// Add or replace multiple property encodings from an iterator of `(property, encoding)` pairs.
    pub fn encodings<I, K>(mut self, encodings: I) -> Self
    where
        I: IntoIterator<Item = (K, EncodingSpec)>,
        K: Into<String>,
    {
        for (property, encoding) in encodings {
            self.encoding.insert(property.into(), encoding);
        }
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// OpenAPI 3.1.0 Link Object (`responses.<status>.links.<name>` or `components.links.<name>`).
///
/// Represents a possible design-time link for a response, mapping response values to parameters or
/// request body of another operation via `operationRef` or `operationId`.
///
/// ```
/// use laravel_rust_openapi_doc::LinkSpec;
/// use serde_json::json;
///
/// let link = LinkSpec::operation_id("users.show")
///     .parameter("user", json!("$response.body#/id"))
///     .description("Fetch the newly created user by ID");
/// assert_eq!(link.operation_id.as_deref(), Some("users.show"));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct LinkSpec {
    /// Relative or absolute URI reference to an OAS operation (mutually exclusive with
    /// `operation_id`).
    #[serde(rename = "operationRef", skip_serializing_if = "Option::is_none")]
    pub operation_ref: Option<String>,
    /// Name of an existing, resolvable OAS operation defined with a unique `operationId`
    /// (mutually exclusive with `operation_ref`).
    #[serde(rename = "operationId", skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
    /// Map representing parameters to pass to the target operation (parameter name -> constant
    /// value or runtime expression such as `"$response.body#/id"`).
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub parameters: IndexMap<String, Value>,
    /// Literal value or runtime expression to use as the request body when calling the target
    /// operation.
    #[serde(rename = "requestBody", skip_serializing_if = "Option::is_none")]
    pub request_body: Option<Value>,
    /// Description of the link (supports CommonMark).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Server object to be used by the target operation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<Server>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl LinkSpec {
    /// Create an empty [`LinkSpec`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a link targeting an operation by its unique `operationId`.
    pub fn operation_id(id: impl Into<String>) -> Self {
        Self {
            operation_id: Some(id.into()),
            ..Self::default()
        }
    }

    /// Create a link targeting an operation by a relative or absolute `operationRef` URI.
    pub fn operation_ref(ref_uri: impl Into<String>) -> Self {
        Self {
            operation_ref: Some(ref_uri.into()),
            ..Self::default()
        }
    }

    /// Set `operationId` (clears `operationRef` to maintain OpenAPI 3.1.0 mutual exclusivity).
    pub fn with_operation_id(mut self, id: impl Into<String>) -> Self {
        self.operation_ref = None;
        self.operation_id = Some(id.into());
        self
    }

    /// Set `operationRef` (clears `operationId` to maintain OpenAPI 3.1.0 mutual exclusivity).
    pub fn with_operation_ref(mut self, ref_uri: impl Into<String>) -> Self {
        self.operation_id = None;
        self.operation_ref = Some(ref_uri.into());
        self
    }

    /// Map a target operation parameter name to a constant value or runtime expression.
    pub fn parameter(mut self, name: impl Into<String>, value: Value) -> Self {
        self.parameters.insert(name.into(), value);
        self
    }

    /// Map multiple target operation parameters from an iterator of `(name, value)` pairs.
    pub fn parameters<I, K>(mut self, parameters: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (name, value) in parameters {
            self.parameters.insert(name.into(), value);
        }
        self
    }

    /// Set the literal value or runtime expression to pass as the target operation's request body.
    pub fn request_body(mut self, body: Value) -> Self {
        self.request_body = Some(body);
        self
    }

    /// Attach a human-readable description to this link (supports CommonMark).
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Set an explicit [`Server`] to be used by the target operation.
    pub fn server(mut self, server: Server) -> Self {
        self.server = Some(server);
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }

    /// Whether no fields or extensions are set on this link object.
    pub fn is_empty(&self) -> bool {
        self.operation_ref.is_none()
            && self.operation_id.is_none()
            && self.parameters.is_empty()
            && self.request_body.is_none()
            && self.description.is_none()
            && self.server.is_none()
            && self.extensions.is_empty()
    }
}

/// OpenAPI response specification.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResponseSpec {
    /// Description of the response.
    pub description: String,
    /// Optional response headers (inline [`HeaderSpec`] or [`Reference`]).
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub headers: IndexMap<String, RefOr<HeaderSpec>>,
    /// Optional map of response media types and schemas.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub content: IndexMap<String, MediaTypeSpec>,
    /// Optional map of operation links that can be followed from this response (inline [`LinkSpec`]
    /// or [`Reference`]).
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub links: IndexMap<String, RefOr<LinkSpec>>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl ResponseSpec {
    /// Create a response with only a description (e.g. `204 No Content`, `401 Unauthorized`).
    pub fn empty(description: impl Into<String>) -> Self {
        Self {
            description: description.into(),
            headers: IndexMap::new(),
            content: IndexMap::new(),
            links: IndexMap::new(),
            extensions: IndexMap::new(),
        }
    }

    /// Create a JSON response with a schema.
    pub fn json(description: impl Into<String>, schema: Value) -> Self {
        Self::media(description, "application/json", schema)
    }

    /// Create a response with an explicit media type and schema.
    pub fn media(
        description: impl Into<String>,
        media_type: impl Into<String>,
        schema: Value,
    ) -> Self {
        Self::from_media(description, media_type, MediaTypeSpec::new(schema))
    }

    /// Create a response with an explicit media type and [`MediaTypeSpec`].
    pub fn from_media(
        description: impl Into<String>,
        media_type: impl Into<String>,
        media: MediaTypeSpec,
    ) -> Self {
        let mut content = IndexMap::new();
        content.insert(media_type.into(), media);
        Self {
            description: description.into(),
            headers: IndexMap::new(),
            content,
            links: IndexMap::new(),
            extensions: IndexMap::new(),
        }
    }

    /// Update the description of this response.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// Add or replace a response header (`headers.<name>`, inline [`HeaderSpec`] or [`Reference`]).
    pub fn header(mut self, name: impl Into<String>, header: impl Into<RefOr<HeaderSpec>>) -> Self {
        self.headers.insert(name.into(), header.into());
        self
    }

    /// Add or replace multiple response headers from an iterator of `(name, header)` pairs.
    pub fn headers<I, K, H>(mut self, headers: I) -> Self
    where
        I: IntoIterator<Item = (K, H)>,
        K: Into<String>,
        H: Into<RefOr<HeaderSpec>>,
    {
        for (name, header) in headers {
            self.headers.insert(name.into(), header.into());
        }
        self
    }

    /// Add or replace a media type entry in `content`.
    pub fn content(mut self, media_type: impl Into<String>, media: MediaTypeSpec) -> Self {
        self.content.insert(media_type.into(), media);
        self
    }

    /// Add or replace a media type entry in `content` using a plain JSON Schema.
    pub fn content_schema(mut self, media_type: impl Into<String>, schema: Value) -> Self {
        self.content
            .insert(media_type.into(), MediaTypeSpec::new(schema));
        self
    }

    /// Add or replace a design-time operation link (`links.<name>`, inline [`LinkSpec`] or
    /// [`Reference`]).
    pub fn link(mut self, name: impl Into<String>, link: impl Into<RefOr<LinkSpec>>) -> Self {
        self.links.insert(name.into(), link.into());
        self
    }

    /// Add or replace multiple operation links from an iterator of `(name, link)` pairs.
    pub fn links<I, K, L>(mut self, links: I) -> Self
    where
        I: IntoIterator<Item = (K, L)>,
        K: Into<String>,
        L: Into<RefOr<LinkSpec>>,
    {
        for (name, link) in links {
            self.links.insert(name.into(), link.into());
        }
        self
    }

    /// Attach a singular `example` payload to this response's primary media type (the sole entry,
    /// `"application/json"` when present, or the first entry), clearing any named `examples` on
    /// that media type.
    pub fn example(mut self, example: Value) -> Self {
        self.apply_example(example);
        self
    }

    /// Add or replace a named [`ExampleSpec`] or [`Reference`] in `examples` on this response's
    /// primary media type, clearing any singular `example` on that media type.
    pub fn named_example(
        mut self,
        name: impl Into<String>,
        example: impl Into<RefOr<ExampleSpec>>,
    ) -> Self {
        self.apply_named_example(name.into(), example.into());
        self
    }

    /// Add or replace multiple named [`ExampleSpec`] / [`Reference`] entries in `examples` on this
    /// response's primary media type, clearing any singular `example` on that media type.
    pub fn examples<I, K, E>(mut self, examples: I) -> Self
    where
        I: IntoIterator<Item = (K, E)>,
        K: Into<String>,
        E: Into<RefOr<ExampleSpec>>,
    {
        for (name, example) in examples {
            self.apply_named_example(name.into(), example.into());
        }
        self
    }

    /// Mutably attach a singular `example` onto this response's primary media type.
    pub fn apply_example(&mut self, example: Value) {
        if let Some(media) = primary_media_type_mut(&mut self.content) {
            media.examples.clear();
            media.example = Some(example);
        }
    }

    /// Mutably attach a named [`ExampleSpec`] or [`Reference`] onto this response's primary media
    /// type.
    pub fn apply_named_example(&mut self, name: String, example: impl Into<RefOr<ExampleSpec>>) {
        if let Some(media) = primary_media_type_mut(&mut self.content) {
            media.example = None;
            media.examples.insert(name, example.into());
        }
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// OpenAPI 3.1.0 Header Object (used by responses, multipart `encoding.headers`, and
/// `components.headers`).
///
/// Follows the OpenAPI 3.1.0 Parameter Object rules without `name` or `in`: supports `required`,
/// `deprecated`, `style`, `explode`, mutually exclusive `schema` or single-entry `content`,
/// singular `example`, named `examples`, and `x-*` specification extensions.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HeaderSpec {
    /// Description of the header (supports CommonMark).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Whether this header is mandatory.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
    /// Specifies that this header is deprecated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<bool>,
    /// Describes how the header value will be serialized (defaults to `simple` per OpenAPI 3.1.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<ParameterStyle>,
    /// When `true`, array/object header values generate separate entries per item/key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explode: Option<bool>,
    /// Schema of the header value (mutually exclusive with `content`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema: Option<Value>,
    /// Map containing the representation for the header (OpenAPI 3.1.0 alternative to `schema`;
    /// must contain a single entry).
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub content: IndexMap<String, MediaTypeSpec>,
    /// Optional single example of the header's value (mutually exclusive with `examples`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example: Option<Value>,
    /// Optional named examples of the header's value (mutually exclusive with `example`).
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub examples: IndexMap<String, RefOr<ExampleSpec>>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl HeaderSpec {
    /// Create a schema-backed header specification.
    pub fn new(schema: Value) -> Self {
        Self {
            description: None,
            required: None,
            deprecated: None,
            style: None,
            explode: None,
            schema: Some(schema),
            content: IndexMap::new(),
            example: None,
            examples: IndexMap::new(),
            extensions: IndexMap::new(),
        }
    }

    /// Create a `content`-backed header specification (OpenAPI 3.1.0 alternative to `schema`).
    pub fn with_content(media_type: impl Into<String>, media: MediaTypeSpec) -> Self {
        let mut content = IndexMap::new();
        content.insert(media_type.into(), media);
        Self {
            description: None,
            required: None,
            deprecated: None,
            style: None,
            explode: None,
            schema: None,
            content,
            example: None,
            examples: IndexMap::new(),
            extensions: IndexMap::new(),
        }
    }

    /// Attach a human-readable description to this header.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Mark whether this header is required.
    pub fn required(mut self, required: bool) -> Self {
        self.required = Some(required);
        self
    }

    /// Mark whether this header is deprecated.
    pub fn deprecated(mut self, deprecated: bool) -> Self {
        self.deprecated = Some(deprecated);
        self
    }

    /// Set the serialization [`ParameterStyle`] for this header (`style`).
    pub fn style(mut self, style: ParameterStyle) -> Self {
        self.style = Some(style);
        self
    }

    /// Set whether array/object values are exploded (`explode`).
    pub fn explode(mut self, explode: bool) -> Self {
        self.explode = Some(explode);
        self
    }

    /// Set the header's JSON Schema (clears `content` to maintain OpenAPI 3.1.0 exclusivity).
    pub fn schema(mut self, schema: Value) -> Self {
        self.content.clear();
        self.schema = Some(schema);
        self
    }

    /// Set the header's `content` representation (clears `schema` and replaces any previous
    /// `content` entry so the map contains exactly one media type per OpenAPI 3.1.0).
    pub fn content(mut self, media_type: impl Into<String>, media: MediaTypeSpec) -> Self {
        self.schema = None;
        self.content.clear();
        self.content.insert(media_type.into(), media);
        self
    }

    /// Shorthand for [`Self::content`] wrapping `schema` in [`MediaTypeSpec::new`].
    pub fn content_schema(mut self, media_type: impl Into<String>, schema: Value) -> Self {
        self = self.content(media_type, MediaTypeSpec::new(schema));
        self
    }

    /// Attach a singular example value to this header (clears `examples`).
    pub fn example(mut self, example: Value) -> Self {
        self.examples.clear();
        self.example = Some(example);
        self
    }

    /// Add or replace a named [`ExampleSpec`] or [`Reference`] in `examples` (clears singular
    /// `example`).
    pub fn named_example(
        mut self,
        name: impl Into<String>,
        example: impl Into<RefOr<ExampleSpec>>,
    ) -> Self {
        self.example = None;
        self.examples.insert(name.into(), example.into());
        self
    }

    /// Add or replace multiple named [`ExampleSpec`] / [`Reference`] entries in `examples`
    /// (clears singular `example`).
    pub fn examples<I, K, E>(mut self, examples: I) -> Self
    where
        I: IntoIterator<Item = (K, E)>,
        K: Into<String>,
        E: Into<RefOr<ExampleSpec>>,
    {
        self.example = None;
        for (name, example) in examples {
            self.examples.insert(name.into(), example.into());
        }
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// OpenAPI 3.1.0 XML Object (`schema.xml`) providing fine-grained XML serialization metadata.
///
/// ```
/// use laravel_rust_openapi_doc::XmlSpec;
///
/// let xml = XmlSpec::new()
///     .name("book")
///     .namespace("https://example.com/ns/books")
///     .prefix("bk")
///     .wrapped(true);
/// assert_eq!(xml.name.as_deref(), Some("book"));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct XmlSpec {
    /// Replaces the name of the element/attribute used for the described schema property.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// URI of the namespace definition.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// Prefix to be used for the `name`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Declares whether the property translates to an attribute instead of an element.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attribute: Option<bool>,
    /// Signifies whether an array is wrapped (e.g. `<books><book/></books>`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrapped: Option<bool>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl XmlSpec {
    /// Create an empty [`XmlSpec`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the XML element or attribute `name`.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Set the XML `namespace` URI.
    pub fn namespace(mut self, namespace: impl Into<String>) -> Self {
        self.namespace = Some(namespace.into());
        self
    }

    /// Set the XML namespace `prefix`.
    pub fn prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = Some(prefix.into());
        self
    }

    /// Mark whether the property serializes as an XML attribute (`attribute`).
    pub fn attribute(mut self, attribute: bool) -> Self {
        self.attribute = Some(attribute);
        self
    }

    /// Mark whether an array property is wrapped (`wrapped`).
    pub fn wrapped(mut self, wrapped: bool) -> Self {
        self.wrapped = Some(wrapped);
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }

    /// Whether no XML metadata or extensions are set.
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.namespace.is_none()
            && self.prefix.is_none()
            && self.attribute.is_none()
            && self.wrapped.is_none()
            && self.extensions.is_empty()
    }
}

/// OpenAPI 3.1.0 Discriminator Object (`schema.discriminator`) aiding polymorphism/serialization.
///
/// ```
/// use laravel_rust_openapi_doc::DiscriminatorSpec;
///
/// let disc = DiscriminatorSpec::new("petType")
///     .mapping("cat", "#/components/schemas/Cat")
///     .mapping("dog", "#/components/schemas/Dog");
/// assert_eq!(disc.property_name, "petType");
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DiscriminatorSpec {
    /// Name of the property in the payload that holds the discriminator value.
    #[serde(rename = "propertyName")]
    pub property_name: String,
    /// Optional map of payload values to schema names or `$ref` URIs.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub mapping: IndexMap<String, String>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl DiscriminatorSpec {
    /// Create a discriminator for `property_name`.
    pub fn new(property_name: impl Into<String>) -> Self {
        Self {
            property_name: property_name.into(),
            mapping: IndexMap::new(),
            extensions: IndexMap::new(),
        }
    }

    /// Map a discriminator payload value to a schema name or `$ref` URI.
    pub fn mapping(mut self, value: impl Into<String>, schema_ref: impl Into<String>) -> Self {
        self.mapping.insert(value.into(), schema_ref.into());
        self
    }

    /// Map multiple discriminator payload values from an iterator of `(value, schema_ref)` pairs.
    pub fn mappings<I, K, V>(mut self, mappings: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        for (value, schema_ref) in mappings {
            self.mapping.insert(value.into(), schema_ref.into());
        }
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// Reusable components (`components` object).
///
/// Supports all ten OpenAPI 3.1.0 reusable component collections (`schemas`, `responses`,
/// `parameters`, `examples`, `requestBodies`, `headers`, `securitySchemes`, `links`, `callbacks`,
/// and `pathItems`) plus `x-*` specification extensions.
///
/// ```
/// use laravel_rust_openapi_doc::{Components, ExampleSpec};
/// use serde_json::json;
///
/// let components = Components::default().example(
///     "DefaultProject",
///     ExampleSpec::new(json!({ "name": "Acme" })).summary("Default project"),
/// );
/// assert!(!components.is_empty());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Components {
    /// Reusable schemas referenced via `#/components/schemas/<Name>`.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub schemas: IndexMap<String, Value>,
    /// Reusable responses referenced via `#/components/responses/<Name>`.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub responses: IndexMap<String, RefOr<ResponseSpec>>,
    /// Reusable parameters referenced via `#/components/parameters/<Name>`.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub parameters: IndexMap<String, RefOr<ParameterSpec>>,
    /// Reusable examples referenced via `#/components/examples/<Name>`.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub examples: IndexMap<String, RefOr<ExampleSpec>>,
    /// Reusable request bodies referenced via `#/components/requestBodies/<Name>`.
    #[serde(
        rename = "requestBodies",
        default,
        skip_serializing_if = "IndexMap::is_empty"
    )]
    pub request_bodies: IndexMap<String, RefOr<RequestBodySpec>>,
    /// Reusable headers referenced via `#/components/headers/<Name>`.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub headers: IndexMap<String, RefOr<HeaderSpec>>,
    /// Reusable security schemes referenced by security requirements.
    #[serde(
        rename = "securitySchemes",
        default,
        skip_serializing_if = "IndexMap::is_empty"
    )]
    pub security_schemes: IndexMap<String, RefOr<SecuritySchemeSpec>>,
    /// Reusable links referenced via `#/components/links/<Name>`.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub links: IndexMap<String, RefOr<LinkSpec>>,
    /// Reusable callback definitions referenced via `#/components/callbacks/<Name>`.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub callbacks: IndexMap<String, RefOr<CallbackSpec>>,
    /// Reusable path items referenced via `#/components/pathItems/<Name>` (OpenAPI 3.1.0).
    #[serde(
        rename = "pathItems",
        default,
        skip_serializing_if = "IndexMap::is_empty"
    )]
    pub path_items: IndexMap<String, PathItem>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl Components {
    /// Create an empty [`Components`] container.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or replace a schema under `components.schemas`.
    pub fn schema(mut self, name: impl Into<String>, schema: Value) -> Self {
        self.schemas.insert(name.into(), schema);
        self
    }

    /// Insert or replace a response under `components.responses`.
    pub fn response(
        mut self,
        name: impl Into<String>,
        response: impl Into<RefOr<ResponseSpec>>,
    ) -> Self {
        self.responses.insert(name.into(), response.into());
        self
    }

    /// Insert or replace a parameter under `components.parameters`.
    pub fn parameter(
        mut self,
        name: impl Into<String>,
        parameter: impl Into<RefOr<ParameterSpec>>,
    ) -> Self {
        self.parameters.insert(name.into(), parameter.into());
        self
    }

    /// Insert or replace an example under `components.examples`.
    pub fn example(
        mut self,
        name: impl Into<String>,
        example: impl Into<RefOr<ExampleSpec>>,
    ) -> Self {
        self.examples.insert(name.into(), example.into());
        self
    }

    /// Insert or replace a request body under `components.requestBodies`.
    pub fn request_body(
        mut self,
        name: impl Into<String>,
        body: impl Into<RefOr<RequestBodySpec>>,
    ) -> Self {
        self.request_bodies.insert(name.into(), body.into());
        self
    }

    /// Insert or replace a header under `components.headers`.
    pub fn header(mut self, name: impl Into<String>, header: impl Into<RefOr<HeaderSpec>>) -> Self {
        self.headers.insert(name.into(), header.into());
        self
    }

    /// Insert or replace a security scheme under `components.securitySchemes`.
    pub fn security_scheme(
        mut self,
        name: impl Into<String>,
        scheme: impl Into<RefOr<SecuritySchemeSpec>>,
    ) -> Self {
        self.security_schemes.insert(name.into(), scheme.into());
        self
    }

    /// Insert or replace a link under `components.links`.
    pub fn link(mut self, name: impl Into<String>, link: impl Into<RefOr<LinkSpec>>) -> Self {
        self.links.insert(name.into(), link.into());
        self
    }

    /// Insert or replace a callback under `components.callbacks`.
    pub fn callback(
        mut self,
        name: impl Into<String>,
        callback: impl Into<RefOr<CallbackSpec>>,
    ) -> Self {
        self.callbacks.insert(name.into(), callback.into());
        self
    }

    /// Insert or replace a path item under `components.pathItems`.
    pub fn path_item(mut self, name: impl Into<String>, path_item: PathItem) -> Self {
        self.path_items.insert(name.into(), path_item);
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }

    /// Whether all component maps and extensions are empty.
    pub fn is_empty(&self) -> bool {
        self.schemas.is_empty()
            && self.responses.is_empty()
            && self.parameters.is_empty()
            && self.examples.is_empty()
            && self.request_bodies.is_empty()
            && self.headers.is_empty()
            && self.security_schemes.is_empty()
            && self.links.is_empty()
            && self.callbacks.is_empty()
            && self.path_items.is_empty()
            && self.extensions.is_empty()
    }
}

/// OpenAPI 3.1.0 security scheme definition.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type")]
pub enum SecuritySchemeSpec {
    /// HTTP authentication (Bearer, Basic, Digest, etc.).
    #[serde(rename = "http")]
    Http {
        /// HTTP Authorization scheme (`bearer`, `basic`, `digest`, ...).
        scheme: String,
        /// Optional hint for bearer token format (e.g. `JWT`).
        #[serde(rename = "bearerFormat", skip_serializing_if = "Option::is_none")]
        bearer_format: Option<String>,
        /// Optional description.
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        /// Specification extensions (`x-*` fields).
        #[serde(flatten)]
        extensions: IndexMap<String, Value>,
    },
    /// API key sent in header, query parameter, or cookie.
    #[serde(rename = "apiKey")]
    ApiKey {
        /// Name of the header, query, or cookie parameter.
        name: String,
        /// Location (`header`, `query`, or `cookie`).
        #[serde(rename = "in")]
        location: ApiKeyLocation,
        /// Optional description.
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        /// Specification extensions (`x-*` fields).
        #[serde(flatten)]
        extensions: IndexMap<String, Value>,
    },
    /// Mutual TLS client-certificate authentication (OpenAPI 3.1.0).
    #[serde(rename = "mutualTLS")]
    MutualTls {
        /// Optional description.
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        /// Specification extensions (`x-*` fields).
        #[serde(flatten)]
        extensions: IndexMap<String, Value>,
    },
    /// OAuth 2.0 authentication scheme.
    #[serde(rename = "oauth2")]
    OAuth2 {
        /// Configuration information for the supported OAuth 2.0 flow types.
        flows: Box<OAuthFlows>,
        /// Optional description.
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        /// Specification extensions (`x-*` fields).
        #[serde(flatten)]
        extensions: IndexMap<String, Value>,
    },
    /// OpenID Connect discovery URL.
    #[serde(rename = "openIdConnect")]
    OpenIdConnect {
        /// OpenID Connect discovery URL.
        #[serde(rename = "openIdConnectUrl")]
        open_id_connect_url: String,
        /// Optional description.
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        /// Specification extensions (`x-*` fields).
        #[serde(flatten)]
        extensions: IndexMap<String, Value>,
    },
}

impl SecuritySchemeSpec {
    /// Attach a specification extension (`x-*` field) to this security scheme.
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        let key = normalize_extension_key(key);
        match &mut self {
            Self::Http { extensions, .. }
            | Self::ApiKey { extensions, .. }
            | Self::MutualTls { extensions, .. }
            | Self::OAuth2 { extensions, .. }
            | Self::OpenIdConnect { extensions, .. } => {
                extensions.insert(key, value);
            }
        }
        self
    }

    /// Attach multiple specification extensions (`x-*` fields) to this security scheme.
    pub fn extensions<I, K>(mut self, items: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        match &mut self {
            Self::Http { extensions, .. }
            | Self::ApiKey { extensions, .. }
            | Self::MutualTls { extensions, .. }
            | Self::OAuth2 { extensions, .. }
            | Self::OpenIdConnect { extensions, .. } => {
                for (key, value) in items {
                    extensions.insert(normalize_extension_key(key), value);
                }
            }
        }
        self
    }
}

/// Configuration for the supported OAuth 2.0 flow types (`components.securitySchemes.<name>.flows`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct OAuthFlows {
    /// Configuration for the OAuth Implicit flow.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub implicit: Option<OAuthFlow>,
    /// Configuration for the OAuth Resource Owner Password flow.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<OAuthFlow>,
    /// Configuration for the OAuth Client Credentials flow.
    #[serde(rename = "clientCredentials", skip_serializing_if = "Option::is_none")]
    pub client_credentials: Option<OAuthFlow>,
    /// Configuration for the OAuth Authorization Code flow.
    #[serde(rename = "authorizationCode", skip_serializing_if = "Option::is_none")]
    pub authorization_code: Option<OAuthFlow>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl OAuthFlows {
    /// Create an empty [`OAuthFlows`] container.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the OAuth Implicit flow configuration.
    pub fn implicit(mut self, flow: OAuthFlow) -> Self {
        self.implicit = Some(flow);
        self
    }

    /// Set the OAuth Resource Owner Password flow configuration.
    pub fn password(mut self, flow: OAuthFlow) -> Self {
        self.password = Some(flow);
        self
    }

    /// Set the OAuth Client Credentials flow configuration.
    pub fn client_credentials(mut self, flow: OAuthFlow) -> Self {
        self.client_credentials = Some(flow);
        self
    }

    /// Set the OAuth Authorization Code flow configuration.
    pub fn authorization_code(mut self, flow: OAuthFlow) -> Self {
        self.authorization_code = Some(flow);
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }

    /// Whether no OAuth 2.0 flows or extensions have been configured.
    pub fn is_empty(&self) -> bool {
        self.implicit.is_none()
            && self.password.is_none()
            && self.client_credentials.is_none()
            && self.authorization_code.is_none()
            && self.extensions.is_empty()
    }
}

/// Configuration details for a single OAuth 2.0 flow.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct OAuthFlow {
    /// Authorization URL to be used for this flow (`implicit`, `authorizationCode`).
    #[serde(rename = "authorizationUrl", skip_serializing_if = "Option::is_none")]
    pub authorization_url: Option<String>,
    /// Token URL to be used for this flow (`password`, `clientCredentials`, `authorizationCode`).
    #[serde(rename = "tokenUrl", skip_serializing_if = "Option::is_none")]
    pub token_url: Option<String>,
    /// Optional URL to be used for obtaining refresh tokens.
    #[serde(rename = "refreshUrl", skip_serializing_if = "Option::is_none")]
    pub refresh_url: Option<String>,
    /// Available scopes for the OAuth 2.0 security scheme (scope name -> short description).
    pub scopes: IndexMap<String, String>,
    /// Specification extensions (`x-*` fields).
    #[serde(flatten)]
    pub extensions: IndexMap<String, Value>,
}

impl OAuthFlow {
    /// Create an OAuth Implicit flow requiring an `authorizationUrl`.
    pub fn implicit(authorization_url: impl Into<String>) -> Self {
        Self {
            authorization_url: Some(authorization_url.into()),
            token_url: None,
            refresh_url: None,
            scopes: IndexMap::new(),
            extensions: IndexMap::new(),
        }
    }

    /// Create an OAuth Resource Owner Password flow requiring a `tokenUrl`.
    pub fn password(token_url: impl Into<String>) -> Self {
        Self {
            authorization_url: None,
            token_url: Some(token_url.into()),
            refresh_url: None,
            scopes: IndexMap::new(),
            extensions: IndexMap::new(),
        }
    }

    /// Create an OAuth Client Credentials flow requiring a `tokenUrl`.
    pub fn client_credentials(token_url: impl Into<String>) -> Self {
        Self {
            authorization_url: None,
            token_url: Some(token_url.into()),
            refresh_url: None,
            scopes: IndexMap::new(),
            extensions: IndexMap::new(),
        }
    }

    /// Create an OAuth Authorization Code flow requiring both `authorizationUrl` and `tokenUrl`.
    pub fn authorization_code(
        authorization_url: impl Into<String>,
        token_url: impl Into<String>,
    ) -> Self {
        Self {
            authorization_url: Some(authorization_url.into()),
            token_url: Some(token_url.into()),
            refresh_url: None,
            scopes: IndexMap::new(),
            extensions: IndexMap::new(),
        }
    }

    /// Set the URL used for obtaining refresh tokens (`refreshUrl`).
    pub fn refresh_url(mut self, url: impl Into<String>) -> Self {
        self.refresh_url = Some(url.into());
        self
    }

    /// Register a single OAuth 2.0 scope and its short description.
    pub fn scope(mut self, name: impl Into<String>, description: impl Into<String>) -> Self {
        self.scopes.insert(name.into(), description.into());
        self
    }

    /// Register multiple OAuth 2.0 scopes from an iterator of `(name, description)` pairs.
    pub fn scopes<I, K, V>(mut self, scopes: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        for (name, description) in scopes {
            self.scopes.insert(name.into(), description.into());
        }
        self
    }

    /// Attach a specification extension (`x-*` field).
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extensions.insert(normalize_extension_key(key), value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields).
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        for (key, value) in extensions {
            self.extensions.insert(normalize_extension_key(key), value);
        }
        self
    }
}

/// Location of an `apiKey` security scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ApiKeyLocation {
    /// HTTP header.
    Header,
    /// Query parameter.
    Query,
    /// Cookie.
    Cookie,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn serializes_server_with_and_without_variables() {
        let plain = Server::new("https://api.example.com").description("Production");
        assert_eq!(
            serde_json::to_value(&plain).unwrap(),
            json!({
                "url": "https://api.example.com",
                "description": "Production"
            })
        );

        let templated = Server::new("https://{env}.{region}.example.com:{port}")
            .description("Regional API")
            .variable(
                "env",
                ServerVariable::new("prod")
                    .enum_values(["prod", "staging"])
                    .description("Deployment environment"),
            )
            .variables([
                ("region", ServerVariable::new("us-east-1")),
                (
                    "port",
                    ServerVariable::new("443").enum_values(["443", "8443"]),
                ),
            ]);

        assert_eq!(
            serde_json::to_value(&templated).unwrap(),
            json!({
                "url": "https://{env}.{region}.example.com:{port}",
                "description": "Regional API",
                "variables": {
                    "env": {
                        "enum": ["prod", "staging"],
                        "default": "prod",
                        "description": "Deployment environment"
                    },
                    "region": {
                        "default": "us-east-1"
                    },
                    "port": {
                        "enum": ["443", "8443"],
                        "default": "443"
                    }
                }
            })
        );
    }

    #[test]
    fn serializes_path_item_and_operation_servers() {
        let empty_item = PathItem {
            get: Some(OperationSpec::default()),
            ..PathItem::default()
        };
        let empty_json = serde_json::to_value(&empty_item).unwrap();
        assert!(empty_json.get("servers").is_none());
        assert!(empty_json["get"].get("servers").is_none());

        let mut item = PathItem::default().server(
            Server::new("https://{account}.example.com")
                .variable("account", ServerVariable::new("demo")),
        );
        let mut op = OperationSpec::default();
        op.servers
            .push(Server::new("https://uploads.example.com").description("Dedicated upload host"));
        item.set_method("post", op);

        assert_eq!(
            serde_json::to_value(&item).unwrap(),
            json!({
                "servers": [
                    {
                        "url": "https://{account}.example.com",
                        "variables": {
                            "account": { "default": "demo" }
                        }
                    }
                ],
                "post": {
                    "responses": {},
                    "servers": [
                        {
                            "url": "https://uploads.example.com",
                            "description": "Dedicated upload host"
                        }
                    ]
                }
            })
        );
    }

    #[test]
    fn serializes_webhooks_and_path_item_components() {
        let minimal_spec = OpenApiSpec {
            openapi: OPENAPI_VERSION.to_owned(),
            info: Info::new("Empty", "1.0.0"),
            json_schema_dialect: None,
            servers: Vec::new(),
            paths: IndexMap::new(),
            webhooks: IndexMap::new(),
            components: Components::default(),
            security: Vec::new(),
            tags: Vec::new(),
            external_docs: None,
            extensions: IndexMap::new(),
        };
        let minimal_json = minimal_spec.to_value().unwrap();
        assert!(minimal_json.get("webhooks").is_none());
        assert!(minimal_json.get("components").is_none());

        let mut webhooks = IndexMap::new();
        webhooks.insert(
            "order.created".to_owned(),
            PathItem::new()
                .summary("Order created webhook")
                .description("Sent whenever a new order is persisted.")
                .parameter(
                    ParameterSpec::header("X-Webhook-Signature", json!({ "type": "string" }))
                        .description("HMAC-SHA256 signature")
                        .required(true),
                )
                .post(
                    OperationSpec::new()
                        .operation_id("webhooks.order_created")
                        .summary("Receive order.created")
                        .tag("Webhooks")
                        .request_body(
                            RequestBodySpec::json(json!({ "$ref": "#/components/schemas/Order" }))
                                .description("Newly created order"),
                        )
                        .response("200", ResponseSpec::empty("Webhook acknowledged")),
                ),
        );
        webhooks.insert(
            "order.cancelled".to_owned(),
            PathItem::component("OrderCancelledWebhook"),
        );

        let mut components = Components::default();
        components.path_items.insert(
            "OrderCancelledWebhook".to_owned(),
            PathItem::new().post(
                OperationSpec::new()
                    .summary("Order cancelled")
                    .response("200", ResponseSpec::empty("OK")),
            ),
        );
        assert!(!components.is_empty());

        let spec = OpenApiSpec {
            webhooks,
            components,
            ..minimal_spec
        };
        let value = spec.to_value().unwrap();
        assert_eq!(
            value["webhooks"]["order.created"],
            json!({
                "summary": "Order created webhook",
                "description": "Sent whenever a new order is persisted.",
                "parameters": [
                    {
                        "name": "X-Webhook-Signature",
                        "in": "header",
                        "description": "HMAC-SHA256 signature",
                        "required": true,
                        "schema": { "type": "string" }
                    }
                ],
                "post": {
                    "operationId": "webhooks.order_created",
                    "summary": "Receive order.created",
                    "tags": ["Webhooks"],
                    "requestBody": {
                        "description": "Newly created order",
                        "required": true,
                        "content": {
                            "application/json": {
                                "schema": { "$ref": "#/components/schemas/Order" }
                            }
                        }
                    },
                    "responses": {
                        "200": { "description": "Webhook acknowledged" }
                    }
                }
            })
        );
        assert_eq!(
            value["webhooks"]["order.cancelled"],
            json!({ "$ref": "#/components/pathItems/OrderCancelledWebhook" })
        );
        assert_eq!(
            value["components"]["pathItems"]["OrderCancelledWebhook"]["post"]["summary"],
            "Order cancelled"
        );
    }

    #[test]
    fn serializes_operation_callbacks_and_component_callbacks() {
        let empty_op = OperationSpec::default();
        let empty_op_json = serde_json::to_value(&empty_op).unwrap();
        assert!(empty_op_json.get("callbacks").is_none());
        assert!(CallbackSpec::new().is_empty());
        assert!(PathItem::new().is_empty());

        let multi_expr = CallbackSpec::post(
            "{$request.body#/successUrl}",
            OperationSpec::new()
                .summary("Job succeeded")
                .request_body(RequestBodySpec::json(json!({ "type": "object" })))
                .response("200", ResponseSpec::empty("Received")),
        )
        .with_post(
            "{$request.body#/failureUrl}",
            OperationSpec::new()
                .summary("Job failed")
                .response("200", ResponseSpec::empty("Received")),
        );
        assert!(!multi_expr.is_empty());

        let ref_cb = CallbackSpec::component("SharedEvents")
            .summary("Shared event stream")
            .description("Reuses the shared callback contract.");
        assert!(!ref_cb.is_empty());

        let op = OperationSpec::new()
            .summary("Start export job")
            .callback("jobEvents", multi_expr)
            .callback("audit", ref_cb)
            .response("202", ResponseSpec::empty("Accepted"));

        assert_eq!(
            serde_json::to_value(&op).unwrap(),
            json!({
                "summary": "Start export job",
                "responses": {
                    "202": { "description": "Accepted" }
                },
                "callbacks": {
                    "jobEvents": {
                        "{$request.body#/successUrl}": {
                            "post": {
                                "summary": "Job succeeded",
                                "requestBody": {
                                    "required": true,
                                    "content": {
                                        "application/json": {
                                            "schema": { "type": "object" }
                                        }
                                    }
                                },
                                "responses": {
                                    "200": { "description": "Received" }
                                }
                            }
                        },
                        "{$request.body#/failureUrl}": {
                            "post": {
                                "summary": "Job failed",
                                "responses": {
                                    "200": { "description": "Received" }
                                }
                            }
                        }
                    },
                    "audit": {
                        "$ref": "#/components/callbacks/SharedEvents",
                        "summary": "Shared event stream",
                        "description": "Reuses the shared callback contract."
                    }
                }
            })
        );

        let components = Components::default().callback(
            "SharedEvents",
            CallbackSpec::post(
                "{$request.header.X-Callback-Url}",
                OperationSpec::new().response("204", ResponseSpec::empty("No Content")),
            ),
        );
        assert!(!components.is_empty());
        assert_eq!(
            serde_json::to_value(&components).unwrap(),
            json!({
                "callbacks": {
                    "SharedEvents": {
                        "{$request.header.X-Callback-Url}": {
                            "post": {
                                "responses": {
                                    "204": { "description": "No Content" }
                                }
                            }
                        }
                    }
                }
            })
        );
    }

    #[test]
    fn serializes_media_type_and_request_body_encoding_objects() {
        // Plain MediaTypeSpec omits `encoding` when empty
        let plain_media = MediaTypeSpec::new(json!({ "type": "object" }));
        assert_eq!(
            serde_json::to_value(&plain_media).unwrap(),
            json!({ "schema": { "type": "object" } })
        );
        assert!(EncodingSpec::new().is_empty());

        // EncodingStyle serializes all 4 OpenAPI 3.1.0 query/form styles in camelCase
        assert_eq!(serde_json::to_value(EncodingStyle::Form).unwrap(), "form");
        assert_eq!(
            serde_json::to_value(EncodingStyle::SpaceDelimited).unwrap(),
            "spaceDelimited"
        );
        assert_eq!(
            serde_json::to_value(EncodingStyle::PipeDelimited).unwrap(),
            "pipeDelimited"
        );
        assert_eq!(
            serde_json::to_value(EncodingStyle::DeepObject).unwrap(),
            "deepObject"
        );

        // Multipart request body with full EncodingSpec (contentType, headers, style, explode, allowReserved)
        let multipart_body = RequestBodySpec::multipart(json!({
            "type": "object",
            "properties": {
                "avatar": { "type": "string", "contentMediaType": "application/octet-stream" },
                "metadata": { "type": "object" },
                "tags": { "type": "array", "items": { "type": "string" } }
            }
        }))
        .description("Upload profile avatar")
        .encoding(
            "avatar",
            EncodingSpec::new()
                .content_type("image/png, image/jpeg")
                .header(
                    "X-File-Checksum",
                    HeaderSpec::new(json!({ "type": "string" })).description("SHA-256 hex digest"),
                )
                .headers([(
                    "X-Part-Index",
                    HeaderSpec::new(json!({ "type": "integer", "minimum": 0 })),
                )]),
        )
        .encodings([
            (
                "metadata",
                EncodingSpec::new().content_type("application/json"),
            ),
            (
                "tags",
                EncodingSpec::new()
                    .style(EncodingStyle::PipeDelimited)
                    .explode(false)
                    .allow_reserved(true),
            ),
        ]);

        assert_eq!(
            serde_json::to_value(&multipart_body).unwrap(),
            json!({
                "description": "Upload profile avatar",
                "required": true,
                "content": {
                    "multipart/form-data": {
                        "schema": {
                            "type": "object",
                            "properties": {
                                "avatar": { "type": "string", "contentMediaType": "application/octet-stream" },
                                "metadata": { "type": "object" },
                                "tags": { "type": "array", "items": { "type": "string" } }
                            }
                        },
                        "encoding": {
                            "avatar": {
                                "contentType": "image/png, image/jpeg",
                                "headers": {
                                    "X-File-Checksum": {
                                        "description": "SHA-256 hex digest",
                                        "schema": { "type": "string" }
                                    },
                                    "X-Part-Index": {
                                        "schema": { "type": "integer", "minimum": 0 }
                                    }
                                }
                            },
                            "metadata": {
                                "contentType": "application/json"
                            },
                            "tags": {
                                "style": "pipeDelimited",
                                "explode": false,
                                "allowReserved": true
                            }
                        }
                    }
                }
            })
        );

        // Multi-content RequestBodySpec only attaches `.encoding(...)` to multipart/form media types
        let mixed_body = RequestBodySpec::json(json!({ "type": "object" }))
            .content(
                "application/x-www-form-urlencoded",
                MediaTypeSpec::new(json!({ "type": "object" })),
            )
            .encoding(
                "filter",
                EncodingSpec::new()
                    .style(EncodingStyle::DeepObject)
                    .explode(true),
            );
        let mixed_val = serde_json::to_value(&mixed_body).unwrap();
        assert!(
            mixed_val["content"]["application/json"]
                .get("encoding")
                .is_none()
        );
        assert_eq!(
            mixed_val["content"]["application/x-www-form-urlencoded"]["encoding"]["filter"],
            json!({
                "style": "deepObject",
                "explode": true
            })
        );

        // Form-urlencoded convenience constructor
        let form_body = RequestBodySpec::form_urlencoded(json!({ "type": "object" })).encoding(
            "scopes",
            EncodingSpec::new()
                .style(EncodingStyle::SpaceDelimited)
                .explode(false),
        );
        let form_val = serde_json::to_value(&form_body).unwrap();
        assert_eq!(
            form_val["content"]["application/x-www-form-urlencoded"]["encoding"]["scopes"],
            json!({
                "style": "spaceDelimited",
                "explode": false
            })
        );
    }

    #[test]
    fn serializes_parameter_serialization_content_examples_and_responses() {
        // All 7 OpenAPI 3.1.0 ParameterStyle variants serialize in camelCase
        assert_eq!(
            serde_json::to_value(ParameterStyle::Matrix).unwrap(),
            "matrix"
        );
        assert_eq!(
            serde_json::to_value(ParameterStyle::Label).unwrap(),
            "label"
        );
        assert_eq!(serde_json::to_value(ParameterStyle::Form).unwrap(), "form");
        assert_eq!(
            serde_json::to_value(ParameterStyle::Simple).unwrap(),
            "simple"
        );
        assert_eq!(
            serde_json::to_value(ParameterStyle::SpaceDelimited).unwrap(),
            "spaceDelimited"
        );
        assert_eq!(
            serde_json::to_value(ParameterStyle::PipeDelimited).unwrap(),
            "pipeDelimited"
        );
        assert_eq!(
            serde_json::to_value(ParameterStyle::DeepObject).unwrap(),
            "deepObject"
        );

        // Schema-backed parameter with full serialization controls and named examples
        let tags_param = ParameterSpec::query(
            "tags",
            json!({ "type": "array", "items": { "type": "string" } }),
        )
        .description("Filter by tags")
        .required(false)
        .deprecated(true)
        .allow_empty_value(false)
        .style(ParameterStyle::PipeDelimited)
        .explode(false)
        .allow_reserved(true)
        .example(json!(["will-be-cleared"]))
        .named_example(
            "rust",
            ExampleSpec::new(json!(["rust"]))
                .summary("Single tag")
                .description("Only Rust entries"),
        )
        .examples([
            (
                "external",
                ExampleSpec::external("https://example.com/examples/tags.json")
                    .summary("External tags"),
            ),
            ("shared", ExampleSpec::component("SharedTags")),
        ]);

        assert_eq!(
            serde_json::to_value(&tags_param).unwrap(),
            json!({
                "name": "tags",
                "in": "query",
                "description": "Filter by tags",
                "required": false,
                "deprecated": true,
                "allowEmptyValue": false,
                "style": "pipeDelimited",
                "explode": false,
                "allowReserved": true,
                "schema": { "type": "array", "items": { "type": "string" } },
                "examples": {
                    "rust": {
                        "summary": "Single tag",
                        "description": "Only Rust entries",
                        "value": ["rust"]
                    },
                    "external": {
                        "summary": "External tags",
                        "externalValue": "https://example.com/examples/tags.json"
                    },
                    "shared": {
                        "$ref": "#/components/examples/SharedTags"
                    }
                }
            })
        );

        // Switching back to singular `example` clears `examples`
        let singular_example = tags_param.clone().example(json!(["rust", "openapi"]));
        let singular_val = serde_json::to_value(&singular_example).unwrap();
        assert_eq!(singular_val["example"], json!(["rust", "openapi"]));
        assert!(singular_val.get("examples").is_none());

        // `content`-backed parameter omits `schema` and enforces single-entry content map
        let content_param = ParameterSpec::with_content(
            "filter",
            ParameterLocation::Query,
            "application/json",
            MediaTypeSpec::new(json!({ "$ref": "#/components/schemas/Filter" }))
                .example(json!({ "status": "active" })),
        )
        .description("JSON-encoded filter");

        assert_eq!(
            serde_json::to_value(&content_param).unwrap(),
            json!({
                "name": "filter",
                "in": "query",
                "description": "JSON-encoded filter",
                "required": false,
                "content": {
                    "application/json": {
                        "schema": { "$ref": "#/components/schemas/Filter" },
                        "example": { "status": "active" }
                    }
                }
            })
        );

        // Switching `.content(...)` -> `.schema(...)` maintains mutual exclusivity
        let replaced_content = content_param
            .clone()
            .content_schema("text/plain", json!({ "type": "string" }));
        assert_eq!(replaced_content.content.len(), 1);
        assert!(replaced_content.content.contains_key("text/plain"));
        assert!(replaced_content.schema.is_none());

        let back_to_schema = replaced_content.schema(json!({ "type": "string" }));
        assert!(back_to_schema.content.is_empty());
        assert_eq!(back_to_schema.schema, Some(json!({ "type": "string" })));

        // ResponseSpec with non-JSON media types, named examples, and rich HeaderSpec
        let resp = ResponseSpec::from_media(
            "Exported report",
            "text/csv",
            MediaTypeSpec::new(json!({ "type": "string" })).named_example(
                "sample",
                ExampleSpec::new(json!("id,name\n1,Alice")).summary("Sample CSV"),
            ),
        )
        .content_schema("application/xml", json!({ "type": "string" }))
        .header(
            "Content-Disposition",
            HeaderSpec::new(json!({ "type": "string" }))
                .description("Download filename")
                .required(true)
                .example(json!("attachment; filename=\"report.csv\"")),
        )
        .header(
            "X-Legacy-Format",
            HeaderSpec::new(json!({ "type": "string" })).deprecated(true),
        );

        assert_eq!(
            serde_json::to_value(&resp).unwrap(),
            json!({
                "description": "Exported report",
                "headers": {
                    "Content-Disposition": {
                        "description": "Download filename",
                        "required": true,
                        "schema": { "type": "string" },
                        "example": "attachment; filename=\"report.csv\""
                    },
                    "X-Legacy-Format": {
                        "deprecated": true,
                        "schema": { "type": "string" }
                    }
                },
                "content": {
                    "text/csv": {
                        "schema": { "type": "string" },
                        "examples": {
                            "sample": {
                                "summary": "Sample CSV",
                                "value": "id,name\n1,Alice"
                            }
                        }
                    },
                    "application/xml": {
                        "schema": { "type": "string" }
                    }
                }
            })
        );
    }

    #[test]
    fn serializes_example_objects_component_examples_and_body_response_examples() {
        assert!(ExampleSpec::default().is_empty());

        // ExampleSpec variants & mutual exclusivity (value / externalValue / $ref)
        let inline_ex = ExampleSpec::new(json!({ "name": "Acme" }))
            .summary("Acme project")
            .description("A minimal valid project payload");
        assert!(!inline_ex.is_empty());
        assert_eq!(
            serde_json::to_value(&inline_ex).unwrap(),
            json!({
                "summary": "Acme project",
                "description": "A minimal valid project payload",
                "value": { "name": "Acme" }
            })
        );

        let null_ex = ExampleSpec::new(Value::Null).summary("Null value");
        assert_eq!(
            serde_json::to_value(&null_ex).unwrap(),
            json!({
                "summary": "Null value",
                "value": null
            })
        );

        let switched_to_ext = ExampleSpec::component("SharedProject")
            .external_value("https://example.com/examples/project.json")
            .summary("External project");
        assert_eq!(
            serde_json::to_value(&switched_to_ext).unwrap(),
            json!({
                "summary": "External project",
                "externalValue": "https://example.com/examples/project.json"
            })
        );

        let switched_to_val = switched_to_ext.clone().value(json!({ "id": 1 }));
        assert_eq!(
            serde_json::to_value(&switched_to_val).unwrap(),
            json!({
                "summary": "External project",
                "value": { "id": 1 }
            })
        );

        // Components.examples populates `components` even when all other component maps are empty
        let components = Components::default();
        assert!(components.is_empty());
        let components = components.example("AcmeProject", inline_ex.clone());
        assert!(!components.is_empty());
        assert_eq!(
            serde_json::to_value(&components).unwrap(),
            json!({
                "examples": {
                    "AcmeProject": {
                        "summary": "Acme project",
                        "description": "A minimal valid project payload",
                        "value": { "name": "Acme" }
                    }
                }
            })
        );

        // RequestBodySpec description + singular example -> named examples mutual exclusivity
        let req_body =
            RequestBodySpec::json(json!({ "$ref": "#/components/schemas/CreateProject" }))
                .description("Project creation payload")
                .example(json!({ "name": "Singular" }));
        assert_eq!(
            serde_json::to_value(&req_body).unwrap(),
            json!({
                "description": "Project creation payload",
                "required": true,
                "content": {
                    "application/json": {
                        "schema": { "$ref": "#/components/schemas/CreateProject" },
                        "example": { "name": "Singular" }
                    }
                }
            })
        );

        let req_named = req_body
            .named_example("acme", inline_ex.clone())
            .examples([("shared", ExampleSpec::component("AcmeProject"))]);
        let req_named_val = serde_json::to_value(&req_named).unwrap();
        assert!(
            req_named_val["content"]["application/json"]
                .get("example")
                .is_none()
        );
        assert_eq!(
            req_named_val["content"]["application/json"]["examples"]["acme"]["value"],
            json!({ "name": "Acme" })
        );
        assert_eq!(
            req_named_val["content"]["application/json"]["examples"]["shared"],
            json!({ "$ref": "#/components/examples/AcmeProject" })
        );

        // ResponseSpec singular & named examples (and no-op on empty response)
        let empty_resp = ResponseSpec::empty("No Content").example(json!("ignored"));
        assert!(empty_resp.content.is_empty());

        let resp_named = ResponseSpec::json("Created", json!({ "type": "object" }))
            .example(json!({ "id": 1 }))
            .named_example(
                "default",
                ExampleSpec::new(json!({ "id": 42 })).summary("Created ID"),
            );
        let resp_val = serde_json::to_value(&resp_named).unwrap();
        assert!(
            resp_val["content"]["application/json"]
                .get("example")
                .is_none()
        );
        assert_eq!(
            resp_val["content"]["application/json"]["examples"]["default"],
            json!({ "summary": "Created ID", "value": { "id": 42 } })
        );

        // HeaderSpec named examples and mutual exclusivity
        let hdr = HeaderSpec::new(json!({ "type": "string" }))
            .description("Entity tag")
            .example(json!("\"v1\""))
            .named_example(
                "strong",
                ExampleSpec::new(json!("\"abc\"")).summary("Strong ETag"),
            )
            .examples([(
                "weak",
                ExampleSpec::new(json!("W/\"abc\"")).summary("Weak ETag"),
            )]);
        assert_eq!(
            serde_json::to_value(&hdr).unwrap(),
            json!({
                "description": "Entity tag",
                "schema": { "type": "string" },
                "examples": {
                    "strong": { "summary": "Strong ETag", "value": "\"abc\"" },
                    "weak": { "summary": "Weak ETag", "value": "W/\"abc\"" }
                }
            })
        );
    }

    #[test]
    fn serializes_specification_extensions_across_openapi_objects() {
        let contact = Contact::new()
            .name("API Team")
            .email("api@example.com")
            .extension("x-slack", json!("#api-support"))
            .extension("oncall", json!(true));
        let license = License::new("MIT")
            .identifier("MIT")
            .extension("x-spdx-verified", json!(true));
        let info = Info::new("Acme API", "2.0.0")
            .summary("Acme platform")
            .contact(contact)
            .license(license)
            .extension("x-logo", json!({ "url": "https://example.com/logo.png" }));
        let server = Server::new("https://{env}.example.com")
            .variable(
                "env",
                ServerVariable::new("prod").extension("x-tier", json!("primary")),
            )
            .extension("x-region-group", json!("global"));
        let tag = Tag::new("Orders")
            .description("Order management")
            .external_docs(
                ExternalDocumentation::new("https://docs.example.com/orders")
                    .description("Orders guide")
                    .extension("x-badge", json!("v2")),
            )
            .extension("x-displayName", json!("Order Operations"));
        let header = HeaderSpec::new(json!({ "type": "string" }))
            .required(true)
            .deprecated(false)
            .style(ParameterStyle::Simple)
            .explode(true)
            .extension("x-header-meta", json!("trace"));
        let link = LinkSpec::operation_id("orders.show")
            .parameter("order", json!("$response.body#/id"))
            .extension("x-link-kind", json!("self"));
        let resp = ResponseSpec::json("Created", json!({ "type": "object" }))
            .header("X-Trace", header)
            .link("GetOrder", link)
            .extension("x-cacheable", json!(false));
        let media = MediaTypeSpec::new(json!({ "type": "object" }))
            .encoding(
                "file",
                EncodingSpec::new()
                    .content_type("application/pdf")
                    .extension("x-enc", json!(1)),
            )
            .extension("x-media", json!("v1"));
        let req_body = RequestBodySpec::from_media("multipart/form-data", media)
            .extension("x-max-mb", json!(25));
        let param = ParameterSpec::query("q", json!({ "type": "string" }))
            .named_example(
                "ex",
                ExampleSpec::new(json!("hello")).extension("x-example-tag", json!("basic")),
            )
            .extension("x-param-group", json!("search"));
        let callback = CallbackSpec::post(
            "{$request.body#/url}",
            OperationSpec::new().response("200", ResponseSpec::empty("OK")),
        )
        .extension("x-cb-retry", json!(3));
        let op = OperationSpec::new()
            .operation_id("orders.store")
            .external_docs(ExternalDocumentation::new(
                "https://docs.example.com/create-order",
            ))
            .parameter(param)
            .request_body(req_body)
            .response("201", resp)
            .callback("onOrder", callback)
            .extension("x-codeSamples", json!([{ "lang": "Rust" }]));
        let path_item = PathItem::new()
            .summary("Orders collection")
            .post(op)
            .extension("x-path-owner", json!("commerce"));
        let oauth = SecuritySchemeSpec::OAuth2 {
            flows: Box::new(
                OAuthFlows::new()
                    .client_credentials(
                        OAuthFlow::client_credentials("https://auth.example.com/token")
                            .scope("orders:write", "Write orders")
                            .extension("x-pkce", json!(false)),
                    )
                    .extension("x-flows-v", json!(2)),
            ),
            description: Some("OAuth2".to_owned()),
            extensions: IndexMap::from([("x-provider".to_owned(), json!("okta"))]),
        };
        let components = Components::new()
            .security_scheme("OAuth2", oauth)
            .extension("x-components-owner", json!("platform"));

        let mut paths = IndexMap::new();
        paths.insert("/orders".to_owned(), path_item);
        let spec = OpenApiSpec {
            openapi: OPENAPI_VERSION.to_owned(),
            info,
            json_schema_dialect: Some(JSON_SCHEMA_DIALECT_2020_12.to_owned()),
            servers: vec![server],
            paths,
            webhooks: IndexMap::new(),
            components,
            security: Vec::new(),
            tags: vec![tag],
            external_docs: Some(
                ExternalDocumentation::new("https://docs.example.com")
                    .description("Full API guide"),
            ),
            extensions: IndexMap::new(),
        }
        .extension("x-api-id", json!("acme-public"))
        .extension("internal", json!(false));

        let val = spec.to_value().unwrap();
        assert_eq!(val["jsonSchemaDialect"], JSON_SCHEMA_DIALECT_2020_12);
        assert_eq!(val["externalDocs"]["url"], "https://docs.example.com");
        assert_eq!(val["externalDocs"]["description"], "Full API guide");
        assert_eq!(val["x-api-id"], "acme-public");
        assert_eq!(val["x-internal"], false);
        assert_eq!(val["info"]["x-logo"]["url"], "https://example.com/logo.png");
        assert_eq!(val["info"]["contact"]["x-slack"], "#api-support");
        assert_eq!(val["info"]["contact"]["x-oncall"], true);
        assert_eq!(val["info"]["license"]["x-spdx-verified"], true);
        assert_eq!(val["servers"][0]["x-region-group"], "global");
        assert_eq!(val["servers"][0]["variables"]["env"]["x-tier"], "primary");
        assert_eq!(val["tags"][0]["x-displayName"], "Order Operations");
        assert_eq!(
            val["tags"][0]["externalDocs"]["url"],
            "https://docs.example.com/orders"
        );
        assert_eq!(val["tags"][0]["externalDocs"]["x-badge"], "v2");
        assert_eq!(val["paths"]["/orders"]["x-path-owner"], "commerce");
        let post = &val["paths"]["/orders"]["post"];
        assert_eq!(
            post["externalDocs"]["url"],
            "https://docs.example.com/create-order"
        );
        assert_eq!(post["x-codeSamples"], json!([{ "lang": "Rust" }]));
        assert_eq!(post["parameters"][0]["x-param-group"], "search");
        assert_eq!(
            post["parameters"][0]["examples"]["ex"]["x-example-tag"],
            "basic"
        );
        assert_eq!(post["requestBody"]["x-max-mb"], 25);
        assert_eq!(
            post["requestBody"]["content"]["multipart/form-data"]["x-media"],
            "v1"
        );
        assert_eq!(
            post["requestBody"]["content"]["multipart/form-data"]["encoding"]["file"]["x-enc"],
            1
        );
        assert_eq!(post["responses"]["201"]["x-cacheable"], false);
        assert_eq!(
            post["responses"]["201"]["headers"]["X-Trace"]["x-header-meta"],
            "trace"
        );
        assert_eq!(
            post["responses"]["201"]["links"]["GetOrder"]["x-link-kind"],
            "self"
        );
        assert_eq!(post["callbacks"]["onOrder"]["x-cb-retry"], 3);
        assert_eq!(val["components"]["x-components-owner"], "platform");
        assert_eq!(
            val["components"]["securitySchemes"]["OAuth2"]["x-provider"],
            "okta"
        );
        assert_eq!(
            val["components"]["securitySchemes"]["OAuth2"]["flows"]["x-flows-v"],
            2
        );
        assert_eq!(
            val["components"]["securitySchemes"]["OAuth2"]["flows"]["clientCredentials"]["x-pkce"],
            false
        );
    }

    #[test]
    fn serializes_all_ten_components_references_links_headers_xml_and_discriminator() {
        // Every one of the 10 Components collections makes `is_empty()` false individually
        assert!(Components::new().is_empty());
        assert!(
            !Components::new()
                .schema("S", json!({"type": "string"}))
                .is_empty()
        );
        assert!(
            !Components::new()
                .response("R", ResponseSpec::empty("OK"))
                .is_empty()
        );
        assert!(
            !Components::new()
                .parameter("P", ParameterSpec::query("q", json!({})))
                .is_empty()
        );
        assert!(
            !Components::new()
                .example("E", ExampleSpec::new(json!(1)))
                .is_empty()
        );
        assert!(
            !Components::new()
                .request_body("B", RequestBodySpec::json(json!({})))
                .is_empty()
        );
        assert!(
            !Components::new()
                .header("H", HeaderSpec::new(json!({})))
                .is_empty()
        );
        assert!(
            !Components::new()
                .security_scheme("Sec", Reference::security_scheme("Other"))
                .is_empty()
        );
        assert!(
            !Components::new()
                .link("L", LinkSpec::operation_id("op"))
                .is_empty()
        );
        assert!(
            !Components::new()
                .callback("C", Reference::callback("Other"))
                .is_empty()
        );
        assert!(
            !Components::new()
                .path_item("PI", PathItem::component("Other"))
                .is_empty()
        );
        assert!(
            !Components::new()
                .extension("x-flag", json!(true))
                .is_empty()
        );

        // Reference object with OpenAPI 3.1.0 sibling `summary` and `description`
        let ref_resp = Reference::response("NotFound")
            .summary("Resource missing")
            .description("The requested record could not be located.");
        assert_eq!(
            serde_json::to_value(&ref_resp).unwrap(),
            json!({
                "$ref": "#/components/responses/NotFound",
                "summary": "Resource missing",
                "description": "The requested record could not be located."
            })
        );

        // LinkSpec mutual exclusivity (`operationId` vs `operationRef`) + server + requestBody
        assert!(LinkSpec::new().is_empty());
        let link = LinkSpec::operation_id("users.show")
            .with_operation_ref("#/paths/~1users~1{id}/get")
            .parameter("id", json!("$response.body#/user_id"))
            .request_body(json!("$response.body#/payload"))
            .description("Navigate to user")
            .server(Server::new("https://users.example.com"));
        assert!(!link.is_empty());
        assert_eq!(
            serde_json::to_value(&link).unwrap(),
            json!({
                "operationRef": "#/paths/~1users~1{id}/get",
                "parameters": { "id": "$response.body#/user_id" },
                "requestBody": "$response.body#/payload",
                "description": "Navigate to user",
                "server": { "url": "https://users.example.com" }
            })
        );
        let switched_link = link.with_operation_id("users.get");
        assert!(switched_link.operation_ref.is_none());
        assert_eq!(switched_link.operation_id.as_deref(), Some("users.get"));

        // HeaderSpec with `style`, `explode`, `content` vs `schema` mutual exclusivity, and `$ref` examples
        let styled_hdr = HeaderSpec::new(json!({ "type": "array", "items": { "type": "string" } }))
            .description("Structured header")
            .required(true)
            .deprecated(true)
            .style(ParameterStyle::Simple)
            .explode(true)
            .named_example(
                "shared",
                Reference::example("SharedHeader").summary("Shared"),
            );
        assert_eq!(
            serde_json::to_value(&styled_hdr).unwrap(),
            json!({
                "description": "Structured header",
                "required": true,
                "deprecated": true,
                "style": "simple",
                "explode": true,
                "schema": { "type": "array", "items": { "type": "string" } },
                "examples": {
                    "shared": {
                        "$ref": "#/components/examples/SharedHeader",
                        "summary": "Shared"
                    }
                }
            })
        );

        let content_hdr = HeaderSpec::with_content(
            "application/json",
            MediaTypeSpec::new(json!({ "type": "object" })),
        )
        .description("JSON-encoded header");
        assert_eq!(
            serde_json::to_value(&content_hdr).unwrap(),
            json!({
                "description": "JSON-encoded header",
                "content": {
                    "application/json": {
                        "schema": { "type": "object" }
                    }
                }
            })
        );
        let back_to_schema = content_hdr.schema(json!({ "type": "string" }));
        assert!(back_to_schema.content.is_empty());
        assert_eq!(back_to_schema.schema, Some(json!({ "type": "string" })));

        // XmlSpec and DiscriminatorSpec serialization
        assert!(XmlSpec::new().is_empty());
        let xml = XmlSpec::new()
            .name("item")
            .namespace("https://example.com/ns")
            .prefix("ex")
            .attribute(false)
            .wrapped(true)
            .extension("x-xml-version", json!("1.0"));
        assert!(!xml.is_empty());
        assert_eq!(
            serde_json::to_value(&xml).unwrap(),
            json!({
                "name": "item",
                "namespace": "https://example.com/ns",
                "prefix": "ex",
                "attribute": false,
                "wrapped": true,
                "x-xml-version": "1.0"
            })
        );

        let disc = DiscriminatorSpec::new("kind")
            .mapping("cat", "#/components/schemas/Cat")
            .mappings([("dog", "#/components/schemas/Dog")])
            .extension("x-default", json!("cat"));
        assert_eq!(
            serde_json::to_value(&disc).unwrap(),
            json!({
                "propertyName": "kind",
                "mapping": {
                    "cat": "#/components/schemas/Cat",
                    "dog": "#/components/schemas/Dog"
                },
                "x-default": "cat"
            })
        );

        // Full 10-collection Components object
        let components = Components::new()
            .schema("User", json!({ "type": "object" }))
            .response("NotFound", ResponseSpec::empty("Not Found"))
            .parameter(
                "Page",
                ParameterSpec::query("page", json!({ "type": "integer" })),
            )
            .example("SampleUser", ExampleSpec::new(json!({ "id": 1 })))
            .request_body(
                "CreateUser",
                RequestBodySpec::json(json!({ "type": "object" })),
            )
            .header("RateLimit", HeaderSpec::new(json!({ "type": "integer" })))
            .security_scheme(
                "Bearer",
                SecuritySchemeSpec::Http {
                    scheme: "bearer".to_owned(),
                    bearer_format: Some("JWT".to_owned()),
                    description: None,
                    extensions: IndexMap::new(),
                },
            )
            .link("GetUser", LinkSpec::operation_id("users.show"))
            .callback(
                "OnUser",
                CallbackSpec::post(
                    "{$request.body#/url}",
                    OperationSpec::new().response("200", ResponseSpec::empty("OK")),
                ),
            )
            .path_item("UserHook", PathItem::new().summary("User hook"));

        let comp_val = serde_json::to_value(&components).unwrap();
        for key in [
            "schemas",
            "responses",
            "parameters",
            "examples",
            "requestBodies",
            "headers",
            "securitySchemes",
            "links",
            "callbacks",
            "pathItems",
        ] {
            assert!(
                comp_val.get(key).is_some(),
                "missing components.{key} in {comp_val}"
            );
        }
    }

    #[test]
    fn enforces_license_identifier_and_url_mutual_exclusivity() {
        let bare = License::new("Proprietary");
        assert_eq!(bare.spdx_identifier(), None);
        assert_eq!(bare.license_url(), None);
        assert_eq!(
            serde_json::to_value(&bare).unwrap(),
            json!({ "name": "Proprietary" })
        );

        let by_id =
            License::with_identifier("Apache 2.0", "Apache-2.0").extension("x-osi", json!(true));
        assert_eq!(by_id.spdx_identifier(), Some("Apache-2.0"));
        assert_eq!(by_id.license_url(), None);
        assert_eq!(
            serde_json::to_value(&by_id).unwrap(),
            json!({
                "name": "Apache 2.0",
                "identifier": "Apache-2.0",
                "x-osi": true
            })
        );

        // Chaining `.url(...)` after `.identifier(...)` clears `identifier`
        let switched_to_url = by_id.url("https://www.apache.org/licenses/LICENSE-2.0.html");
        assert_eq!(switched_to_url.spdx_identifier(), None);
        assert_eq!(
            switched_to_url.license_url(),
            Some("https://www.apache.org/licenses/LICENSE-2.0.html")
        );
        let url_json = serde_json::to_value(&switched_to_url).unwrap();
        assert!(url_json.get("identifier").is_none());
        assert_eq!(
            url_json,
            json!({
                "name": "Apache 2.0",
                "url": "https://www.apache.org/licenses/LICENSE-2.0.html",
                "x-osi": true
            })
        );

        // Chaining `.identifier(...)` after `.url(...)` clears `url`
        let switched_to_id =
            License::with_url("MIT", "https://opensource.org/licenses/MIT").identifier("MIT");
        assert_eq!(switched_to_id.spdx_identifier(), Some("MIT"));
        assert_eq!(switched_to_id.license_url(), None);
        let id_json = serde_json::to_value(&switched_to_id).unwrap();
        assert!(id_json.get("url").is_none());
        assert_eq!(
            id_json,
            json!({
                "name": "MIT",
                "identifier": "MIT"
            })
        );
    }
}
