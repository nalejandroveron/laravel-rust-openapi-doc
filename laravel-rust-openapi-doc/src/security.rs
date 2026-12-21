//! Security schemes, security requirements, and middleware/guard mapping helpers.

use std::any::{Any, type_name};

use indexmap::IndexMap;
use laravel::auth::{AuthenticateVia, RequestGuard};
use serde_json::Value;

use crate::spec::{ApiKeyLocation, RefOr, SecuritySchemeSpec};
pub use crate::spec::{OAuthFlow, OAuthFlows};

/// Builder for an OpenAPI 3.1.0 security scheme.
#[derive(Debug, Clone, PartialEq)]
pub struct SecurityScheme {
    spec: SecuritySchemeSpec,
}

impl SecurityScheme {
    /// Generic HTTP authentication scheme as defined in RFC 7235 / IANA HTTP Authentication
    /// Scheme Registry (e.g. `"bearer"`, `"basic"`, `"digest"`, `"dpop"`, `"negotiate"`).
    ///
    /// ```
    /// use laravel_rust_openapi_doc::SecurityScheme;
    ///
    /// let digest = SecurityScheme::http("digest", "HTTP Digest authentication");
    /// let dpop = SecurityScheme::http("dpop", "DPoP access token").bearer_format("JWT");
    /// # let _ = (digest, dpop);
    /// ```
    pub fn http(scheme: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            spec: SecuritySchemeSpec::Http {
                scheme: scheme.into(),
                bearer_format: None,
                description: non_empty(description.into()),
                extensions: IndexMap::new(),
            },
        }
    }

    /// HTTP Bearer authentication (`Authorization: Bearer <token>`).
    pub fn bearer(description: impl Into<String>) -> Self {
        Self::http("bearer", description)
    }

    /// HTTP Bearer authentication with an explicit `bearerFormat` (e.g. `"JWT"`).
    pub fn bearer_jwt(description: impl Into<String>) -> Self {
        Self::bearer(description).bearer_format("JWT")
    }

    /// Set the `bearerFormat` hint on an HTTP authentication scheme.
    pub fn bearer_format(mut self, format: impl Into<String>) -> Self {
        if let SecuritySchemeSpec::Http { bearer_format, .. } = &mut self.spec {
            *bearer_format = Some(format.into());
        }
        self
    }

    /// HTTP Basic authentication (`Authorization: Basic <credentials>`).
    pub fn basic(description: impl Into<String>) -> Self {
        Self::http("basic", description)
    }

    /// API key sent in a request header (e.g. `x-api-key`, `x-client-id`).
    pub fn api_key_header(header_name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            spec: SecuritySchemeSpec::ApiKey {
                name: header_name.into(),
                location: ApiKeyLocation::Header,
                description: non_empty(description.into()),
                extensions: IndexMap::new(),
            },
        }
    }

    /// API key sent as a query string parameter.
    pub fn api_key_query(param_name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            spec: SecuritySchemeSpec::ApiKey {
                name: param_name.into(),
                location: ApiKeyLocation::Query,
                description: non_empty(description.into()),
                extensions: IndexMap::new(),
            },
        }
    }

    /// API key / session token sent in a cookie.
    pub fn api_key_cookie(cookie_name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            spec: SecuritySchemeSpec::ApiKey {
                name: cookie_name.into(),
                location: ApiKeyLocation::Cookie,
                description: non_empty(description.into()),
                extensions: IndexMap::new(),
            },
        }
    }

    /// OAuth 2.0 security scheme with one or more configured [`OAuthFlows`].
    ///
    /// Pair with [`SecurityRequirement::scoped`] or [`SecurityRequirement::and_scoped`] to declare
    /// required OAuth 2.0 scopes on operations.
    ///
    /// ```
    /// use laravel_rust_openapi_doc::{OAuthFlow, OAuthFlows, SecurityScheme};
    ///
    /// let oauth = SecurityScheme::oauth2(
    ///     OAuthFlows::new().authorization_code(
    ///         OAuthFlow::authorization_code(
    ///             "https://auth.example.com/oauth/authorize",
    ///             "https://auth.example.com/oauth/token",
    ///         )
    ///         .refresh_url("https://auth.example.com/oauth/refresh")
    ///         .scope("read:users", "Read user profiles"),
    ///     ),
    ///     "OAuth 2.0 authentication",
    /// );
    /// # let _ = oauth;
    /// ```
    pub fn oauth2(flows: OAuthFlows, description: impl Into<String>) -> Self {
        Self {
            spec: SecuritySchemeSpec::OAuth2 {
                flows: Box::new(flows),
                description: non_empty(description.into()),
                extensions: IndexMap::new(),
            },
        }
    }

    /// OpenID Connect discovery URL.
    pub fn open_id_connect(url: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            spec: SecuritySchemeSpec::OpenIdConnect {
                open_id_connect_url: url.into(),
                description: non_empty(description.into()),
                extensions: IndexMap::new(),
            },
        }
    }

    /// Mutual TLS (`mutualTLS`) client-certificate authentication (OpenAPI 3.1.0).
    ///
    /// ```
    /// use laravel_rust_openapi_doc::SecurityScheme;
    ///
    /// let mtls = SecurityScheme::mutual_tls("Client TLS certificate");
    /// # let _ = mtls;
    /// ```
    pub fn mutual_tls(description: impl Into<String>) -> Self {
        Self {
            spec: SecuritySchemeSpec::MutualTls {
                description: non_empty(description.into()),
                extensions: IndexMap::new(),
            },
        }
    }

    /// Attach a specification extension (`x-*` field) to this security scheme.
    pub fn extension(mut self, key: impl Into<String>, value: Value) -> Self {
        self.spec = self.spec.extension(key, value);
        self
    }

    /// Attach multiple specification extensions (`x-*` fields) to this security scheme.
    pub fn extensions<I, K>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        self.spec = self.spec.extensions(extensions);
        self
    }

    /// Convert into the underlying [`SecuritySchemeSpec`].
    pub fn into_spec(self) -> SecuritySchemeSpec {
        self.spec
    }
}

impl From<SecurityScheme> for SecuritySchemeSpec {
    fn from(scheme: SecurityScheme) -> Self {
        scheme.into_spec()
    }
}

impl From<SecurityScheme> for RefOr<SecuritySchemeSpec> {
    fn from(scheme: SecurityScheme) -> Self {
        Self::Item(scheme.into_spec())
    }
}

fn non_empty(s: String) -> Option<String> {
    if s.trim().is_empty() { None } else { Some(s) }
}

/// A single OpenAPI security requirement object.
///
/// Multiple schemes within a single [`SecurityRequirement`] have **AND** semantics (all schemes
/// must be satisfied together — for example a Bearer token AND an `x-api-key` header).
/// Multiple [`SecurityRequirement`] entries on an operation have **OR** semantics.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SecurityRequirement {
    schemes: IndexMap<String, Vec<String>>,
}

impl SecurityRequirement {
    /// Require a single named security scheme with no scopes.
    pub fn scheme(name: impl Into<String>) -> Self {
        let mut schemes = IndexMap::new();
        schemes.insert(name.into(), Vec::new());
        Self { schemes }
    }

    /// Allow anonymous / unauthenticated requests (`{}` in OpenAPI `security`).
    ///
    /// Combine with another requirement (OR semantics) to represent optional authentication:
    /// `[{ "BearerAuth": [] }, {}]`.
    pub fn anonymous() -> Self {
        Self {
            schemes: IndexMap::new(),
        }
    }

    /// Whether this requirement is the empty/anonymous `{}` security requirement.
    pub fn is_empty(&self) -> bool {
        self.schemes.is_empty()
    }

    /// Require all named security schemes together (AND semantics).
    pub fn all<I, S>(names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut schemes = IndexMap::new();
        for name in names {
            schemes.insert(name.into(), Vec::new());
        }
        Self { schemes }
    }

    /// Require a single scheme with explicit OAuth2/OIDC scopes.
    pub fn scoped<I, S>(name: impl Into<String>, scopes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut schemes = IndexMap::new();
        schemes.insert(name.into(), scopes.into_iter().map(Into::into).collect());
        Self { schemes }
    }

    /// Add another required scheme (AND) to this security requirement.
    pub fn and(mut self, name: impl Into<String>) -> Self {
        self.schemes.insert(name.into(), Vec::new());
        self
    }

    /// Add another required scheme with scopes (AND) to this security requirement.
    pub fn and_scoped<I, S>(mut self, name: impl Into<String>, scopes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.schemes
            .insert(name.into(), scopes.into_iter().map(Into::into).collect());
        self
    }

    /// Parse a compact requirement string like `"BearerAuth"` or `"BearerAuth+ApiKey"`.
    pub fn parse(spec: &str) -> Self {
        let mut schemes = IndexMap::new();
        for part in spec.split('+') {
            let trimmed = part.trim();
            if !trimmed.is_empty() {
                schemes.insert(trimmed.to_owned(), Vec::new());
            }
        }
        Self { schemes }
    }

    /// Convert into the OpenAPI JSON map representation.
    pub fn into_map(self) -> IndexMap<String, Vec<String>> {
        self.schemes
    }
}

impl From<&str> for SecurityRequirement {
    fn from(value: &str) -> Self {
        Self::parse(value)
    }
}

impl From<String> for SecurityRequirement {
    fn from(value: String) -> Self {
        Self::parse(&value)
    }
}

/// A middleware-to-security mapping rule configured on [`OpenApiConfig`](crate::OpenApiConfig).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MiddlewareSecurityRule {
    /// Rust type name (or suffix/substring) of the middleware to match in `RouteInfo::middleware`.
    pub middleware_pattern: String,
    /// Security requirements attached when this middleware is present on a route.
    pub requirements: Vec<SecurityRequirement>,
    /// Whether to also attach a `401 Unauthorized` response if not already declared.
    pub adds_unauthorized_response: bool,
}

impl MiddlewareSecurityRule {
    /// Check whether a middleware or guard type name matches this rule on Rust identifier
    /// boundaries (preventing e.g. `Authenticate` from matching `AuthenticateVia<...>` or
    /// `ApiTokens` from matching `ApiTokensV2`).
    pub fn matches(&self, middleware_name: &str) -> bool {
        let pattern = self.middleware_pattern.as_str();
        if pattern.is_empty() {
            return false;
        }
        if middleware_name == pattern {
            return true;
        }
        middleware_name.match_indices(pattern).any(|(start, _)| {
            let end = start + pattern.len();
            let left_ok = middleware_name[..start]
                .chars()
                .next_back()
                .is_none_or(|c| !is_ident_char(c));
            let right_ok = middleware_name[end..]
                .chars()
                .next()
                .is_none_or(|c| !is_ident_char(c));
            left_ok && right_ok
        })
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Parsed runtime configuration of a Laravel [`AuthenticateVia`] middleware chain, capturing
/// the primary guard, any `.or::<G2>()` fallback guards, `.or_session()`, and `.optional()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthGuardChain {
    /// Rust `type_name::<AuthenticateVia<G>>()` used to reconcile against `RouteInfo::middleware`
    /// and `.without_middleware::<AuthenticateVia<G>>()`.
    pub middleware_name: String,
    /// Primary guard type name followed by `.or::<G2>()` fallback guard type names, in order.
    pub guards: Vec<String>,
    /// Whether `.or_session()` was chained on the middleware.
    pub session: bool,
    /// Whether `.optional()` was chained on the middleware.
    pub optional: bool,
}

/// Function pointer that attempts to downcast a middleware value to `AuthenticateVia<G>` and
/// parse its guard chain metadata.
pub(crate) type GuardInspector = fn(&dyn Any) -> Option<AuthGuardChain>;

/// Build an [`AuthGuardChain`] directly from an [`AuthenticateVia`] instance by inspecting its
/// `Debug` representation.
pub(crate) fn inspect_authenticate_via_ref<G: RequestGuard>(
    auth: &AuthenticateVia<G>,
) -> Option<AuthGuardChain> {
    parse_authenticate_via_debug(type_name::<AuthenticateVia<G>>(), &format!("{auth:?}"))
}

/// [`GuardInspector`] implementation for a concrete [`RequestGuard`] type `G`.
pub(crate) fn inspect_authenticate_via_any<G: RequestGuard>(
    middleware: &dyn Any,
) -> Option<AuthGuardChain> {
    let auth = middleware.downcast_ref::<AuthenticateVia<G>>()?;
    inspect_authenticate_via_ref(auth)
}

/// Parse `AuthenticateVia`'s `Debug` output:
/// `AuthenticateVia { guards: ["a::G1", "a::G2"], session: true, optional: false }`.
pub(crate) fn parse_authenticate_via_debug(
    middleware_name: &str,
    debug: &str,
) -> Option<AuthGuardChain> {
    let body = debug
        .trim()
        .strip_prefix("AuthenticateVia")?
        .trim()
        .strip_prefix('{')?
        .strip_suffix('}')?
        .trim();

    let guards_pos = body.find("guards:")?;
    let after_guards = body[guards_pos + "guards:".len()..].trim_start();
    if !after_guards.starts_with('[') {
        return None;
    }

    let mut in_string = false;
    let mut escaped = false;
    let mut end_bracket = None;
    for (idx, ch) in after_guards.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else {
            match ch {
                '"' => in_string = true,
                ']' => {
                    end_bracket = Some(idx);
                    break;
                }
                _ => {}
            }
        }
    }

    let end_idx = end_bracket?;
    let guards: Vec<String> = serde_json::from_str(&after_guards[..=end_idx]).ok()?;
    let tail = &after_guards[end_idx + 1..];

    let session = parse_debug_bool_field(tail, "session:")?;
    let optional = parse_debug_bool_field(tail, "optional:")?;

    Some(AuthGuardChain {
        middleware_name: middleware_name.to_owned(),
        guards,
        session,
        optional,
    })
}

fn parse_debug_bool_field(input: &str, key: &str) -> Option<bool> {
    let pos = input.find(key)?;
    let value = input[pos + key.len()..].trim_start();
    if value.starts_with("true") {
        Some(true)
    } else if value.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn middleware_rule_matches_on_identifier_boundaries() {
        let auth_rule = MiddlewareSecurityRule {
            middleware_pattern: "laravel_http::auth::middleware::Authenticate".to_owned(),
            requirements: vec![SecurityRequirement::scheme("SessionCookie")],
            adds_unauthorized_response: true,
        };
        assert!(auth_rule.matches("laravel_http::auth::middleware::Authenticate"));
        assert!(
            !auth_rule
                .matches("laravel_http::auth::middleware::AuthenticateVia<my_app::ApiTokens>")
        );
        assert!(!auth_rule.matches("laravel_http::auth::middleware::RedirectIfAuthenticated"));

        let guard_rule = MiddlewareSecurityRule {
            middleware_pattern: "my_app::ApiTokens".to_owned(),
            requirements: vec![SecurityRequirement::scheme("BearerAuth")],
            adds_unauthorized_response: true,
        };
        assert!(guard_rule.matches("my_app::ApiTokens"));
        assert!(
            guard_rule
                .matches("laravel_http::auth::middleware::AuthenticateVia<my_app::ApiTokens>")
        );
        assert!(
            !guard_rule
                .matches("laravel_http::auth::middleware::AuthenticateVia<my_app::ApiTokensV2>")
        );
    }

    #[test]
    fn parses_authenticate_via_debug_output() {
        let parsed = parse_authenticate_via_debug(
            "laravel_http::auth::middleware::AuthenticateVia<my_app::ApiTokens>",
            r#"AuthenticateVia { guards: ["my_app::ApiTokens", "my_app::DeviceTokens<my_app::User>"], session: true, optional: true }"#,
        )
        .expect("should parse AuthenticateVia debug");

        assert_eq!(
            parsed.guards,
            vec![
                "my_app::ApiTokens".to_owned(),
                "my_app::DeviceTokens<my_app::User>".to_owned(),
            ]
        );
        assert!(parsed.session);
        assert!(parsed.optional);
    }

    #[test]
    fn serializes_generic_http_security_schemes() {
        let digest = serde_json::to_value(
            SecurityScheme::http("digest", "HTTP Digest authentication").into_spec(),
        )
        .unwrap();
        assert_eq!(
            digest,
            serde_json::json!({
                "type": "http",
                "scheme": "digest",
                "description": "HTTP Digest authentication"
            })
        );

        let dpop = serde_json::to_value(
            SecurityScheme::http("dpop", "   ")
                .bearer_format("JWT")
                .into_spec(),
        )
        .unwrap();
        assert_eq!(
            dpop,
            serde_json::json!({
                "type": "http",
                "scheme": "dpop",
                "bearerFormat": "JWT"
            })
        );

        let bearer_jwt =
            serde_json::to_value(SecurityScheme::bearer_jwt("JWT access token").into_spec())
                .unwrap();
        assert_eq!(
            bearer_jwt,
            serde_json::json!({
                "type": "http",
                "scheme": "bearer",
                "bearerFormat": "JWT",
                "description": "JWT access token"
            })
        );

        let basic =
            serde_json::to_value(SecurityScheme::basic("Basic credentials").into_spec()).unwrap();
        assert_eq!(
            basic,
            serde_json::json!({
                "type": "http",
                "scheme": "basic",
                "description": "Basic credentials"
            })
        );
    }

    #[test]
    fn serializes_mutual_tls_security_scheme() {
        let with_desc =
            serde_json::to_value(SecurityScheme::mutual_tls("Client TLS certificate").into_spec())
                .unwrap();
        assert_eq!(
            with_desc,
            serde_json::json!({
                "type": "mutualTLS",
                "description": "Client TLS certificate"
            })
        );

        let without_desc =
            serde_json::to_value(SecurityScheme::mutual_tls("").into_spec()).unwrap();
        assert_eq!(
            without_desc,
            serde_json::json!({
                "type": "mutualTLS"
            })
        );
    }

    #[test]
    fn serializes_oauth2_security_scheme_with_all_flows() {
        assert!(OAuthFlows::new().is_empty());

        let flows = OAuthFlows::new()
            .implicit(
                OAuthFlow::implicit("https://auth.example.com/oauth/authorize")
                    .scope("read:pets", "Read pet records"),
            )
            .password(
                OAuthFlow::password("https://auth.example.com/oauth/token")
                    .refresh_url("https://auth.example.com/oauth/refresh"),
            )
            .client_credentials(
                OAuthFlow::client_credentials("https://auth.example.com/oauth/token").scopes([
                    ("metrics:read", "Read metrics"),
                    ("metrics:write", "Write metrics"),
                ]),
            )
            .authorization_code(
                OAuthFlow::authorization_code(
                    "https://auth.example.com/oauth/authorize",
                    "https://auth.example.com/oauth/token",
                )
                .refresh_url("https://auth.example.com/oauth/refresh")
                .scope("read:users", "Read users")
                .scope("write:users", "Write users"),
            );
        assert!(!flows.is_empty());

        let json = serde_json::to_value(
            SecurityScheme::oauth2(flows, "OAuth 2.0 authentication").into_spec(),
        )
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "type": "oauth2",
                "description": "OAuth 2.0 authentication",
                "flows": {
                    "implicit": {
                        "authorizationUrl": "https://auth.example.com/oauth/authorize",
                        "scopes": {
                            "read:pets": "Read pet records"
                        }
                    },
                    "password": {
                        "tokenUrl": "https://auth.example.com/oauth/token",
                        "refreshUrl": "https://auth.example.com/oauth/refresh",
                        "scopes": {}
                    },
                    "clientCredentials": {
                        "tokenUrl": "https://auth.example.com/oauth/token",
                        "scopes": {
                            "metrics:read": "Read metrics",
                            "metrics:write": "Write metrics"
                        }
                    },
                    "authorizationCode": {
                        "authorizationUrl": "https://auth.example.com/oauth/authorize",
                        "tokenUrl": "https://auth.example.com/oauth/token",
                        "refreshUrl": "https://auth.example.com/oauth/refresh",
                        "scopes": {
                            "read:users": "Read users",
                            "write:users": "Write users"
                        }
                    }
                }
            })
        );
    }
}
