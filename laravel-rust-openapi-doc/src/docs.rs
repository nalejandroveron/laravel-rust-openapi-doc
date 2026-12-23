//! Runtime HTTP handlers serving `/openapi.json` and interactive docs (Scalar / Swagger UI).

use laravel::container::Inject;
use laravel::http::{IntoResponse, Request, Response, StatusCode, header};
use laravel::view::Html;

use crate::config::DocsUi;
use crate::localization::{
    append_vary_header, resolve_request_locale, to_bcp47_locale, translate_text,
};
use crate::provider::OpenApiDocument;

/// Serve the OpenAPI 3.1.0 JSON schema with `ETag` and `If-None-Match` caching support.
///
/// When [`OpenApiConfig::localize`](crate::OpenApiConfig::localize) is enabled, negotiates the
/// response language (from `?locale=`, the active `laravel::lang::locale()`, or
/// `Accept-Language`), caches per-locale JSON and ETags, and emits `Content-Language` and
/// `Vary: Accept-Language`.
pub async fn serve_schema(doc: Inject<OpenApiDocument>, request: Request) -> Response {
    let (json, etag, localized_bcp47) = if doc.is_localized() {
        let (locale, _) = resolve_request_locale(&request);
        let (json, etag) = doc.json_and_etag_for_locale(&locale);
        (json, etag, Some(to_bcp47_locale(&locale)))
    } else {
        (doc.json_string(), doc.etag().to_owned(), None)
    };

    if request
        .header(header::IF_NONE_MATCH)
        .is_some_and(|val| val.trim() == etag)
    {
        let mut response = StatusCode::NOT_MODIFIED
            .with_header(header::ETAG, etag)
            .with_header(header::CACHE_CONTROL, "no-cache");
        if let Some(lang) = localized_bcp47 {
            response = response.with_header(header::CONTENT_LANGUAGE, lang);
            append_vary_header(&mut response, "Accept-Language");
        }
        return response;
    }

    let mut response = json
        .with_header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .with_header(header::ETAG, etag)
        .with_header(header::CACHE_CONTROL, "no-cache");
    if let Some(lang) = localized_bcp47 {
        response = response.with_header(header::CONTENT_LANGUAGE, lang);
        append_vary_header(&mut response, "Accept-Language");
    }
    response
}

/// Serve the configured interactive documentation UI (Scalar or Swagger UI).
pub async fn serve_docs_ui(doc: Inject<OpenApiDocument>, request: Request) -> Response {
    match doc.docs_ui() {
        DocsUi::Scalar => render_docs_response(&doc, &request, render_scalar),
        DocsUi::Swagger => render_docs_response(&doc, &request, render_swagger),
        DocsUi::None => {
            Html::raw("<!doctype html><html><body>Docs UI disabled.</body></html>").into_response()
        }
    }
}

/// Serve the Scalar API Reference UI directly (used by `route.openapi_scalar(...)`).
pub async fn serve_scalar(doc: Inject<OpenApiDocument>, request: Request) -> Response {
    render_docs_response(&doc, &request, render_scalar)
}

/// Serve Swagger UI directly (used by `route.openapi_swagger(...)`).
pub async fn serve_swagger(doc: Inject<OpenApiDocument>, request: Request) -> Response {
    render_docs_response(&doc, &request, render_swagger)
}

fn render_docs_response(
    doc: &OpenApiDocument,
    request: &Request,
    render: fn(&OpenApiDocument, &str, Option<&str>, bool) -> Html,
) -> Response {
    if doc.is_localized() {
        let (locale, explicit_query) = resolve_request_locale(request);
        let bcp47 = to_bcp47_locale(&locale);
        let html = render(doc, &bcp47, explicit_query.as_deref(), true);
        let mut response = html
            .into_response()
            .with_header(header::CONTENT_LANGUAGE, bcp47);
        append_vary_header(&mut response, "Accept-Language");
        response
    } else {
        render(doc, "en", None, false).into_response()
    }
}

fn schema_url_with_locale(schema_path: &str, explicit_locale: Option<&str>) -> String {
    match explicit_locale {
        Some(locale) => {
            let sep = if schema_path.contains('?') { '&' } else { '?' };
            format!("{schema_path}{sep}locale={locale}")
        }
        None => schema_path.to_owned(),
    }
}

fn render_scalar(
    doc: &OpenApiDocument,
    html_lang: &str,
    explicit_locale: Option<&str>,
    localize: bool,
) -> Html {
    let raw_title = if localize {
        translate_text(doc.title())
    } else {
        doc.title().to_owned()
    };
    let subtitle = if localize {
        translate_text("API Reference")
    } else {
        "API Reference".to_owned()
    };
    let title = escape_html(&raw_title);
    let subtitle = escape_html(&subtitle);
    let html_lang = escape_html(html_lang);
    let schema_path = escape_html(&schema_url_with_locale(doc.schema_path(), explicit_locale));
    let scalar = doc.scalar_config();
    let script_url = escape_html(scalar.effective_script_url());

    let data_config_attr = scalar
        .to_data_configuration_json()
        .map_or_default(|json| format!(r#" data-configuration="{}""#, escape_html(&json)));

    Html::raw(format!(
        r#"<!doctype html>
<html lang="{html_lang}">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>{title} — {subtitle}</title>
</head>
<body>
  <script id="api-reference" data-url="{schema_path}"{data_config_attr}></script>
  <script src="{script_url}"></script>
</body>
</html>"#
    ))
}

fn render_swagger(
    doc: &OpenApiDocument,
    html_lang: &str,
    explicit_locale: Option<&str>,
    localize: bool,
) -> Html {
    let raw_title = if localize {
        translate_text(doc.title())
    } else {
        doc.title().to_owned()
    };
    let title = escape_html(&raw_title);
    let html_lang = escape_html(html_lang);
    let schema_path = escape_html(&schema_url_with_locale(doc.schema_path(), explicit_locale));

    Html::raw(format!(
        r##"<!doctype html>
<html lang="{html_lang}">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>{title} — Swagger UI</title>
  <link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui.css" />
</head>
<body>
  <div id="swagger-ui"></div>
  <script src="https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui-bundle.js"></script>
  <script>
    window.ui = SwaggerUIBundle({{
      url: "{schema_path}",
      dom_id: "#swagger-ui",
      presets: [SwaggerUIBundle.presets.apis]
    }});
  </script>
</body>
</html>"##
    ))
}

fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
