# Routing & Automatic Inference

Wrap any `Router` or `RouteGroup` with `.openapi()` to register routes for OpenAPI generation. `laravel-rust-openapi-doc` inspects handler signatures, extractors, middleware, and return types automatically.

## Collecting Routes

`.openapi()` works both directly on `Router` and chained after `.prefix()`, `.domain()`, or `.middleware()`:

```rust
use laravel::auth::Authenticate;
use laravel::prelude::*;
use laravel_rust_openapi_doc::prelude::*;

pub fn routes(route: &mut Router) {
    route
        .prefix("/projects")
        .middleware(Authenticate::via::<ApiTokens>())
        .openapi()
        .tags(["Projects"])
        .group(|route| {
            route.get("/", projects::index);
            route.get("/{project}", projects::show);
            route.post("/", projects::store).summary("Create a project");
        });
}
```

## Resource Routes (`openapi_resource!`)

Inside `route.openapi().group(|route| ...)`, use `openapi_resource!` (the OpenAPI counterpart to Laravel's `resource!`) or `route.resource("...", OpenApiResource::new()...)` to document conventional CRUD handlers (`index`, `create`, `store`, `show`, `edit`, `update`, `destroy`):

```rust
use laravel::auth::Authenticate;
use laravel::routing::Action;
use laravel_rust_openapi_doc::prelude::*;

route.openapi().group(|route| {
    // Auto-discovers conventional action functions in `photos`
    openapi_resource!(photos)
        .tag("Photos")
        .middleware_for(
            [Action::Store, Action::Update, Action::Destroy],
            Authenticate::via::<ApiTokens>(),
        );

    // Explicit action subset
    openapi_resource!(invoices::{index, show}).tag("Invoices");

    // Shallow nested resource & single resource
    openapi_resource!(photos::comments).shallow().except(Action::Edit);
    openapi_resource!(profile).single();
});
```

If your router variable isn't named `route`, pass it as the first argument: `openapi_resource!(api, photos)`.

Supported resource modifiers:
- **Shape & naming**: `.shallow()`, `.single()`, `.except(...)`, `.only(...)`, `.name(...)`, `.parameters(...)`
- **Middleware & auth**: `.middleware_for(...)`, `.authenticate_for(...)`, `.without_middleware_for::<M>(...)`, `.security_for(...)`, `.public_for(...)`
- **OpenAPI metadata**: `.tag(...)`, `.server(...)` / `.server_for(...)`, `.parameter(...)` / `.parameter_for(...)` / `.parameter_with_for(...)`, `.callback_for(...)` / `.callback_with_for(...)` / `.json_callback_for::<T>(...)`

## Automatic Signature Inference

Without any extra attributes, `laravel-rust-openapi-doc` derives paths, parameters, request bodies, and responses from your Rust signatures.

### Return Types

| Return Type | Inferred OpenAPI Output |
| --- | --- |
| `Json<T>` | `200` `application/json` |
| `Created<T>` | `201` `application/json` |
| `NoContent` | `204` empty body |
| `laravel::Result<T>` | Unwraps `T` |
| `Result<T, E>` (with `E: OpenApiErrors`) | Unwraps `T` + documents all variants of `E` |
| `Html`, `View`, `String`, `&'static str` | `200` `text/html` / `text/plain` |
| `File`, `Download`, `FileResponse`, `Streamed` | `200` binary (`contentMediaType: "application/octet-stream"`) |
| `EventStream`, `JsonStream` | `200` streaming media type |
| `Redirect` | `302` redirect |
| `(StatusCode, T)`, `(HeaderMap, T)`, `([(K, V); N], T)`, `(AppendHeaders<I>, T)`, and combinations | Inferred status code + response headers + body `T` |
| `Paginator<T>` / `SimplePaginator<T>` | Adds optional `?page` query parameter (deduplicated with `Query<T>`) |
| `CursorPaginator<T>` | Adds optional `?cursor` query parameter (deduplicated with `Query<T>`) |

### Extractors

| Extractor | Inferred OpenAPI Output |
| --- | --- |
| `Valid<T>` / `ValidRequest<T>` | JSON body (switches to `multipart/form-data` with inferred `encoding` if `T` contains `UploadedFile`), `400`, `422` (`ValidationError`); adds `401` + auth for `#[validate(authenticated)]` and `403` for `#[validate(authorize(...))]` |
| `Json<T>` | `application/json` body, `400`, `415`, `422` |
| `laravel::axum::Form<T>` | `application/x-www-form-urlencoded` body (with `encoding`), `400`, `415`, `422` |
| `Query<T>` | Query parameters from `T` (`400` if any field is required) |
| `Params<T>` / `Bound<M>` / direct `#[model]` (`post: Post`) | Typed path parameters (`404`); resolves custom `{param:column}` keys from model fields and moves `.domain(...)` variables into operation `servers` |
| `Authenticated<U>` | Security requirement + `401` |
| `Option<Authenticated<U>>` | Optional auth (does not force `401` or mandatory security) |
| `Auth<U>`, `EmailVerification<U>`, `Passwords<U>`, `Inject<T>`, `Section<T>`, `RequestId`, `Session`, `Request` | Ignored for OpenAPI documentation |

### Middleware & Precognition

| Middleware / Modifier | Inferred OpenAPI Output |
| --- | --- |
| `Throttle` | `429` (with `Retry-After`) + `X-RateLimit-Limit` / `X-RateLimit-Remaining` headers on every response (enriched with limit & window examples when passed to `.openapi().middleware(...)`) |
| `RequireVerifiedEmail` | `403` (`Email address is not verified`) |
| `ValidateSignature` / `ValidateSignature::ignore(...)` | Required `signature` + optional `expires` query params + `403` |
| `LimitBody` / `LimitUploads` | `413` (suppressed by `LimitBody::none()` / `LimitUploads::none()`) |
| `Timeout` | `503` (suppressed by `Timeout::none()`) |
| `RequireFeature` | `400` (`Required feature is not active`) |
| `.precognitive()` | Optional `Precognition` / `Precognition-Validate-Only` headers + `204` (`Precognition-Success` header) |
| `LocalizeMiddleware` / `.localized()` | Optional `Accept-Language` request header (with default & supported locale examples) + `Content-Language` response header on every response (see [Localization](localization.md)) |
| Custom `#[openapi_middleware(...)]` / `OpenApiMiddleware` | Self-documented security schemes/requirements, parameters, responses, `OpenApiErrors`, and per-status or all-response headers (see [Self-Documenting Middleware & Request Guards](middleware.md)) |

## Optional Route Parameters & Redirects

- **Trailing optional segments** such as `/archive/{year?}/{month?}` expand into concrete OpenAPI paths (`/archive`, `/archive/{year}`, `/archive/{year}/{month}`), matching Laravel's router.
- **`route.redirect(...)` & `route.permanent_redirect(...)`** inside `.openapi().group(...)` document `302` and `301` responses with `Location` headers automatically.

## Annotating Handlers with `#[openapi(...)]`

Use `#[openapi(...)]` when you want to set an `operation_id`, add extra status codes the signature cannot express, document custom media types/headers, or override an inferred response:

```rust
use laravel::prelude::*;
use laravel_rust_openapi_doc::prelude::*;

/// Fetch the currently authenticated user.
#[openapi(
    operation_id = "users.me",
    response(status = 403, description = "Account suspended"),
)]
pub async fn show(Authenticated(user): Authenticated<User>) -> Json<User> {
    Json(user)
}
```

See [Requests, Responses & Examples](requests-and-responses.md) for custom responses, headers, and ad-hoc parameters, and [Typed Errors & Problem Details](errors.md) for `#[derive(OpenApiErrors)]`.

---

[Back to README](../README.md)
