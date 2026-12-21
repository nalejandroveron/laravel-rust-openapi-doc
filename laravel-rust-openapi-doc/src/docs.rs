//! Runtime HTTP handlers serving `/openapi.json` and interactive docs (Scalar / Swagger UI).

use laravel::container::Inject;
use laravel::http::{IntoResponse, Request, Response, StatusCode, header};
use laravel::view::Html;

use crate::config::DocsUi;
use crate::provider::OpenApiDocument;

/// Serve the OpenAPI 3.1.0 JSON schema with `ETag` and `If-None-Match` caching support.
pub async fn serve_schema(doc: Inject<OpenApiDocument>, request: Request) -> Response {
    let etag = doc.etag();
    if request
        .header(header::IF_NONE_MATCH)
        .is_some_and(|val| val.trim() == etag)
    {
        return StatusCode::NOT_MODIFIED
            .with_header(header::ETAG, etag)
            .with_header(header::CACHE_CONTROL, "no-cache");
    }

    doc.json_string()
        .with_header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .with_header(header::ETAG, etag)
        .with_header(header::CACHE_CONTROL, "no-cache")
}

/// Serve the configured interactive documentation UI (Scalar or Swagger UI).
pub async fn serve_docs_ui(doc: Inject<OpenApiDocument>) -> Html {
    match doc.docs_ui() {
        DocsUi::Scalar => render_scalar(&doc),
        DocsUi::Swagger => render_swagger(&doc),
        DocsUi::None => Html::raw("<!doctype html><html><body>Docs UI disabled.</body></html>"),
    }
}

/// Serve the Scalar API Reference UI directly (used by `route.openapi_scalar(...)`).
pub async fn serve_scalar(doc: Inject<OpenApiDocument>) -> Html {
    render_scalar(&doc)
}

/// Serve Swagger UI directly (used by `route.openapi_swagger(...)`).
pub async fn serve_swagger(doc: Inject<OpenApiDocument>) -> Html {
    render_swagger(&doc)
}

fn render_scalar(doc: &OpenApiDocument) -> Html {
    let title = escape_html(doc.title());
    let schema_path = escape_html(doc.schema_path());
    let scalar = doc.scalar_config();
    let script_url = escape_html(scalar.effective_script_url());

    let data_config_attr = scalar
        .to_data_configuration_json()
        .map_or_default(|json| format!(r#" data-configuration="{}""#, escape_html(&json)));

    Html::raw(format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>{title} — API Reference</title>
</head>
<body>
  <script id="api-reference" data-url="{schema_path}"{data_config_attr}></script>
  <script src="{script_url}"></script>
</body>
</html>"#
    ))
}

fn render_swagger(doc: &OpenApiDocument) -> Html {
    let title = escape_html(doc.title());
    let schema_path = escape_html(doc.schema_path());

    Html::raw(format!(
        r##"<!doctype html>
<html lang="en">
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
