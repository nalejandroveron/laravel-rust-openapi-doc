//! Localization support powered by `laravel-rust` 0.5's [`laravel::lang`] translation system.
//!
//! Includes:
//! - [`LocalizeMiddleware`]: negotiates `Accept-Language` via `Request::preferred_locale()`, calls
//!   `laravel::lang::set_locale`, and sets `Content-Language` + `Vary: Accept-Language` headers.
//! - [`localize_spec`]: translates human-readable fields of an [`OpenApiSpec`] using
//!   `laravel::lang::get!`.
//! - [`collect_translatable_strings`] and [`publish_openapi_translations`]: extract all
//!   translatable OpenAPI strings and merge missing keys into `lang/<locale>.json` (backing
//!   `laravel openapi:lang-publish <locale>`).

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use laravel::config::app::App as AppConfig;
use laravel::http::{Middleware, Next, Request, Response, StatusCode, header};
use serde::Serialize as _;
use serde_json::ser::PrettyFormatter;
use serde_json::{Map, Serializer, Value};

use crate::config::OpenApiConfig;
use crate::errors::PROBLEM_JSON_MEDIA_TYPE;
use crate::spec::{
    CallbackSpec, ExampleSpec, ExternalDocumentation, HeaderSpec, LinkSpec, MediaTypeSpec,
    OAuthFlow, OpenApiSpec, OperationSpec, ParameterSpec, PathItem, RefOr, RequestBodySpec,
    ResponseSpec, SecuritySchemeSpec, Server,
};

/// Middleware that negotiates the request's preferred language from `Accept-Language` using
/// [`Request::preferred_locale`], activates it with [`laravel::lang::set_locale`], and attaches
/// `Content-Language` and `Vary: Accept-Language` headers to the response.
///
/// Attach directly via `.middleware(LocalizeMiddleware)` or via the fluent `.localized()` helper
/// on `.openapi()` route groups and routes. Routes carrying `LocalizeMiddleware` automatically
/// document an `Accept-Language` request header parameter and `Content-Language` response header
/// in the generated OpenAPI specification.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalizeMiddleware;

impl Middleware for LocalizeMiddleware {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let locale = request.preferred_locale();
        laravel::lang::set_locale(&locale);
        let mut response = next.run(request).await;
        if !response.headers().contains_key(header::CONTENT_LANGUAGE) {
            response = response.with_header(header::CONTENT_LANGUAGE, to_bcp47_locale(&locale));
        }
        append_vary_header(&mut response, "Accept-Language");
        Ok(response)
    }
}

/// Normalize a locale identifier for case- and separator-insensitive comparison (e.g. `"pt-BR"`
/// and `"pt_br"` both become `"pt_br"`), matching `laravel-rust`'s `lang::normalize`.
pub fn normalize_locale(locale: &str) -> String {
    locale.trim().replace('-', "_").to_ascii_lowercase()
}

/// Convert a Laravel locale code (such as `"pt_BR"` or `"es"`) to a BCP 47 language tag (such as
/// `"pt-BR"` or `"es"`) suitable for `Content-Language`, `Accept-Language`, and HTML `<html lang>`.
pub fn to_bcp47_locale(locale: &str) -> String {
    locale.trim().replace('_', "-")
}

/// Returns `true` when code is running inside an active `laravel::context::Context`.
#[inline]
pub(crate) fn has_laravel_context() -> bool {
    laravel::context::Context::current().is_some()
}

/// Translate `text` using `laravel::lang::get!` when running inside an active Laravel context, or
/// return `text` unchanged outside an application context.
pub fn translate_text(text: &str) -> String {
    if text.is_empty() || !has_laravel_context() {
        return text.to_owned();
    }
    laravel::lang::get!(text)
}

/// Return the current Laravel locale when inside an active context, or `None` outside one.
pub(crate) fn current_locale() -> Option<String> {
    has_laravel_context().then(laravel::lang::locale)
}

/// Whether runtime localization (for [`ProblemJsonMiddleware`](crate::ProblemJsonMiddleware)) is
/// active for the current response.
pub(crate) fn should_localize_runtime(response: &Response) -> bool {
    if !has_laravel_context() {
        return false;
    }
    if response.headers().contains_key(header::CONTENT_LANGUAGE) {
        return true;
    }
    laravel::config()
        .get::<OpenApiConfig>()
        .is_none_or(|cfg| cfg.localize)
}

/// Append `header_name` to a response's `Vary` header without duplicating an existing entry.
pub(crate) fn append_vary_header(response: &mut Response, header_name: &str) {
    let existing = response
        .headers()
        .get_all(header::VARY)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(','))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();

    if existing
        .iter()
        .any(|val| val == "*" || val.eq_ignore_ascii_case(header_name))
    {
        return;
    }

    let combined = if existing.is_empty() {
        header_name.to_owned()
    } else {
        let mut all = existing;
        all.push(header_name.to_owned());
        all.join(", ")
    };

    if let Ok(value) = header::HeaderValue::from_str(&combined) {
        response.headers_mut().insert(header::VARY, value);
    }
}

/// Extract a locale code from a `lang` directory filename such as `"es.json"` -> `Some("es")`.
pub(crate) fn locale_of_file(file: &str) -> Option<&str> {
    file.strip_suffix(".json")
        .filter(|name| !name.is_empty() && !file.starts_with('.') && !file.contains('/'))
}

/// Discover the application's supported locales from `app.locale` (`APP_LOCALE`) and any
/// `<locale>.json` files inside `app.base_path/lang`.
///
/// The default locale (`APP_LOCALE`) is placed first, followed by discovered translation files in
/// alphabetical order (deduplicated by [`normalize_locale`]).
pub fn discover_supported_locales(app: &AppConfig) -> Vec<String> {
    let mut locales = Vec::new();
    let mut seen = BTreeSet::new();

    if !app.locale.trim().is_empty() {
        let norm = normalize_locale(&app.locale);
        seen.insert(norm);
        locales.push(app.locale.clone());
    }

    let lang_dir = app.base_path.join("lang");
    let mut extra = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&lang_dir) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str()
                && let Some(locale) = locale_of_file(name)
            {
                let norm = normalize_locale(locale);
                if seen.insert(norm) {
                    extra.push(locale.to_owned());
                }
            }
        }
    }
    extra.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    locales.extend(extra);
    locales
}

/// Resolve the effective supported locales (in BCP 47 form) and default locale for OpenAPI
/// `Accept-Language` / `Content-Language` parameter generation.
pub(crate) fn effective_bcp47_locales(config: &OpenApiConfig) -> (Option<String>, Vec<String>) {
    let raw: Vec<String> = if !config.supported_locales.is_empty() {
        config.supported_locales.clone()
    } else if !config.discovered_locales.is_empty() {
        config.discovered_locales.clone()
    } else if has_laravel_context() {
        discover_supported_locales(&laravel::config().app)
    } else {
        Vec::new()
    };

    let mut bcp47 = Vec::with_capacity(raw.len());
    let mut seen = BTreeSet::new();
    for locale in raw {
        let tag = to_bcp47_locale(&locale);
        if !tag.is_empty() && seen.insert(normalize_locale(&tag)) {
            bcp47.push(tag);
        }
    }

    let default = bcp47.first().cloned();
    (default, bcp47)
}

/// Translate all human-readable strings in `spec` into the active `laravel::lang::locale()`.
///
/// Leaves machine-readable identifiers (`operationId`, schema names, property keys, `$ref`,
/// parameter names, `enum` values, `type` codes in RFC 9457 examples, etc.) untouched. When called
/// outside a Laravel application context, `spec` is returned unchanged.
pub fn localize_spec(spec: &mut OpenApiSpec) {
    if !has_laravel_context() {
        return;
    }
    visit_spec_texts(spec, VisitMode::Translate, &mut |text| {
        let translated = translate_text(text);
        if translated != *text {
            *text = translated;
        }
    });
}

/// Collect every translatable English string from `spec` in deterministic sorted order.
///
/// Uses the exact same traversal as [`localize_spec`], plus HTTP status titles for any `4xx`/`5xx`
/// error responses in the spec (for [`ProblemJsonMiddleware`](crate::ProblemJsonMiddleware)).
pub fn collect_translatable_strings(spec: &OpenApiSpec) -> BTreeSet<String> {
    let mut clone = spec.clone();
    let mut texts = BTreeSet::new();
    visit_spec_texts(&mut clone, VisitMode::Collect, &mut |text| {
        if !text.trim().is_empty() {
            texts.insert(text.clone());
        }
    });
    collect_error_status_titles(spec, &mut texts);
    texts
}

fn collect_error_status_titles(spec: &OpenApiSpec, out: &mut BTreeSet<String>) {
    let mut collect_from_item = |item: &PathItem| {
        for op in path_item_operations(item) {
            for status in op.responses.keys() {
                if let Ok(code) = status.parse::<u16>()
                    && (400..600).contains(&code)
                    && let Some(reason) = StatusCode::from_u16(code)
                        .ok()
                        .and_then(|s| s.canonical_reason())
                {
                    out.insert(reason.to_owned());
                }
            }
        }
    };

    for item in spec.paths.values() {
        collect_from_item(item);
    }
    for item in spec.webhooks.values() {
        collect_from_item(item);
    }
    for item in spec.components.path_items.values() {
        collect_from_item(item);
    }
}

fn path_item_operations(item: &PathItem) -> impl Iterator<Item = &OperationSpec> {
    [
        item.get.as_ref(),
        item.post.as_ref(),
        item.put.as_ref(),
        item.patch.as_ref(),
        item.delete.as_ref(),
        item.options.as_ref(),
        item.head.as_ref(),
        item.trace.as_ref(),
    ]
    .into_iter()
    .flatten()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VisitMode {
    Translate,
    Collect,
}

fn visit_spec_texts(spec: &mut OpenApiSpec, mode: VisitMode, visit: &mut impl FnMut(&mut String)) {
    visit(&mut spec.info.title);
    visit_opt(&mut spec.info.summary, visit);
    visit_opt(&mut spec.info.description, visit);
    if let Some(ext) = &mut spec.external_docs {
        visit_external_docs(ext, visit);
    }
    for server in &mut spec.servers {
        visit_server(server, visit);
    }
    for tag in &mut spec.tags {
        visit_opt(&mut tag.description, visit);
        if let Some(ext) = &mut tag.external_docs {
            visit_external_docs(ext, visit);
        }
    }
    for path_item in spec.paths.values_mut() {
        visit_path_item(path_item, mode, visit);
    }
    for webhook in spec.webhooks.values_mut() {
        visit_path_item(webhook, mode, visit);
    }

    // Components
    for schema in spec.components.schemas.values_mut() {
        visit_schema(schema, mode, visit);
    }
    for response in spec.components.responses.values_mut() {
        visit_ref_or(response, visit, |item, v| visit_response(item, mode, v));
    }
    for parameter in spec.components.parameters.values_mut() {
        visit_ref_or(parameter, visit, |item, v| visit_parameter(item, mode, v));
    }
    for example in spec.components.examples.values_mut() {
        visit_ref_or(example, visit, |item, v| visit_example(item, false, v));
    }
    for body in spec.components.request_bodies.values_mut() {
        visit_ref_or(body, visit, |item, v| visit_request_body(item, mode, v));
    }
    for header in spec.components.headers.values_mut() {
        visit_ref_or(header, visit, |item, v| visit_header(item, mode, v));
    }
    for scheme in spec.components.security_schemes.values_mut() {
        visit_ref_or(scheme, visit, visit_security_scheme);
    }
    for link in spec.components.links.values_mut() {
        visit_ref_or(link, visit, visit_link);
    }
    for callback in spec.components.callbacks.values_mut() {
        visit_ref_or(callback, visit, |item, v| visit_callback(item, mode, v));
    }
    for path_item in spec.components.path_items.values_mut() {
        visit_path_item(path_item, mode, visit);
    }
}

fn visit_opt(opt: &mut Option<String>, visit: &mut impl FnMut(&mut String)) {
    if let Some(value) = opt {
        visit(value);
    }
}

fn visit_external_docs(docs: &mut ExternalDocumentation, visit: &mut impl FnMut(&mut String)) {
    visit_opt(&mut docs.description, visit);
}

fn visit_server(server: &mut Server, visit: &mut impl FnMut(&mut String)) {
    visit_opt(&mut server.description, visit);
    for var in server.variables.values_mut() {
        visit_opt(&mut var.description, visit);
    }
}

fn visit_ref_or<T, F>(entry: &mut RefOr<T>, visit: &mut F, visit_item: impl FnOnce(&mut T, &mut F))
where
    F: FnMut(&mut String),
{
    match entry {
        RefOr::Ref(reference) => {
            visit_opt(&mut reference.summary, visit);
            visit_opt(&mut reference.description, visit);
        }
        RefOr::Item(item) => visit_item(item, visit),
    }
}

fn visit_path_item(item: &mut PathItem, mode: VisitMode, visit: &mut impl FnMut(&mut String)) {
    visit_opt(&mut item.summary, visit);
    visit_opt(&mut item.description, visit);
    for server in &mut item.servers {
        visit_server(server, visit);
    }
    for param in &mut item.parameters {
        visit_ref_or(param, visit, |p, v| visit_parameter(p, mode, v));
    }
    for op in [
        &mut item.get,
        &mut item.post,
        &mut item.put,
        &mut item.patch,
        &mut item.delete,
        &mut item.options,
        &mut item.head,
        &mut item.trace,
    ]
    .into_iter()
    .flatten()
    {
        visit_operation(op, mode, visit);
    }
}

fn visit_operation(op: &mut OperationSpec, mode: VisitMode, visit: &mut impl FnMut(&mut String)) {
    visit_opt(&mut op.summary, visit);
    visit_opt(&mut op.description, visit);
    if let Some(ext) = &mut op.external_docs {
        visit_external_docs(ext, visit);
    }
    for server in &mut op.servers {
        visit_server(server, visit);
    }
    for param in &mut op.parameters {
        visit_ref_or(param, visit, |p, v| visit_parameter(p, mode, v));
    }
    if let Some(body) = &mut op.request_body {
        visit_ref_or(body, visit, |b, v| visit_request_body(b, mode, v));
    }
    for response in op.responses.values_mut() {
        visit_ref_or(response, visit, |r, v| visit_response(r, mode, v));
    }
    for callback in op.callbacks.values_mut() {
        visit_ref_or(callback, visit, |c, v| visit_callback(c, mode, v));
    }
}

fn visit_parameter(
    param: &mut ParameterSpec,
    mode: VisitMode,
    visit: &mut impl FnMut(&mut String),
) {
    visit_opt(&mut param.description, visit);
    if let Some(schema) = &mut param.schema {
        visit_schema(schema, mode, visit);
    }
    for ex in param.examples.values_mut() {
        visit_ref_or(ex, visit, |e, v| visit_example(e, false, v));
    }
    for (media_type, media) in &mut param.content {
        visit_media_type(media_type, media, mode, visit);
    }
}

fn visit_request_body(
    body: &mut RequestBodySpec,
    mode: VisitMode,
    visit: &mut impl FnMut(&mut String),
) {
    visit_opt(&mut body.description, visit);
    for (media_type, media) in &mut body.content {
        visit_media_type(media_type, media, mode, visit);
    }
}

fn visit_response(resp: &mut ResponseSpec, mode: VisitMode, visit: &mut impl FnMut(&mut String)) {
    visit_response_description(&mut resp.description, mode, visit);
    for header in resp.headers.values_mut() {
        visit_ref_or(header, visit, |h, v| visit_header(h, mode, v));
    }
    for (media_type, media) in &mut resp.content {
        visit_media_type(media_type, media, mode, visit);
    }
    for link in resp.links.values_mut() {
        visit_ref_or(link, visit, visit_link);
    }
}

/// Handle both regular response descriptions and multi-variant `OpenApiErrors` bullet lists
/// (`- \`ERROR_TYPE\`: detail` / `- detail`) so translating a single error message translates both
/// runtime responses, examples, and bulleted status descriptions.
fn visit_response_description(
    description: &mut String,
    mode: VisitMode,
    visit: &mut impl FnMut(&mut String),
) {
    let is_bullet_list =
        description.contains('\n') && description.lines().all(|line| line.starts_with("- "));

    if !is_bullet_list {
        visit(description);
        return;
    }

    match mode {
        VisitMode::Collect => {
            for line in description.lines() {
                let mut text = extract_bullet_text(line).1.to_owned();
                visit(&mut text);
            }
        }
        VisitMode::Translate => {
            // Allow translating the entire multi-line description as one key if explicitly present.
            let original = description.clone();
            visit(description);
            if *description != original {
                return;
            }
            let translated_lines: Vec<String> = original
                .lines()
                .map(|line| {
                    let (prefix, rest) = extract_bullet_text(line);
                    let mut owned = rest.to_owned();
                    visit(&mut owned);
                    format!("{prefix}{owned}")
                })
                .collect();
            *description = translated_lines.join("\n");
        }
    }
}

fn extract_bullet_text(line: &str) -> (&str, &str) {
    if let Some(after_dash) = line.strip_prefix("- `")
        && let Some(end_tick) = after_dash.find("`: ")
    {
        let split_at = 3 + end_tick + 3;
        return line.split_at(split_at);
    }
    if let Some(rest) = line.strip_prefix("- ") {
        return ("- ", rest);
    }
    ("", line)
}

fn visit_header(header: &mut HeaderSpec, mode: VisitMode, visit: &mut impl FnMut(&mut String)) {
    visit_opt(&mut header.description, visit);
    if let Some(schema) = &mut header.schema {
        visit_schema(schema, mode, visit);
    }
    for ex in header.examples.values_mut() {
        visit_ref_or(ex, visit, |e, v| visit_example(e, false, v));
    }
    for (media_type, media) in &mut header.content {
        visit_media_type(media_type, media, mode, visit);
    }
}

fn visit_media_type(
    media_type: &str,
    media: &mut MediaTypeSpec,
    mode: VisitMode,
    visit: &mut impl FnMut(&mut String),
) {
    let is_problem_json = media_type.eq_ignore_ascii_case(PROBLEM_JSON_MEDIA_TYPE);
    visit_schema(&mut media.schema, mode, visit);
    if is_problem_json && let Some(example) = &mut media.example {
        visit_problem_example(example, visit);
    }
    for ex in media.examples.values_mut() {
        visit_ref_or(ex, visit, |e, v| visit_example(e, is_problem_json, v));
    }
    for enc in media.encoding.values_mut() {
        for header in enc.headers.values_mut() {
            visit_ref_or(header, visit, |h, v| visit_header(h, mode, v));
        }
    }
}

fn visit_example(
    example: &mut ExampleSpec,
    is_problem_json: bool,
    visit: &mut impl FnMut(&mut String),
) {
    visit_opt(&mut example.summary, visit);
    visit_opt(&mut example.description, visit);
    if is_problem_json && let Some(val) = &mut example.value {
        visit_problem_example(val, visit);
    }
}

/// Visit human-readable `"title"` and `"detail"` fields inside an RFC 9457 `application/problem+json`
/// example object while leaving `"type"` and `"status"` untouched.
fn visit_problem_example(value: &mut Value, visit: &mut impl FnMut(&mut String)) {
    let Some(obj) = value.as_object_mut() else {
        return;
    };
    for key in ["title", "detail"] {
        if let Some(Value::String(text)) = obj.get_mut(key) {
            visit(text);
        }
    }
}

fn visit_link(link: &mut LinkSpec, visit: &mut impl FnMut(&mut String)) {
    visit_opt(&mut link.description, visit);
    if let Some(server) = &mut link.server {
        visit_server(server, visit);
    }
}

fn visit_callback(cb: &mut CallbackSpec, mode: VisitMode, visit: &mut impl FnMut(&mut String)) {
    for path_item in cb.expressions.values_mut() {
        visit_path_item(path_item, mode, visit);
    }
}

fn visit_security_scheme(scheme: &mut SecuritySchemeSpec, visit: &mut impl FnMut(&mut String)) {
    match scheme {
        SecuritySchemeSpec::ApiKey { description, .. }
        | SecuritySchemeSpec::Http { description, .. }
        | SecuritySchemeSpec::MutualTls { description, .. }
        | SecuritySchemeSpec::OpenIdConnect { description, .. } => {
            visit_opt(description, visit);
        }
        SecuritySchemeSpec::OAuth2 {
            flows, description, ..
        } => {
            visit_opt(description, visit);
            for flow in [
                &mut flows.implicit,
                &mut flows.password,
                &mut flows.client_credentials,
                &mut flows.authorization_code,
            ]
            .into_iter()
            .flatten()
            {
                visit_oauth_flow(flow, visit);
            }
        }
    }
}

fn visit_oauth_flow(flow: &mut OAuthFlow, visit: &mut impl FnMut(&mut String)) {
    for scope_desc in flow.scopes.values_mut() {
        visit(scope_desc);
    }
}

/// Recursively visit `title` and `description` inside a JSON Schema 2020-12 object while skipping
/// wire keys, `enum`/`const`/`default` values, and non-schema example payloads.
fn visit_schema(value: &mut Value, mode: VisitMode, visit: &mut impl FnMut(&mut String)) {
    let Some(obj) = value.as_object_mut() else {
        return;
    };

    if let Some(Value::String(title)) = obj.get_mut("title") {
        visit(title);
    }
    if let Some(Value::String(desc)) = obj.get_mut("description") {
        visit_schema_description(desc, mode, visit);
    }

    for map_key in [
        "properties",
        "patternProperties",
        "dependentSchemas",
        "$defs",
        "definitions",
    ] {
        if let Some(Value::Object(map)) = obj.get_mut(map_key) {
            for subschema in map.values_mut() {
                visit_schema(subschema, mode, visit);
            }
        }
    }

    for subschema_key in [
        "items",
        "additionalProperties",
        "propertyNames",
        "contains",
        "not",
        "if",
        "then",
        "else",
        "contentSchema",
    ] {
        if let Some(subschema) = obj.get_mut(subschema_key)
            && subschema.is_object()
        {
            visit_schema(subschema, mode, visit);
        }
    }

    for array_key in ["prefixItems", "allOf", "anyOf", "oneOf"] {
        if let Some(Value::Array(items)) = obj.get_mut(array_key) {
            for subschema in items {
                visit_schema(subschema, mode, visit);
            }
        }
    }
}

/// Handle schema descriptions that include an appended `"\n\nValidation: ..."` note produced by
/// [`FieldConstraints::apply`](crate::FieldConstraints::apply) so doc-comment strings remain
/// individually translatable.
fn visit_schema_description(
    description: &mut String,
    mode: VisitMode,
    visit: &mut impl FnMut(&mut String),
) {
    if !description.contains("\n\nValidation: ") {
        visit(description);
        return;
    }

    match mode {
        VisitMode::Collect => {
            if let Some((doc_part, _)) = description.split_once("\n\nValidation: ") {
                let mut owned = doc_part.to_owned();
                visit(&mut owned);
            }
        }
        VisitMode::Translate => {
            let original = description.clone();
            visit(description);
            if *description != original {
                return;
            }
            if let Some((doc_part, validation_part)) = original.split_once("\n\nValidation: ") {
                let mut translated_doc = doc_part.to_owned();
                visit(&mut translated_doc);
                if translated_doc != doc_part {
                    *description = format!("{translated_doc}\n\nValidation: {validation_part}");
                }
            }
        }
    }
}

/// Outcome of publishing OpenAPI translation keys into `lang/<locale>.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishTranslationsOutcome {
    /// Path to the updated (or created) language file.
    pub path: PathBuf,
    /// Number of newly inserted keys (existing keys and translations are preserved).
    pub added: usize,
    /// Total number of keys in the file after publishing.
    pub total: usize,
}

/// Validate a locale argument passed to `openapi:lang-publish` (rejecting empty strings and path
/// traversal characters).
pub(crate) fn validate_locale_code(locale: &str) -> Result<String, &'static str> {
    let trimmed = locale.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('.')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        return Err("expected a language code, such as `es` or `pt_BR`");
    }
    Ok(trimmed.to_owned())
}

/// Merge all translatable strings from `spec` (plus optional extra keys such as docs UI labels)
/// into `lang_dir/<locale>.json` with `""` values, preserving existing translations and sorting
/// keys alphabetically in the same 4-space pretty JSON format as Laravel's `lang:publish`.
pub fn publish_openapi_translations(
    lang_dir: &Path,
    locale: &str,
    spec: &OpenApiSpec,
    extra_keys: &[&str],
) -> laravel::Result<PublishTranslationsOutcome> {
    let locale = validate_locale_code(locale).map_err(laravel::Error::msg)?;
    let file_name = existing_lang_file(&locale, lang_dir).map_err(|err| {
        laravel::Error::msg(format!("failed to read `{}`: {err}", lang_dir.display()))
    })?;
    let path = lang_dir.join(&file_name);

    let mut translations: Map<String, Value> = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|err| {
            laravel::Error::msg(format!("failed to parse `{}`: {err}", path.display()))
        })?,
        Err(err) if err.kind() == ErrorKind::NotFound => Map::new(),
        Err(err) => {
            return Err(laravel::Error::msg(format!(
                "failed to read `{}`: {err}",
                path.display()
            )));
        }
    };

    let before = translations.len();
    let mut keys = collect_translatable_strings(spec);
    for &extra in extra_keys {
        if !extra.trim().is_empty() {
            keys.insert(extra.to_owned());
        }
    }
    for key in keys {
        translations
            .entry(key)
            .or_insert_with(|| Value::String(String::new()));
    }
    let added = translations.len() - before;
    let total = translations.len();

    std::fs::create_dir_all(lang_dir).map_err(|err| {
        laravel::Error::msg(format!("failed to create `{}`: {err}", lang_dir.display()))
    })?;
    let json_bytes = format_lang_json(translations).map_err(|err| {
        laravel::Error::msg(format!("failed to serialize `{}`: {err}", path.display()))
    })?;
    std::fs::write(&path, json_bytes).map_err(|err| {
        laravel::Error::msg(format!("failed to write `{}`: {err}", path.display()))
    })?;

    Ok(PublishTranslationsOutcome { path, added, total })
}

fn existing_lang_file(locale: &str, directory: &Path) -> std::io::Result<String> {
    let entries = match std::fs::read_dir(directory) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(format!("{locale}.json")),
        other => other?,
    };
    let target = normalize_locale(locale);
    for entry in entries {
        if let Ok(file) = entry?.file_name().into_string()
            && locale_of_file(&file).is_some_and(|existing| normalize_locale(existing) == target)
        {
            return Ok(file);
        }
    }
    Ok(format!("{locale}.json"))
}

fn format_lang_json(translations: Map<String, Value>) -> Result<Vec<u8>, serde_json::Error> {
    let mut entries: Vec<(String, Value)> = translations.into_iter().collect();
    entries.sort_by(|(a, _), (b, _)| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    let sorted: IndexMap<String, Value> = entries.into_iter().collect();

    let mut out = Vec::new();
    sorted.serialize(&mut Serializer::with_formatter(
        &mut out,
        PrettyFormatter::with_indent(b"    "),
    ))?;
    out.push(b'\n');
    Ok(out)
}

/// Extract a query parameter value from a raw query string (e.g. `"locale=es&foo=1"` -> `"es"`).
pub(crate) fn query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
            && !v.trim().is_empty()
        {
            return Some(v.trim());
        }
    }
    None
}

/// Resolve the active locale for a docs or schema HTTP request when localization is enabled:
/// 1. Explicit `?locale=...` (or `?lang=...`) query parameter on the request (validated).
/// 2. Current `laravel::lang::locale()` if an earlier middleware already switched it away from
///    `APP_LOCALE`.
/// 3. `request.preferred_locale()` negotiated from `Accept-Language` against `APP_LOCALE` and
///    `lang/*.json`.
pub(crate) fn resolve_request_locale(request: &Request) -> (String, Option<String>) {
    let explicit = request
        .uri()
        .query()
        .and_then(|q| query_param(q, "locale").or_else(|| query_param(q, "lang")))
        .and_then(|raw| validate_locale_code(raw).ok());

    if let Some(explicit_locale) = explicit {
        if has_laravel_context() {
            laravel::lang::set_locale(&explicit_locale);
        }
        return (explicit_locale.clone(), Some(explicit_locale));
    }

    if has_laravel_context() {
        let default_locale = laravel::config().app.locale.clone();
        let active = laravel::lang::locale();
        if normalize_locale(&active) != normalize_locale(&default_locale) {
            return (active, None);
        }
        let preferred = request.preferred_locale();
        laravel::lang::set_locale(&preferred);
        return (preferred, None);
    }

    ("en".to_owned(), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{Info, OPENAPI_VERSION, ResponseSpec};
    use serde_json::json;

    #[test]
    fn normalizes_and_formats_bcp47_locales() {
        assert_eq!(normalize_locale("pt-BR"), "pt_br");
        assert_eq!(normalize_locale("pt_BR"), "pt_br");
        assert_eq!(to_bcp47_locale("pt_BR"), "pt-BR");
        assert_eq!(to_bcp47_locale("es"), "es");
    }

    #[test]
    fn collects_translatable_strings_without_machine_identifiers() {
        let mut spec = OpenApiSpec {
            openapi: OPENAPI_VERSION.to_owned(),
            info: Info::new("My API", "1.0.0")
                .summary("Short API summary")
                .description("Detailed API description"),
            json_schema_dialect: None,
            servers: Vec::new(),
            paths: IndexMap::new(),
            webhooks: IndexMap::new(),
            components: crate::spec::Components::new().schema(
                "Project",
                json!({
                    "type": "object",
                    "description": "A workspace project.",
                    "properties": {
                        "email": {
                            "type": "string",
                            "title": "Email address",
                            "description": "Owner email.\n\nValidation: email",
                            "enum": ["raw_enum_value"]
                        }
                    },
                    "required": ["email"]
                }),
            ),
            security: Vec::new(),
            tags: Vec::new(),
            external_docs: None,
            extensions: IndexMap::new(),
        };
        spec.paths.insert(
            "/projects".to_owned(),
            PathItem::new().get(
                OperationSpec::new()
                    .operation_id("projects_index")
                    .summary("List projects")
                    .response(
                        "410",
                        ResponseSpec::from_media(
                            "- `EXPIRED`: Pairing code expired.\n- `USED`: Pairing code used.",
                            PROBLEM_JSON_MEDIA_TYPE,
                            MediaTypeSpec::new(json!({
                                "allOf": [
                                    { "$ref": "#/components/schemas/ProblemDetails" },
                                    {
                                        "type": "object",
                                        "properties": {
                                            "type": {
                                                "type": "string",
                                                "enum": ["EXPIRED", "USED"]
                                            }
                                        },
                                        "required": ["type"]
                                    }
                                ]
                            }))
                            .named_example(
                                "Expired",
                                ExampleSpec::new(json!({
                                    "type": "EXPIRED",
                                    "title": "Gone",
                                    "status": 410,
                                    "detail": "Pairing code expired."
                                }))
                                .summary("Pairing code expired."),
                            ),
                        ),
                    ),
            ),
        );

        let keys = collect_translatable_strings(&spec);
        assert!(keys.contains("My API"));
        assert!(keys.contains("Short API summary"));
        assert!(keys.contains("Detailed API description"));
        assert!(keys.contains("A workspace project."));
        assert!(keys.contains("Email address"));
        assert!(keys.contains("Owner email."));
        assert!(keys.contains("List projects"));
        assert!(keys.contains("Pairing code expired."));
        assert!(keys.contains("Pairing code used."));
        assert!(keys.contains("Gone"));

        // Machine identifiers must never be collected
        assert!(!keys.contains("projects_index"));
        assert!(!keys.contains("EXPIRED"));
        assert!(!keys.contains("USED"));
        assert!(!keys.contains("raw_enum_value"));
        assert!(!keys.contains("email"));
        assert!(!keys.contains("1.0.0"));

        // Translating the spec must not mutate `allOf` enum values
        let mut translated = spec.clone();
        visit_spec_texts(&mut translated, VisitMode::Translate, &mut |text| {
            *text = format!("TR:{text}");
        });
        let resp_410 = translated.paths["/projects"]
            .get
            .as_ref()
            .unwrap()
            .responses["410"]
            .as_item()
            .unwrap();
        assert_eq!(
            resp_410.content[PROBLEM_JSON_MEDIA_TYPE].schema["allOf"][1]["properties"]["type"]["enum"],
            json!(["EXPIRED", "USED"])
        );
    }

    #[test]
    fn publishes_and_merges_translation_file_preserving_existing_entries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let lang_dir = dir.path().join("lang");
        std::fs::create_dir_all(&lang_dir).expect("create lang dir");
        std::fs::write(
            lang_dir.join("es.json"),
            "{\n    \"My API\": \"Mi API\",\n    \"Existing\": \"Existente\"\n}\n",
        )
        .expect("seed es.json");

        let spec = OpenApiSpec {
            openapi: OPENAPI_VERSION.to_owned(),
            info: Info::new("My API", "1.0.0").description("Manage projects"),
            json_schema_dialect: None,
            servers: Vec::new(),
            paths: IndexMap::new(),
            webhooks: IndexMap::new(),
            components: crate::spec::Components::new(),
            security: Vec::new(),
            tags: Vec::new(),
            external_docs: None,
            extensions: IndexMap::new(),
        };

        let outcome =
            publish_openapi_translations(&lang_dir, "es", &spec, &["API Reference"]).unwrap();
        assert_eq!(outcome.path, lang_dir.join("es.json"));
        assert_eq!(outcome.added, 2); // "Manage projects" and "API Reference"
        assert_eq!(outcome.total, 4);

        let written: Map<String, Value> =
            serde_json::from_slice(&std::fs::read(&outcome.path).unwrap()).unwrap();
        assert_eq!(written["My API"], "Mi API");
        assert_eq!(written["Existing"], "Existente");
        assert_eq!(written["Manage projects"], "");
        assert_eq!(written["API Reference"], "");
    }
}
