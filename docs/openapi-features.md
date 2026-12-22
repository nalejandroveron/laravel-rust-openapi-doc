# Servers, Webhooks, Components & Extensions

`laravel-rust-openapi-doc` implements the full OpenAPI 3.1.0 document model, including templated servers, `.domain(...)` routing, top-level webhooks, operation callbacks, all 10 `components` collections, response `links`, `externalDocs`, and `x-*` extensions.

## Servers, Server Variables & Domain Routing

### Top-Level Servers

Configure document-level `servers` and `ServerVariable` (`enum`, `default`, `description`) on `OpenApiConfig`:

```rust
use laravel_rust_openapi_doc::{OpenApiConfig, Server, ServerVariable};

config.section_mut::<OpenApiConfig>().server(
    Server::new("https://{env}.api.example.com:{port}")
        .description("Primary API")
        .variable(
            "env",
            ServerVariable::new("prod")
                .enum_values(["prod", "staging"])
                .description("Deployment environment"),
        )
        .variable("port", ServerVariable::new("443").enum_values(["443", "8443"])),
);
```

### Automatic `.domain(...)` Servers & Overrides

Routes inside Laravel's `.domain("{account}.example.com")` (including multi-variable or static hosts) keep URI path parameters clean and automatically emit operation-level `servers`:

- **Schema-backed inference**: `Params<T>` domain variables populate `enum`, `default`, and `description` on the matching `ServerVariable`.
- **Config reuse**: if a top-level `OpenApiConfig::server(...)` matches the host template, its scheme, description, and variable metadata are reused.
- **Explicit overrides**: override servers on a group, route, or resource action via `.server(...)`, `.servers(...)`, or `.server_for(...)`.

```rust
use laravel_rust_openapi_doc::prelude::*;

// Emits `servers: [{ url: "https://{account}.example.com", variables: { account: { default: "account" } } }]`
route.domain("{account}.example.com").openapi().group(|route| {
    route.get("/users/{user}", tenant_user);
});

// Explicit group and route overrides
route
    .openapi()
    .server(Server::new("https://edge.example.com").description("Edge cluster"))
    .group(|route| {
        route.get("/status", status);
        route.post("/upload", upload).server(
            Server::new("https://{bucket}.uploads.example.com")
                .description("Direct upload endpoint")
                .variable("bucket", ServerVariable::new("primary").enum_values(["primary", "archive"])),
        );
    });
```

## Webhooks & Callbacks

Referenced `OpenApiSchema` payload and response DTOs are registered in `components.schemas` automatically.

### Top-Level `webhooks` & `components.pathItems`

```rust
use laravel_rust_openapi_doc::{
    OpenApiConfig, OperationSpec, ParameterSpec, PathItem, RequestBodySpec, ResponseSpec,
};
use serde_json::json;

config
    .section_mut::<OpenApiConfig>()
    // Shorthand JSON POST webhook
    .json_webhook::<OrderCreatedEvent>("order.created", "Dispatched when a new order is created")
    // Custom PathItem with headers and typed acknowledgement
    .webhook_with("order.fulfilled", |registry| {
        PathItem::new()
            .summary("Order fulfillment webhook")
            .parameter(
                ParameterSpec::header("X-Webhook-Signature", json!({ "type": "string" }))
                    .description("HMAC-SHA256 webhook signature")
                    .required(true),
            )
            .post(
                OperationSpec::new()
                    .operation_id("webhooks.order_fulfilled")
                    .tag("Webhooks")
                    .request_body(RequestBodySpec::json(OrderCreatedEvent::schema_ref(registry)))
                    .response("200", ResponseSpec::json("Acknowledged", WebhookAck::schema_ref(registry))),
            )
    })
    // Reusable `components.pathItems` entry referenced by `$ref`
    .path_item_component_with("OrderCancelledHook", |registry| {
        PathItem::new().post(
            OperationSpec::new()
                .summary("Order cancelled")
                .request_body(RequestBodySpec::json(OrderCancelledEvent::schema_ref(registry)))
                .response("200", ResponseSpec::empty("Webhook received")),
        )
    })
    .webhook("order.cancelled", PathItem::component("OrderCancelledHook"));
```

### Operation `callbacks` & `components.callbacks`

Attach callbacks via `#[openapi(callback(...))]` on handlers (entries sharing the same `name` merge expressions) or fluently on routes and resources (route callbacks override handler callbacks of the same name):

```rust
use laravel_rust_openapi_doc::prelude::*;

// Reusable callback under `components.callbacks.AuditCallback`
config.section_mut::<OpenApiConfig>().callback_component_with("AuditCallback", |registry| {
    CallbackSpec::post(
        "{$request.header.X-Audit-Url}",
        OperationSpec::new()
            .summary("Audit notification")
            .request_body(RequestBodySpec::json(AuditEvent::schema_ref(registry)))
            .response("204", ResponseSpec::empty("No Content")),
    )
});

// Handler-level callbacks
#[openapi(
    summary = "Start background export",
    callback(
        name = "jobLifecycle",
        expression = "{$request.body#/successUrl}",
        summary = "Export completed",
        body = JobCompletedEvent,
        response_status = 202,
        response_description = "Callback accepted",
        response_body = WebhookAck
    ),
    callback(
        name = "jobLifecycle",
        expression = "{$request.body#/failureUrl}",
        method = "put",
        summary = "Export failed",
        body = JobFailedEvent
    ),
    callback(name = "audit", component = "AuditCallback")
)]
pub async fn start_export(Valid(input): Valid<StartExport>) -> Created<ExportJob> { ... }

// Route-level & resource-level fluent callbacks
route.openapi().group(|route| {
    route
        .post("/payments", payments::store)
        .json_callback::<PaymentUpdateEvent>(
            "onPaymentStatus",
            "{$request.body#/webhookUrl}",
            "Payment status changed",
        )
        .callback("audit", CallbackSpec::component("AuditCallback"));

    openapi_resource!(exports).json_callback_for::<JobProgressEvent>(
        Action::Store,
        "onProgress",
        "{$request.body#/callbackUrl}",
        "Export progress update",
    );
});
```

## Reusable Components, `$ref`, Links & Extensions

| Feature | API Surface |
| --- | --- |
| **All 10 `components` collections** | `schemas`, `responses`, `parameters`, `examples`, `requestBodies`, `headers`, `securitySchemes`, `links`, `callbacks`, `pathItems` on `OpenApiConfig` / `Components`; referenced via `Reference` (`RefOr<T>`) with OpenAPI 3.1.0 sibling `summary` / `description` |
| **Path-level `PathItem` metadata** | `OpenApiConfig::path_item(...)` / `.path_item_with(...)` merges `$ref`, `summary`, `description`, `servers`, shared `parameters`, and `x-*` extensions onto matching paths |
| **Response `links` (`LinkSpec`)** | Connect responses to follow-up operations with `operationId` or `operationRef`, `parameters`, `requestBody`, `server`, or `Reference::link(...)` via `ResponseSpec::link(...)`, `OpenApiRoute::response_link(...)`, or `#[openapi(response(..., link(...)))]` |
| **Rich `HeaderSpec`** | `required`, `deprecated`, `style` (`ParameterStyle`), `explode`, mutually exclusive `schema` or `content` (`HeaderSpec::with_content(...)`), `example`, `examples`, and `x-*` extensions |
| **`externalDocs` & `jsonSchemaDialect`** | Set `JSON_SCHEMA_DIALECT_2020_12` / `OPENAPI_JSON_SCHEMA_DIALECT` and `ExternalDocumentation` on `OpenApiConfig`, `Tag`, `OperationSpec`, `OpenApiRoute`, or `#[openapi(external_docs(...))]` |
| **Strict `License`** | Mutually exclusive `License::with_identifier(...)` (SPDX) vs `License::with_url(...)` (`LicenseSource`) |
| **Specification extensions (`x-*`)** | `.extension(key, value)` / `.extensions(...)` on every extensible OpenAPI object (auto-prefixing `x-`), plus `#[openapi(extension(key = "x-...", value = ...))]` on handlers, structs, and fields |

```rust
use laravel_rust_openapi_doc::{
    ExternalDocumentation, HeaderSpec, JSON_SCHEMA_DIALECT_2020_12, LinkSpec, OpenApiConfig,
    ParameterSpec, ParameterStyle, PathItem, Reference, RequestBodySpec, ResponseSpec, Server, Tag,
};
use serde_json::json;

config
    .section_mut::<OpenApiConfig>()
    .json_schema_dialect(JSON_SCHEMA_DIALECT_2020_12)
    .external_docs(
        ExternalDocumentation::new("https://docs.example.com")
            .description("API reference portal"),
    )
    .extension("x-api-family", json!("commerce"))
    .info_extension("x-logo", json!({ "url": "https://example.com/logo.svg" }))
    .tag(
        Tag::new("Orders")
            .description("Order lifecycle")
            .external_docs(ExternalDocumentation::new("https://docs.example.com/orders"))
            .extension("x-displayName", json!("Orders & Fulfillment")),
    )
    .parameter_component(
        "TenantHeader",
        ParameterSpec::header("X-Tenant-Id", json!({ "type": "string" })).required(true),
    )
    .response_component("NotFound", ResponseSpec::empty("Resource not found"))
    .request_body_component_with("OrderPayload", |registry| {
        RequestBodySpec::json(OrderDto::schema_ref(registry))
    })
    .header_component(
        "RatePolicy",
        HeaderSpec::new(json!({ "type": "string" }))
            .style(ParameterStyle::Simple)
            .explode(false),
    )
    .link_component(
        "GetOrder",
        LinkSpec::operation_id("orders.show")
            .parameter("order", json!("$response.body#/id"))
            .description("Fetch the created order"),
    )
    .path_item(
        "/api/orders/{order}",
        PathItem::new()
            .summary("Order resource")
            .server(Server::new("https://orders.api.example.com"))
            .parameter(Reference::parameter("TenantHeader").summary("Tenant header")),
    );

#[openapi(
    operation_id = "orders.store",
    external_docs(url = "https://docs.example.com/orders/create", description = "Creation guide"),
    extension(key = "x-stability", value = "stable"),
    parameter(component = "TenantHeader", summary = "Tenant ID"),
    request_body(component = "OrderPayload", description = "Order creation body"),
    response(
        status = 201,
        description = "Order created",
        body = OrderDto,
        header(name = "X-Rate-Policy", component = "RatePolicy"),
        header(name = "X-Meta", content_type = "application/json", schema = HeaderMetaDto),
        link(name = "Self", component = "GetOrder", summary = "Fetch created order"),
    ),
    response(status = 404, component = "NotFound", summary = "Item not found"),
)]
pub async fn store_order() -> Created<OrderDto> { ... }
```

---

[Back to README](../README.md)
