#![allow(missing_docs, clippy::unused_async_trait_impl)]

use std::sync::Arc;

use laravel::Application;
use laravel::auth::{Authenticatable, Authenticate, Authenticated, RequestGuard};
use laravel::container::Inject;
use laravel::hash::{Password, PasswordHash};
use laravel::http::{Created, Json, NoContent, Query, Request, StatusCode, UploadedFile};
use laravel::pagination::Paginator;
use laravel::routing::{Bound, Params, RouteModel, Router};
use laravel::str::Uuid;
use laravel::testing::MakesHttpRequests;
use laravel::time::Timestamp;
use laravel::validation::{Sometimes, Valid};
use laravel_rust_openapi_doc::prelude::*;
use laravel_rust_openapi_doc::{
    ApplicationExt, LaravelRustOpenApiProvider, OpenApiConfig, OpenApiDocument, ScalarConfig,
    ScalarLayout, ScalarTheme, Server, Tag, WriteOutcome, is_serve_invocation, openapi_spec,
    sync_openapi_file, validate_openapi_wired,
};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Sample Domain Types, Guards, Inputs, Queries, and Responses
// ---------------------------------------------------------------------------

/// A registered runner entity returned by the API.
#[derive(Debug, Clone, Serialize, Deserialize, OpenApiSchema)]
pub struct RunnerDto {
    /// Unique identifier for the runner.
    pub id: Uuid,
    /// Human-readable runner name.
    #[openapi(example = "prod-macbook")]
    pub name: String,
    /// Secret hash excluded from serialization.
    #[serde(skip)]
    pub token_hash: String,
    pub last_seen_at: Option<Timestamp>,
    pub created_at: Timestamp,
}

impl Authenticatable for RunnerDto {
    type Id = Uuid;

    fn auth_id(&self) -> Uuid {
        self.id
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

#[derive(Default)]
pub struct RunnerTokens;

impl RequestGuard for RunnerTokens {
    type User = RunnerDto;

    async fn user(&self, _request: &mut Request) -> laravel::Result<Option<RunnerDto>> {
        Ok(None)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, OpenApiSchema)]
pub struct PostModel {
    pub id: u64,
    pub slug: String,
    pub title: String,
}

impl RouteModel for PostModel {
    const PARAMETER: &'static str = "post";
    type Key = u64;

    async fn find(_key: Self::Key) -> laravel::Result<Option<Self>> {
        Ok(None)
    }
}

/// Request body to register a new runner account.
#[laravel::input]
#[derive(OpenApiSchema)]
#[validate(anyone)]
pub struct RegisterInput {
    /// Contact email address.
    #[transform(lowercase)]
    #[validate(required, email, max_length(255))]
    pub email: String,
    /// Account password.
    #[validate(required, min_length(8), confirmed)]
    pub password: Password,
    /// Priority weight from 1 to 100.
    #[validate(between(1, 100))]
    pub priority: u32,
    /// Optional slug matching lowercase alphanumerics.
    #[validate(regex("^[a-z0-9-]+$"))]
    pub slug: Sometimes<String>,
    /// Unique tags for filtering.
    #[validate(min_items(1), max_items(5), distinct)]
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Multipart input containing a file upload.
#[laravel::input]
#[derive(OpenApiSchema)]
#[validate(anyone)]
pub struct AvatarUploadInput {
    pub label: String,
    pub avatar: UploadedFile,
}

/// Query parameters for listing runners.
#[laravel::query]
#[derive(OpenApiSchema)]
pub struct ListRunnersQuery {
    /// Required organization slug filter.
    pub org: String,
    /// Optional search query.
    pub q: Option<String>,
    /// Page number.
    #[default = 1]
    pub page: u32,
    /// Items per page.
    #[default = 25]
    #[validate(between(1, 100))]
    pub per_page: u32,
}

#[derive(Debug, Deserialize, OpenApiSchema)]
pub struct NamedPathParams {
    pub team: String,
    pub member_id: u64,
}

#[derive(Debug, Serialize, OpenApiSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunnerStatus {
    Online,
    Offline,
    Revoked,
}

#[derive(Debug, Serialize, OpenApiSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WebhookEvent {
    Ping,
    RunnerCreated { runner_id: Uuid },
}

#[derive(Debug, Serialize, OpenApiSchema)]
pub struct ErrorEnvelope {
    pub error: String,
}

#[derive(Debug, Serialize, OpenApiSchema)]
pub struct StatusResponse {
    pub status: RunnerStatus,
    pub event: WebhookEvent,
}

// ---------------------------------------------------------------------------
// Sample Handlers
// ---------------------------------------------------------------------------

/// Return the currently authenticated runner.
///
/// Uses the bearer token and `x-runner-id` header validated by `RunnerTokens`.
#[openapi(
    operation_id = "runners.me",
    tags("Runners"),
    response(status = 403, description = "Runner token revoked", body = ErrorEnvelope),
)]
async fn runners_show(Authenticated(runner): Authenticated<RunnerDto>) -> Json<RunnerDto> {
    Json(runner)
}

async fn runners_index(Query(_q): Query<ListRunnersQuery>) -> Json<Paginator<RunnerDto>> {
    unreachable!("schema introspection never executes handlers")
}

/// Register a new runner.
#[openapi(tags("Auth"), public)]
async fn runners_register(Valid(_input): Valid<RegisterInput>) -> Created<RunnerDto> {
    unreachable!("schema introspection never executes handlers")
}

async fn runners_avatar(Valid(_input): Valid<AvatarUploadInput>) -> NoContent {
    NoContent
}

async fn post_show(Bound(post): Bound<PostModel>) -> laravel::Result<Json<PostModel>> {
    Ok(Json(post))
}

async fn archive_show(Params((_year, _month)): Params<(u16, Option<u8>)>) -> Json<StatusResponse> {
    unreachable!("schema introspection never executes handlers")
}

async fn team_member_show(Params(_p): Params<NamedPathParams>) -> Json<RunnerDto> {
    unreachable!("schema introspection never executes handlers")
}

#[openapi(deprecated)]
async fn legacy_ping(_doc: Inject<OpenApiDocument>) -> &'static str {
    "pong"
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn generates_complete_openapi_3_1_spec_from_laravel_routes() {
    let app = Application::configure()
        .with_providers(|providers| {
            providers.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Shokan API")
                .version("2.1.0")
                .description("Runner orchestration API")
                .server(Server::new("https://api.example.com").description("Production"))
                .tag(Tag::new("Runners").description("Runner management"))
                .security_scheme(
                    "BearerAuth",
                    laravel_rust_openapi_doc::SecurityScheme::bearer("Runner API token"),
                )
                .security_scheme(
                    "RunnerId",
                    laravel_rust_openapi_doc::SecurityScheme::api_key_header(
                        "x-runner-id",
                        "Runner identifier header",
                    ),
                )
                .guard_security::<RunnerTokens>(SecurityRequirement::all([
                    "BearerAuth",
                    "RunnerId",
                ]));
        })
        .with_routing(|routing, _| {
            routing.api(|route: &mut Router| {
                // Style A: `.openapi()` chained AFTER Laravel's `.prefix()` & `.middleware()`
                route
                    .prefix("/runners")
                    .middleware(Authenticate::via::<RunnerTokens>())
                    .openapi()
                    .group(|route| {
                        route.get("/me", runners_show);
                        route
                            .get("/", runners_index)
                            .summary("List runners")
                            .tag("Runners");
                        route
                            .post("/avatar", runners_avatar)
                            .summary("Upload avatar");
                    });

                // Style B: `.openapi()` directly on Router with nested groups & overrides
                route.openapi().tags(["Public"]).group(|route| {
                    route.post("/register", runners_register);
                    route.get("/posts/{post:slug}", post_show);
                    route.get("/admin/posts/{post}", post_show);
                    route.get("/archive/{year}/{month?}", archive_show);
                    route.get("/teams/{team}/members/{member_id}", team_member_show);
                    route
                        .get("/legacy/ping", legacy_ping)
                        .summary("Override summary from route")
                        .json_response::<ErrorEnvelope>("503", "Service unavailable");
                });
            });
        })
        .create();

    let spec = openapi_spec(&app).await;
    let json = spec.to_value().expect("serialize OpenAPI spec");

    assert_eq!(json["openapi"], "3.1.0");
    assert_eq!(json["info"]["title"], "Shokan API");
    assert_eq!(json["info"]["version"], "2.1.0");
    assert_eq!(json["servers"][0]["url"], "https://api.example.com");

    // 1. Reconciled full URI including `/api` + outer `.prefix("/runners")`!
    let me = &json["paths"]["/api/runners/me"]["get"];
    assert_eq!(me["operationId"], "runners.me");
    assert_eq!(me["summary"], "Return the currently authenticated runner.");
    assert_eq!(
        me["description"],
        "Uses the bearer token and `x-runner-id` header validated by `RunnerTokens`."
    );
    assert_eq!(me["tags"], serde_json::json!(["Runners"]));
    // Security matched automatically from outer `Authenticate::via::<RunnerTokens>()`!
    assert_eq!(
        me["security"],
        serde_json::json!([{ "BearerAuth": [], "RunnerId": [] }])
    );
    assert!(me["responses"]["200"]["content"]["application/json"]["schema"]["$ref"].is_string());
    assert!(me["responses"]["401"].is_object());
    assert_eq!(
        me["responses"]["403"]["description"],
        "Runner token revoked"
    );

    // 2. RunnerDto schema respects #[serde(skip)], Uuid, Timestamp, Option, example
    let runner_schema = &json["components"]["schemas"]["RunnerDto"];
    assert!(runner_schema["properties"]["token_hash"].is_null());
    assert_eq!(runner_schema["properties"]["id"]["format"], "uuid");
    assert_eq!(
        runner_schema["properties"]["name"]["examples"],
        serde_json::json!(["prod-macbook"])
    );
    assert!(runner_schema["properties"]["name"].get("example").is_none());
    assert_eq!(
        runner_schema["properties"]["last_seen_at"]["type"],
        serde_json::json!(["string", "null"])
    );
    assert_eq!(
        runner_schema["properties"]["created_at"]["format"],
        "date-time"
    );

    // 3. Query<ListRunnersQuery> parameters & lenient defaults vs required
    let list_op = &json["paths"]["/api/runners"]["get"];
    assert_eq!(list_op["summary"], "List runners");
    assert!(list_op["responses"]["400"].is_object());
    let params = list_op["parameters"].as_array().expect("query params");
    let org_param = params.iter().find(|p| p["name"] == "org").unwrap();
    assert_eq!(org_param["in"], "query");
    assert_eq!(org_param["required"], true);
    let q_param = params.iter().find(|p| p["name"] == "q").unwrap();
    assert_eq!(q_param["in"], "query");
    assert_eq!(q_param["required"], false);
    assert_eq!(q_param["schema"]["type"], "string");
    let page_param = params.iter().find(|p| p["name"] == "page").unwrap();
    assert_eq!(page_param["required"], false);
    assert_eq!(page_param["schema"]["default"], 1);
    let per_page = params.iter().find(|p| p["name"] == "per_page").unwrap();
    assert_eq!(per_page["schema"]["minimum"], 1);
    assert_eq!(per_page["schema"]["maximum"], 100);

    // 4. Valid<RegisterInput> validation rules -> JSON Schema + 422 ValidationError (problem+json) + public security
    let reg_op = &json["paths"]["/api/register"]["post"];
    assert_eq!(reg_op["security"], serde_json::json!([]));
    assert!(reg_op["responses"]["201"].is_object());
    assert!(
        reg_op["responses"]["422"]["content"]["application/problem+json"]["schema"]["$ref"]
            .is_string()
    );
    let reg_schema = &json["components"]["schemas"]["RegisterInput"];
    assert_eq!(reg_schema["properties"]["email"]["format"], "email");
    assert_eq!(reg_schema["properties"]["email"]["maxLength"], 255);
    assert_eq!(reg_schema["properties"]["password"]["format"], "password");
    assert_eq!(reg_schema["properties"]["password"]["minLength"], 8);
    assert_eq!(
        reg_schema["properties"]["password_confirmation"]["format"],
        "password"
    );
    assert_eq!(reg_schema["properties"]["priority"]["minimum"], 1);
    assert_eq!(reg_schema["properties"]["priority"]["maximum"], 100);
    assert_eq!(reg_schema["properties"]["slug"]["pattern"], "^[a-z0-9-]+$");
    assert_eq!(reg_schema["properties"]["tags"]["minItems"], 1);
    assert_eq!(reg_schema["properties"]["tags"]["maxItems"], 5);
    assert_eq!(reg_schema["properties"]["tags"]["uniqueItems"], true);
    let required: Vec<&str> = reg_schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(required.contains(&"email"));
    assert!(required.contains(&"password"));
    assert!(required.contains(&"password_confirmation"));
    assert!(required.contains(&"priority"));
    assert!(!required.contains(&"slug")); // Sometimes<String>
    assert!(!required.contains(&"tags")); // #[serde(default)]

    // 5. Multipart body inferred from UploadedFile
    let avatar_op = &json["paths"]["/api/runners/avatar"]["post"];
    assert!(avatar_op["requestBody"]["content"]["multipart/form-data"].is_object());
    assert!(avatar_op["responses"]["204"].is_object());

    // 6. Bound<PostModel> resolves `{post:slug}` from `PostModel::slug` (`string`) and
    //    default `{post}` from `RouteModel::Key` (`integer`), plus 404.
    let post_op = &json["paths"]["/api/posts/{post}"]["get"];
    assert_eq!(post_op["parameters"][0]["name"], "post");
    assert_eq!(post_op["parameters"][0]["in"], "path");
    assert_eq!(post_op["parameters"][0]["schema"]["type"], "string");
    assert!(post_op["responses"]["404"].is_object());

    let admin_post_op = &json["paths"]["/api/admin/posts/{post}"]["get"];
    assert_eq!(admin_post_op["parameters"][0]["name"], "post");
    assert_eq!(admin_post_op["parameters"][0]["schema"]["type"], "integer");
    assert!(admin_post_op["responses"]["404"].is_object());

    // 7. Positional tuple Params<(u16, Option<u8>)> maps cleanly to {year} & {month}
    let archive_op = &json["paths"]["/api/archive/{year}/{month}"]["get"];
    let archive_params = archive_op["parameters"].as_array().unwrap();
    assert_eq!(archive_params[0]["name"], "year");
    assert_eq!(archive_params[0]["schema"]["format"], "uint16");
    assert_eq!(archive_params[1]["name"], "month");
    assert_eq!(archive_params[1]["schema"]["format"], "uint8");

    // 8. Named struct Params<NamedPathParams>
    let team_op = &json["paths"]["/api/teams/{team}/members/{member_id}"]["get"];
    let team_params = team_op["parameters"].as_array().unwrap();
    let team = team_params.iter().find(|p| p["name"] == "team").unwrap();
    let member = team_params
        .iter()
        .find(|p| p["name"] == "member_id")
        .unwrap();
    assert_eq!(team["schema"]["type"], "string");
    assert_eq!(member["schema"]["type"], "integer");

    // 9. Enums (unit + internally tagged with discriminator)
    assert_eq!(
        json["components"]["schemas"]["RunnerStatus"]["enum"],
        serde_json::json!(["online", "offline", "revoked"])
    );
    assert!(json["components"]["schemas"]["RunnerStatus"]["discriminator"].is_null());
    assert!(json["components"]["schemas"]["WebhookEvent"]["oneOf"].is_array());
    assert_eq!(
        json["components"]["schemas"]["WebhookEvent"]["discriminator"],
        serde_json::json!({ "propertyName": "kind" })
    );

    // 10. Route-level overrides win over #[openapi(...)] and merge extra responses
    let legacy = &json["paths"]["/api/legacy/ping"]["get"];
    assert_eq!(legacy["summary"], "Override summary from route");
    assert_eq!(legacy["deprecated"], true);
    assert_eq!(
        legacy["responses"]["503"]["description"],
        "Service unavailable"
    );
}

#[tokio::test]
async fn serves_openapi_json_with_etag_and_scalar_docs_ui() {
    let app = Application::configure()
        .with_providers(|providers| {
            providers.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Live Docs API")
                .version("1.0.0")
                .scalar("/docs");
        })
        .with_routing(|routing, _| {
            routing.api(|route: &mut Router| {
                route.prefix("/v1").openapi().group(|route| {
                    route.get("/ping", legacy_ping);
                });
            });
        })
        .with_openapi()
        .create();

    let res = app.get("/openapi.json").await;
    res.assert_status(StatusCode::OK);
    let body: serde_json::Value = res.json();
    assert_eq!(body["openapi"], "3.1.0");
    assert_eq!(body["info"]["title"], "Live Docs API");
    // Hydrated via `.with_openapi()` so outer `/api/v1` prefix is present!
    assert!(body["paths"]["/api/v1/ping"]["get"].is_object());

    let etag = res.header("etag").expect("etag header").to_owned();
    let cached = app.get("/openapi.json").header("if-none-match", etag).await;
    cached.assert_status(StatusCode::NOT_MODIFIED);

    let docs = app.get("/docs").await;
    docs.assert_status(StatusCode::OK);
    docs.assert_see("@scalar/api-reference");
    docs.assert_see("/openapi.json");
}

#[tokio::test]
async fn sync_openapi_file_supports_write_unchanged_and_check_drift() {
    let dir = tempfile::tempdir().unwrap();
    let out_path = dir.path().join("docs/openapi.json");

    let app = Application::configure()
        .with_providers(|providers| {
            providers.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("CLI Export API")
                .version("0.9.0");
        })
        .with_routing(|routing, _| {
            routing.api(|route: &mut Router| {
                route.openapi().group(|route| {
                    route.get("/ping", legacy_ping);
                });
            });
        })
        .create();

    let spec = openapi_spec(&app).await;

    // Missing file fails `--check`
    assert_eq!(
        sync_openapi_file(&out_path, &spec, true).unwrap(),
        WriteOutcome::OutOfDate(out_path.clone())
    );

    // First write creates the file
    assert_eq!(
        sync_openapi_file(&out_path, &spec, false).unwrap(),
        WriteOutcome::Written(out_path.clone())
    );

    // Second write is a no-op
    assert_eq!(
        sync_openapi_file(&out_path, &spec, false).unwrap(),
        WriteOutcome::Unchanged(out_path.clone())
    );

    // `--check` passes when up to date
    assert_eq!(
        sync_openapi_file(&out_path, &spec, true).unwrap(),
        WriteOutcome::Unchanged(out_path.clone())
    );

    // Drift causes `--check` to report OutOfDate
    std::fs::write(&out_path, "{}\n").unwrap();
    assert_eq!(
        sync_openapi_file(&out_path, &spec, true).unwrap(),
        WriteOutcome::OutOfDate(out_path.clone())
    );
}

#[tokio::test]
async fn parallel_applications_stay_isolated() {
    async fn only_a() -> &'static str {
        "a"
    }
    async fn only_b() -> &'static str {
        "b"
    }

    let app_a = Arc::new(
        Application::configure()
            .with_providers(|p| {
                p.add(LaravelRustOpenApiProvider);
            })
            .with_routing(|r, _| {
                r.api(|route| {
                    route.openapi().group(|route| {
                        route.get("/alpha", only_a);
                    });
                });
            })
            .create(),
    );

    let app_b = Arc::new(
        Application::configure()
            .with_providers(|p| {
                p.add(LaravelRustOpenApiProvider);
            })
            .with_routing(|r, _| {
                r.api(|route| {
                    route.openapi().group(|route| {
                        route.get("/beta", only_b);
                    });
                });
            })
            .create(),
    );

    let spec_a = openapi_spec(&app_a).await;
    let spec_b = openapi_spec(&app_b).await;

    assert!(spec_a.paths.contains_key("/api/alpha"));
    assert!(!spec_a.paths.contains_key("/api/beta"));
    assert!(spec_b.paths.contains_key("/api/beta"));
    assert!(!spec_b.paths.contains_key("/api/alpha"));
}

#[tokio::test]
async fn serves_swagger_ui_and_database_relation_schemas() {
    use laravel::model::{BelongsTo, HasMany};

    #[allow(dead_code)]
    #[derive(OpenApiSchema)]
    struct OrgSummary {
        id: Uuid,
        name: String,
    }

    #[allow(dead_code)]
    #[derive(OpenApiSchema)]
    struct ItemSummary {
        id: u64,
    }

    #[allow(dead_code)]
    #[derive(OpenApiSchema)]
    struct RunnerWithRelations {
        id: Uuid,
        organization: BelongsTo<OrgSummary>,
        items: HasMany<ItemSummary>,
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Swagger Relations API")
                .swagger("/swagger");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route
                        .get("/rels", legacy_ping)
                        .json_response::<RunnerWithRelations>("200", "Runner with relations");
                });
            });
        })
        .with_openapi()
        .create();

    let swagger = app.get("/swagger").await;
    swagger.assert_status(StatusCode::OK);
    swagger.assert_see("SwaggerUIBundle");
    swagger.assert_see("/openapi.json");

    let spec = openapi_spec(&app).await.to_value().unwrap();
    let schema = &spec["components"]["schemas"]["RunnerWithRelations"];
    assert_eq!(schema["required"], serde_json::json!(["id"]));
    assert_eq!(
        schema["properties"]["organization"]["$ref"],
        "#/components/schemas/OrgSummary"
    );
    assert_eq!(
        schema["properties"]["organization_count"]["type"],
        "integer"
    );
    assert_eq!(
        schema["properties"]["organization_exists"]["type"],
        "boolean"
    );
    assert_eq!(schema["properties"]["items"]["type"], "array");
    assert_eq!(
        schema["properties"]["items"]["items"]["$ref"],
        "#/components/schemas/ItemSummary"
    );
    assert_eq!(schema["properties"]["items_count"]["type"], "integer");
}

#[tokio::test]
async fn scalar_supports_custom_route_configuration_and_manual_mounting() {
    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Custom Scalar API")
                .schema_path("/reference/openapi.json")
                .scalar_with(
                    "/reference",
                    ScalarConfig::new()
                        .theme(ScalarTheme::Kepler)
                        .layout(ScalarLayout::Modern)
                        .dark_mode(true)
                        .hide_models(true),
                )
                .protect_docs(|route| {
                    route.middleware(laravel::http::middleware::Throttle::per_minute(60));
                });
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.get("/ping", legacy_ping);
                });
            });
            r.routes(|route| {
                route.prefix("/internal").group(|route| {
                    route.openapi_schema("/spec.json");
                    route.openapi_scalar("/scalar");
                });
            });
        })
        .with_openapi()
        .create();

    // Config-driven route at `/reference` + `/reference/openapi.json`
    let ref_page = app.get("/reference").await;
    ref_page.assert_status(StatusCode::OK);
    ref_page.assert_see(r#"data-url="/reference/openapi.json""#);
    ref_page.assert_see("data-configuration=");
    ref_page.assert_see("kepler");
    ref_page.assert_see("darkMode");
    ref_page.assert_see("hideModels");

    let ref_json = app.get("/reference/openapi.json").await;
    ref_json.assert_status(StatusCode::OK);
    let body: serde_json::Value = ref_json.json();
    assert!(body["paths"]["/api/ping"]["get"].is_object());

    // Manually mounted inside `routes/web.rs` under `/internal`
    let mounted = app.get("/internal/scalar").await;
    mounted.assert_status(StatusCode::OK);
    mounted.assert_see("@scalar/api-reference");

    let mounted_spec = app.get("/internal/spec.json").await;
    mounted_spec.assert_status(StatusCode::OK);
}

#[tokio::test]
async fn fails_boot_when_with_openapi_is_missing_for_serve() {
    use laravel::config::Env;

    // 1. Non-testing env without `.with_openapi()` -> boot fails during `serve`
    let unwired = Application::configure()
        .replace_env(Env::from_iter([("APP_ENV", "local")]))
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .create();
    let err = validate_openapi_wired(unwired.config(), ["serve"])
        .expect_err("expected missing with_openapi() error");
    assert!(
        err.to_string().contains("with_openapi()"),
        "unexpected error: {err}"
    );
    // Direct `boot()` also fails when invoked without CLI subcommands (e.g. `serve` default)
    let boot_err = unwired.boot().await.expect_err("expected boot failure");
    assert!(boot_err.to_string().contains("with_openapi()"));

    // 2. Non-testing env WITH `.with_openapi()` -> succeeds
    let wired = Application::configure()
        .replace_env(Env::from_iter([("APP_ENV", "local")]))
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_openapi()
        .create();
    validate_openapi_wired(wired.config(), ["serve"]).unwrap();
    wired.boot().await.unwrap();

    // 3. `APP_ENV=testing` without `.with_openapi()` -> allowed for feature tests
    let testing = Application::configure()
        .replace_env(Env::from_iter([("APP_ENV", "testing")]))
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .create();
    validate_openapi_wired(testing.config(), ["serve"]).unwrap();
    testing.boot().await.unwrap();

    // 4. Non-serve CLI subcommands (like `openapi:generate`, `migrate`) -> allowed
    validate_openapi_wired(unwired.config(), ["openapi:generate"]).unwrap();
    validate_openapi_wired(unwired.config(), ["migrate"]).unwrap();

    // 5. `is_serve_invocation` detection
    assert!(is_serve_invocation::<[&str; 0], &str>([]));
    assert!(is_serve_invocation(["serve"]));
    assert!(is_serve_invocation(["serve", "--port", "8000"]));
    assert!(!is_serve_invocation(["openapi:generate"]));
    assert!(!is_serve_invocation(["openapi:generate", "--check"]));
    assert!(!is_serve_invocation(["--help"]));
    assert!(!is_serve_invocation(["--nocapture"]));
}

#[tokio::test]
async fn fixes_laravel_rust_docs_edge_cases() {
    use laravel::auth::{RedirectIfAuthenticated, RememberToken};
    use laravel::model::HasMany;
    use laravel::validation::{Field, RuleError, ValidationRule};

    struct CustomSlug;
    impl CustomSlug {
        fn new() -> Self {
            Self
        }
    }
    impl ValidationRule for CustomSlug {
        async fn validate(&self, _field: &Field<'_>) -> Result<(), RuleError> {
            Ok(())
        }
    }

    #[laravel::input]
    #[derive(OpenApiSchema)]
    #[validate(anyone)]
    struct DocsValidationInput {
        #[validate(
            required.message("Please enter your :attribute."),
            email,
            max_length(120),
            label = "email address",
        )]
        email: String,
        #[validate(url("https").message("HTTPS callback required."))]
        callback: Option<String>,
        #[validate(required, one_of(["draft", "published"]))]
        status: String,
        #[validate(required, not_one_of(["admin", "root"]))]
        username: String,
        #[validate(required, max_length(255))]
        display_name: Sometimes<String>,
        #[validate(required)]
        explicit_required_opt: Option<String>,
        #[validate(required, password, confirmed)]
        password: Password,
        #[validate(password(min = 12, max = 64, letters, mixed_case, numbers, symbols))]
        admin_password: Option<Password>,
        #[validate(required, current_password)]
        current_password: Password,
        #[validate(required, regex(r"\A[A-Z]{3}-[0-9]{4}\z"))]
        sku: String,
        #[validate(alpha)]
        unicode_name: Option<String>,
        #[validate(ascii, alpha_dash)]
        ascii_handle: Option<String>,
        #[validate(required, max_length(50), CustomSlug::new())]
        slug: String,
    }

    #[allow(dead_code)]
    #[derive(OpenApiSchema)]
    #[serde(rename_all = "camelCase")]
    struct CamelAccount {
        pub id: u64,
        #[serde(skip_serializing)]
        pub password: PasswordHash,
        #[serde(skip_serializing)]
        pub remember_token: Option<RememberToken>,
        #[serde(skip_deserializing)]
        pub computed_score: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub nickname: Option<String>,
        pub blog_posts: HasMany<PostModel>,
    }

    #[derive(Deserialize, OpenApiSchema)]
    struct DomainUserParams {
        #[allow(dead_code)]
        account: String,
        #[allow(dead_code)]
        user: u64,
    }

    async fn guest_login(Valid(_input): Valid<DocsValidationInput>) -> NoContent {
        NoContent
    }

    async fn authed_profile() -> &'static str {
        "ok"
    }

    async fn tenant_user_positional(
        Params((_account, _user)): Params<(String, u64)>,
    ) -> &'static str {
        "ok"
    }

    async fn tenant_user_named(Params(_p): Params<DomainUserParams>) -> &'static str {
        "ok"
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Edge Cases API")
                .security_scheme("BearerAuth", SecurityScheme::bearer("API token"))
                .default_auth_security("BearerAuth");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                // 1. RedirectIfAuthenticated must NOT trigger auth/401
                route
                    .middleware(RedirectIfAuthenticated)
                    .openapi()
                    .group(|route| {
                        route.post("/guest-login", guest_login);
                    });

                // Authenticate DOES trigger auth/401
                route.middleware(Authenticate).openapi().group(|route| {
                    route
                        .get("/profile", authed_profile)
                        .json_response::<CamelAccount>("200", "Account profile");
                });

                // 7. Domain routing with leading domain parameter
                route
                    .domain("{account}.example.com")
                    .openapi()
                    .group(|route| {
                        route.get("/users/{user}", tenant_user_positional);
                        route.get("/members/{user}", tenant_user_named);
                    });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // 1. RedirectIfAuthenticated is NOT treated as authenticated
    let guest_op = &spec["paths"]["/api/guest-login"]["post"];
    assert!(guest_op["security"].is_null());
    assert!(guest_op["responses"]["401"].is_null());

    // Authenticate IS treated as authenticated
    let authed_op = &spec["paths"]["/api/profile"]["get"];
    assert_eq!(
        authed_op["security"],
        serde_json::json!([{ "BearerAuth": [] }])
    );
    assert!(authed_op["responses"]["401"].is_object());

    // 2, 3, 4, 5, 9. Validation rules & Sometimes
    let input = &spec["components"]["schemas"]["DocsValidationInput"];
    assert_eq!(input["properties"]["email"]["format"], "email");
    assert_eq!(input["properties"]["email"]["maxLength"], 120);
    assert_eq!(input["properties"]["callback"]["format"], "uri");
    assert_eq!(
        input["properties"]["status"]["enum"],
        serde_json::json!(["draft", "published"])
    );
    assert_eq!(
        input["properties"]["username"]["not"]["enum"],
        serde_json::json!(["admin", "root"])
    );
    assert_eq!(input["properties"]["display_name"]["maxLength"], 255);
    assert_eq!(input["properties"]["password"]["format"], "password");
    assert_eq!(
        input["properties"]["password_confirmation"]["format"],
        "password"
    );
    assert_eq!(input["properties"]["admin_password"]["format"], "password");
    assert_eq!(input["properties"]["admin_password"]["minLength"], 12);
    assert_eq!(input["properties"]["admin_password"]["maxLength"], 64);
    assert!(
        input["properties"]["admin_password"]["description"]
            .as_str()
            .unwrap()
            .contains("must contain symbols")
    );
    assert_eq!(
        input["properties"]["current_password"]["format"],
        "password"
    );
    assert_eq!(input["properties"]["sku"]["pattern"], "^[A-Z]{3}-[0-9]{4}$");
    // Unicode `alpha` does NOT emit ASCII-only pattern; `ascii, alpha_dash` DOES
    assert!(input["properties"]["unicode_name"]["pattern"].is_null());
    assert!(
        input["properties"]["unicode_name"]["description"]
            .as_str()
            .unwrap()
            .contains("letters only")
    );
    assert_eq!(
        input["properties"]["ascii_handle"]["pattern"],
        "^[A-Za-z0-9_-]+$"
    );
    // Custom rule expression in #[validate(...)] did not drop sibling rules
    assert_eq!(input["properties"]["slug"]["maxLength"], 50);

    let required: Vec<&str> = input["required"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(required.contains(&"email"));
    assert!(required.contains(&"status"));
    assert!(required.contains(&"explicit_required_opt"));
    assert!(required.contains(&"slug"));
    assert!(!required.contains(&"display_name")); // Sometimes<String> + #[validate(required)]

    // 6 & 8. #[serde(skip_serializing)], skip_deserializing, and camelCase relation aggregates
    let account = &spec["components"]["schemas"]["CamelAccount"];
    assert!(account["properties"]["password"].is_null());
    assert!(account["properties"]["rememberToken"].is_null());
    assert_eq!(account["properties"]["computedScore"]["readOnly"], true);
    assert_eq!(
        account["properties"]["nickname"],
        serde_json::json!({ "type": "string" })
    );
    assert!(
        !account["required"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "nickname")
    );
    assert!(account["properties"]["blogPosts"].is_object());
    assert_eq!(account["properties"]["blogPostsCount"]["type"], "integer");
    assert_eq!(account["properties"]["blogPostsExists"]["type"], "boolean");
    assert!(account["properties"]["blogPosts_count"].is_null());
    assert!(account["properties"]["blog_posts_count"].is_null());

    // 7. Domain routing positional & named parameter alignment + operation servers
    let pos_op = &spec["paths"]["/api/users/{user}"]["get"];
    let pos_params = pos_op["parameters"].as_array().unwrap();
    assert_eq!(pos_params.len(), 1);
    assert_eq!(pos_params[0]["name"], "user");
    assert_eq!(pos_params[0]["schema"]["type"], "integer");
    assert_eq!(pos_params[0]["schema"]["format"], "uint64");
    assert_eq!(
        pos_op["servers"],
        serde_json::json!([
            {
                "url": "https://{account}.example.com",
                "variables": {
                    "account": { "default": "account" }
                }
            }
        ])
    );

    let named_op = &spec["paths"]["/api/members/{user}"]["get"];
    let named_params = named_op["parameters"].as_array().unwrap();
    assert_eq!(named_params.len(), 1);
    assert_eq!(named_params[0]["name"], "user");
    assert_eq!(named_params[0]["schema"]["type"], "integer");
    assert_eq!(
        named_op["servers"],
        serde_json::json!([
            {
                "url": "https://{account}.example.com",
                "variables": {
                    "account": { "default": "account" }
                }
            }
        ])
    );
}

mod direct_model_fixtures {
    use laravel::model::model;
    use laravel::routing::RouteModel;
    use laravel::str::Uuid;
    use laravel_rust_openapi_doc::OpenApiSchema;
    use serde::{Deserialize, Serialize};

    #[model]
    #[derive(OpenApiSchema)]
    pub struct Author {
        pub id: i64,
        pub name: String,
    }

    #[model]
    #[derive(OpenApiSchema)]
    pub struct Article {
        pub id: i64,
        pub uuid: Uuid,
        pub slug: String,
        pub title: String,
    }

    #[model(route_key = "slug")]
    #[derive(OpenApiSchema)]
    pub struct BlogCategory {
        pub id: i64,
        pub slug: String,
        pub name: String,
    }

    #[derive(Debug, Clone, Serialize, Deserialize, OpenApiSchema)]
    #[openapi(model)]
    pub struct ManualModel {
        pub id: u64,
        pub slug: String,
    }

    impl RouteModel for ManualModel {
        const PARAMETER: &'static str = "manual_model";
        type Key = u64;

        async fn find(_key: Self::Key) -> laravel::Result<Option<Self>> {
            Ok(None)
        }
    }

    impl<S: Send + Sync> laravel::axum::extract::FromRequestParts<S> for ManualModel {
        type Rejection = laravel::Error;

        async fn from_request_parts(
            _parts: &mut laravel::axum::http::request::Parts,
            _state: &S,
        ) -> laravel::Result<Self> {
            Err(laravel::abort(404))
        }
    }
}

#[tokio::test]
async fn supports_direct_model_route_binding_and_custom_route_keys() {
    use direct_model_fixtures::{Article, Author, BlogCategory, ManualModel};

    #[derive(Deserialize, OpenApiSchema)]
    struct SortParam {
        #[allow(dead_code)]
        sort: String,
    }

    async fn article_by_id(article: Article) -> Json<Article> {
        Json(article)
    }

    async fn article_by_slug(article: Article) -> Json<Article> {
        Json(article)
    }

    async fn article_by_uuid(article: Article) -> Json<Article> {
        Json(article)
    }

    async fn category_show(category: BlogCategory) -> Json<BlogCategory> {
        Json(category)
    }

    async fn category_by_id(category: BlogCategory) -> Json<BlogCategory> {
        Json(category)
    }

    async fn author_article(_author: Author, article: Article) -> Json<Article> {
        Json(article)
    }

    async fn article_comments(_article: Article, Params(_p): Params<SortParam>) -> &'static str {
        "ok"
    }

    async fn manual_by_id(item: ManualModel) -> Json<ManualModel> {
        Json(item)
    }

    async fn manual_by_slug(item: ManualModel) -> Json<ManualModel> {
        Json(item)
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config.section_mut::<OpenApiConfig>().title("Models API");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.get("/articles/{article}", article_by_id);
                    route.get("/blog/{article:slug}", article_by_slug);
                    route.get("/lookup/{article:uuid}", article_by_uuid);
                    route.get("/categories/{blog_category}", category_show);
                    route.get("/admin/categories/{blog_category:id}", category_by_id);
                    route.get("/authors/{author}/blog/{article:slug}", author_article);
                    route.get("/articles/{article}/comments/{sort}", article_comments);
                    route.get("/manual/{manual_model}", manual_by_id);
                    route.get("/manual-slug/{manual_model:slug}", manual_by_slug);
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // 1. Default `#[model]` primary key (`i64`)
    let by_id = &spec["paths"]["/api/articles/{article}"]["get"];
    assert_eq!(by_id["parameters"][0]["name"], "article");
    assert_eq!(by_id["parameters"][0]["schema"]["type"], "integer");
    assert_eq!(by_id["parameters"][0]["schema"]["format"], "int64");
    assert!(by_id["responses"]["404"].is_object());

    // 2. Custom `{article:slug}` override resolves `Article::slug` (`string`)
    let by_slug = &spec["paths"]["/api/blog/{article}"]["get"];
    assert_eq!(by_slug["parameters"][0]["name"], "article");
    assert_eq!(by_slug["parameters"][0]["schema"]["type"], "string");
    assert!(by_slug["responses"]["404"].is_object());

    // 3. Custom `{article:uuid}` override resolves `Article::uuid` (`string` + `format: "uuid"`)
    let by_uuid = &spec["paths"]["/api/lookup/{article}"]["get"];
    assert_eq!(by_uuid["parameters"][0]["name"], "article");
    assert_eq!(by_uuid["parameters"][0]["schema"]["type"], "string");
    assert_eq!(by_uuid["parameters"][0]["schema"]["format"], "uuid");

    // 4. `#[model(route_key = "slug")]` defaults to `string` and `:id` overrides back to `int64`
    let cat_default = &spec["paths"]["/api/categories/{blog_category}"]["get"];
    assert_eq!(cat_default["parameters"][0]["name"], "blog_category");
    assert_eq!(cat_default["parameters"][0]["schema"]["type"], "string");

    let cat_by_id = &spec["paths"]["/api/admin/categories/{blog_category}"]["get"];
    assert_eq!(cat_by_id["parameters"][0]["name"], "blog_category");
    assert_eq!(cat_by_id["parameters"][0]["schema"]["type"], "integer");
    assert_eq!(cat_by_id["parameters"][0]["schema"]["format"], "int64");

    // 5. Nested models: `{author}` (`int64`) + `{article:slug}` (`string`)
    let nested = &spec["paths"]["/api/authors/{author}/blog/{article}"]["get"];
    let nested_params = nested["parameters"].as_array().unwrap();
    let author_p = nested_params
        .iter()
        .find(|p| p["name"] == "author")
        .unwrap();
    let article_p = nested_params
        .iter()
        .find(|p| p["name"] == "article")
        .unwrap();
    assert_eq!(author_p["schema"]["type"], "integer");
    assert_eq!(article_p["schema"]["type"], "string");

    // 6. Direct model + named `Params<SortParam>`
    let comments = &spec["paths"]["/api/articles/{article}/comments/{sort}"]["get"];
    let comment_params = comments["parameters"].as_array().unwrap();
    let art_c = comment_params
        .iter()
        .find(|p| p["name"] == "article")
        .unwrap();
    let sort_c = comment_params.iter().find(|p| p["name"] == "sort").unwrap();
    assert_eq!(art_c["schema"]["type"], "integer");
    assert_eq!(sort_c["schema"]["type"], "string");

    // 7. Manual `RouteModel` with `#[openapi(model)]`
    let man_id = &spec["paths"]["/api/manual/{manual_model}"]["get"];
    assert_eq!(man_id["parameters"][0]["schema"]["type"], "integer");
    assert_eq!(man_id["parameters"][0]["schema"]["format"], "uint64");

    let man_slug = &spec["paths"]["/api/manual-slug/{manual_model}"]["get"];
    assert_eq!(man_slug["parameters"][0]["schema"]["type"], "string");
}

#[tokio::test]
async fn supports_builtin_extractors_and_responses() {
    use laravel::auth::{EmailVerification, MustVerifyEmail, Passwords, RememberToken};
    use laravel::axum::response::AppendHeaders;
    use laravel::http::{HeaderMap, header};
    use laravel::storage::FileResponse;
    use laravel::view::View;

    #[derive(Clone, Authenticatable, MustVerifyEmail)]
    #[allow(dead_code)]
    struct VerifiedUser {
        id: i64,
        email: String,
        email_verified_at: Option<Timestamp>,
        password: Option<PasswordHash>,
        remember_token: Option<RememberToken>,
    }

    async fn hybrid_feed(_user: Option<Authenticated<RunnerDto>>) -> Json<Vec<RunnerDto>> {
        Json(vec![])
    }

    async fn resend_verification(_verification: EmailVerification<VerifiedUser>) -> NoContent {
        NoContent
    }

    async fn forgot_password(_passwords: Passwords<RunnerDto>) -> NoContent {
        NoContent
    }

    async fn download_storage_file() -> laravel::Result<FileResponse> {
        laravel::storage::download("reports/monthly.pdf")
    }

    async fn render_blade_like_view() -> View {
        laravel::view("welcome", laravel::view::data! {})
    }

    async fn markdown_with_headers() -> ([(header::HeaderName, &'static str); 1], String) {
        ([(header::CONTENT_TYPE, "text/markdown")], "# Hello".into())
    }

    async fn status_headers_json() -> (
        StatusCode,
        [(header::HeaderName, &'static str); 1],
        Json<RunnerDto>,
    ) {
        (
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Json(RunnerDto {
                id: Uuid::nil(),
                name: "r1".into(),
                token_hash: String::new(),
                last_seen_at: None,
                created_at: Timestamp::now(),
            }),
        )
    }

    async fn header_map_json() -> (HeaderMap, Json<RunnerDto>) {
        (
            HeaderMap::new(),
            Json(RunnerDto {
                id: Uuid::nil(),
                name: "r2".into(),
                token_hash: String::new(),
                last_seen_at: None,
                created_at: Timestamp::now(),
            }),
        )
    }

    async fn status_header_map_created() -> (StatusCode, HeaderMap, Created<RunnerDto>) {
        (
            StatusCode::CREATED,
            HeaderMap::new(),
            Created(RunnerDto {
                id: Uuid::nil(),
                name: "r3".into(),
                token_hash: String::new(),
                last_seen_at: None,
                created_at: Timestamp::now(),
            }),
        )
    }

    async fn append_headers_no_content() -> (
        AppendHeaders<[(header::HeaderName, &'static str); 1]>,
        NoContent,
    ) {
        (AppendHeaders([(header::SET_COOKIE, "a=1")]), NoContent)
    }

    async fn status_append_headers_json() -> (
        StatusCode,
        AppendHeaders<[(header::HeaderName, &'static str); 1]>,
        Json<RunnerDto>,
    ) {
        (
            StatusCode::OK,
            AppendHeaders([(header::VARY, "Accept")]),
            Json(RunnerDto {
                id: Uuid::nil(),
                name: "r4".into(),
                token_hash: String::new(),
                last_seen_at: None,
                created_at: Timestamp::now(),
            }),
        )
    }

    async fn status_and_headers_only() -> (StatusCode, [(header::HeaderName, &'static str); 1]) {
        (
            StatusCode::NO_CONTENT,
            [(header::CACHE_CONTROL, "no-store")],
        )
    }

    async fn status_and_header_map_only() -> (StatusCode, HeaderMap) {
        (StatusCode::ACCEPTED, HeaderMap::new())
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Built-ins API")
                .security_scheme("BearerAuth", SecurityScheme::bearer("API token"))
                .default_auth_security("BearerAuth");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.get("/feed", hybrid_feed);
                    route.post("/email/verification-notification", resend_verification);
                    route.post("/forgot-password", forgot_password);
                    route.get("/reports/monthly", download_storage_file);
                    route.get("/welcome", render_blade_like_view);
                    route.get("/docs/readme", markdown_with_headers);
                    route.get("/runners/cached", status_headers_json);
                    route.get("/runners/headermap", header_map_json);
                    route.post("/runners/headermap", status_header_map_created);
                    route.post("/sessions/cookie", append_headers_no_content);
                    route.get("/runners/vary", status_append_headers_json);
                    route.post("/ping/headers", status_and_headers_only);
                    route.post("/ping/headermap", status_and_header_map_only);
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // Option<Authenticated<U>> must NOT require auth or add a 401 response
    let feed = &spec["paths"]["/api/feed"]["get"];
    assert!(feed["security"].is_null());
    assert!(feed["responses"]["401"].is_null());
    assert_eq!(
        feed["responses"]["200"]["content"]["application/json"]["schema"]["type"],
        "array"
    );

    // EmailVerification<U> & Passwords<U>
    assert_eq!(
        spec["paths"]["/api/email/verification-notification"]["post"]["responses"]["204"]["description"],
        "No Content"
    );
    assert_eq!(
        spec["paths"]["/api/forgot-password"]["post"]["responses"]["204"]["description"],
        "No Content"
    );

    // FileResponse (OpenAPI 3.1.0 `contentMediaType` instead of deprecated 3.0 `format: "binary"`)
    let report = &spec["paths"]["/api/reports/monthly"]["get"]["responses"]["200"];
    assert_eq!(
        report["content"]["application/octet-stream"]["schema"],
        serde_json::json!({
            "type": "string",
            "contentMediaType": "application/octet-stream"
        })
    );

    // View
    let view_resp = &spec["paths"]["/api/welcome"]["get"]["responses"]["200"];
    assert_eq!(
        view_resp["content"]["text/html"]["schema"]["type"],
        "string"
    );

    // Tuple responses with headers
    assert_eq!(
        spec["paths"]["/api/docs/readme"]["get"]["responses"]["200"]["content"]["text/plain"]["schema"]
            ["type"],
        "string"
    );
    assert_eq!(
        spec["paths"]["/api/runners/cached"]["get"]["responses"]["200"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/RunnerDto"
    );
    assert_eq!(
        spec["paths"]["/api/runners/headermap"]["get"]["responses"]["200"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/RunnerDto"
    );
    assert_eq!(
        spec["paths"]["/api/runners/headermap"]["post"]["responses"]["201"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/RunnerDto"
    );
    assert_eq!(
        spec["paths"]["/api/sessions/cookie"]["post"]["responses"]["204"]["description"],
        "No Content"
    );
    assert_eq!(
        spec["paths"]["/api/runners/vary"]["get"]["responses"]["200"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/RunnerDto"
    );
    assert_eq!(
        spec["paths"]["/api/ping/headers"]["post"]["responses"]["200"]["description"],
        "Response"
    );
    assert_eq!(
        spec["paths"]["/api/ping/headermap"]["post"]["responses"]["200"]["description"],
        "Response"
    );
}

#[tokio::test]
async fn supports_stateless_guard_chains_session_fallback_and_optional_auth() {
    use laravel::auth::AuthenticateVia;

    #[derive(Default)]
    struct DeviceTokens;

    impl RequestGuard for DeviceTokens {
        type User = RunnerDto;

        async fn user(&self, _request: &mut Request) -> laravel::Result<Option<RunnerDto>> {
            Ok(None)
        }
    }

    #[derive(Default)]
    struct UnregisteredGuard;

    impl RequestGuard for UnregisteredGuard {
        type User = RunnerDto;

        async fn user(&self, _request: &mut Request) -> laravel::Result<Option<RunnerDto>> {
            Ok(None)
        }
    }

    async fn optional_feed(_user: Option<Authenticated<RunnerDto>>) -> &'static str {
        "feed"
    }

    async fn strict_handler(_user: Authenticated<RunnerDto>) -> &'static str {
        "strict"
    }

    async fn plain_handler() -> &'static str {
        "ok"
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Guard Chains API")
                .security_for_guard::<RunnerTokens>(
                    "BearerAuth",
                    SecurityScheme::bearer("API bearer token"),
                )
                .security_for_guard::<DeviceTokens>(
                    "DeviceKey",
                    SecurityScheme::api_key_header("x-device-key", "Device token"),
                )
                .security_for_session(
                    "SessionCookie",
                    SecurityScheme::api_key_cookie("laravel_session", "Session cookie"),
                )
                .default_auth_security("BearerAuth");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                // 1. Single required guard — must NOT accidentally match session_security (`Authenticate`)
                route
                    .openapi()
                    .middleware(Authenticate::via::<RunnerTokens>())
                    .group(|route| {
                        route.get("/single", plain_handler);
                    });

                // 2. Fallback guard chain: `.or::<DeviceTokens>()` -> OR security + 401
                route
                    .openapi()
                    .middleware(Authenticate::via::<RunnerTokens>().or::<DeviceTokens>())
                    .group(|route| {
                        route.get("/fallback", plain_handler);
                    });

                // 3. Guard chain with `.or_session()` -> includes SessionCookie + 401
                route
                    .openapi()
                    .middleware(
                        Authenticate::via::<RunnerTokens>()
                            .or::<DeviceTokens>()
                            .or_session(),
                    )
                    .group(|route| {
                        route.get("/with-session", plain_handler);
                    });

                // 4. Full optional chain: `.or::<DeviceTokens>().or_session().optional()`
                //    -> OR security including `{}` and NO mandatory 401
                route
                    .openapi()
                    .middleware(
                        Authenticate::via::<RunnerTokens>()
                            .or::<DeviceTokens>()
                            .or_session()
                            .optional(),
                    )
                    .group(|route| {
                        route.get("/optional-chain", optional_feed);
                        // Handler taking non-optional `Authenticated<U>` still requires auth + 401
                        route.get("/optional-chain-strict-handler", strict_handler);
                        // Route opting out via `without_middleware` drops the guard chain
                        route
                            .get("/optional-chain-excluded", plain_handler)
                            .without_middleware::<AuthenticateVia<RunnerTokens>>();
                    });

                // 5. Route-level `.middleware(Authenticate::via::<RunnerTokens>().optional())`
                route.openapi().group(|route| {
                    route
                        .get("/route-optional", optional_feed)
                        .middleware(Authenticate::via::<RunnerTokens>().optional());

                    // 6. Unregistered guard inspected directly via `.authenticate(...)`
                    route
                        .get("/unregistered-optional", optional_feed)
                        .authenticate(Authenticate::via::<UnregisteredGuard>().optional());

                    // 7. Manual optional security via `SecurityRequirement::anonymous()`
                    route
                        .get("/manual-optional", optional_feed)
                        .security("BearerAuth")
                        .security(SecurityRequirement::anonymous());
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // 1. Plain Authenticate::via::<RunnerTokens>() does NOT match Authenticate (`SessionCookie`)
    let single = &spec["paths"]["/api/single"]["get"];
    assert_eq!(
        single["security"],
        serde_json::json!([{ "BearerAuth": [] }])
    );
    assert!(single["responses"]["401"].is_object());

    // 2. `.or::<DeviceTokens>()` emits both guards with OR semantics + 401
    let fallback = &spec["paths"]["/api/fallback"]["get"];
    assert_eq!(
        fallback["security"],
        serde_json::json!([{ "BearerAuth": [] }, { "DeviceKey": [] }])
    );
    assert!(fallback["responses"]["401"].is_object());

    // 3. `.or::<DeviceTokens>().or_session()` includes SessionCookie + 401
    let with_session = &spec["paths"]["/api/with-session"]["get"];
    assert_eq!(
        with_session["security"],
        serde_json::json!([
            { "BearerAuth": [] },
            { "DeviceKey": [] },
            { "SessionCookie": [] }
        ])
    );
    assert!(with_session["responses"]["401"].is_object());

    // 4. `.or::<DeviceTokens>().or_session().optional()` emits `{}` and NO mandatory 401
    let opt_chain = &spec["paths"]["/api/optional-chain"]["get"];
    assert_eq!(
        opt_chain["security"],
        serde_json::json!([
            { "BearerAuth": [] },
            { "DeviceKey": [] },
            { "SessionCookie": [] },
            {}
        ])
    );
    assert!(opt_chain["responses"]["401"].is_null());

    // Strict `Authenticated<U>` handler overrides optionality -> no `{}` and keeps 401
    let opt_strict = &spec["paths"]["/api/optional-chain-strict-handler"]["get"];
    assert_eq!(
        opt_strict["security"],
        serde_json::json!([
            { "BearerAuth": [] },
            { "DeviceKey": [] },
            { "SessionCookie": [] }
        ])
    );
    assert!(opt_strict["responses"]["401"].is_object());

    // `without_middleware::<AuthenticateVia<RunnerTokens>>()` removes the chain cleanly
    let excluded = &spec["paths"]["/api/optional-chain-excluded"]["get"];
    assert!(excluded["security"].is_null());
    assert!(excluded["responses"]["401"].is_null());

    // 5. Route-level `.middleware(Authenticate::via::<RunnerTokens>().optional())`
    let route_opt = &spec["paths"]["/api/route-optional"]["get"];
    assert_eq!(
        route_opt["security"],
        serde_json::json!([{ "BearerAuth": [] }, {}])
    );
    assert!(route_opt["responses"]["401"].is_null());

    // 6. Unregistered guard via `.authenticate(...)` falls back to `default_auth_security` + `{}` without 401
    let unreg_opt = &spec["paths"]["/api/unregistered-optional"]["get"];
    assert_eq!(
        unreg_opt["security"],
        serde_json::json!([{ "BearerAuth": [] }, {}])
    );
    assert!(unreg_opt["responses"]["401"].is_null());

    // 7. Manual `SecurityRequirement::anonymous()` -> `[{ "BearerAuth": [] }, {}]` without 401
    let manual_opt = &spec["paths"]["/api/manual-optional"]["get"];
    assert_eq!(
        manual_opt["security"],
        serde_json::json!([{ "BearerAuth": [] }, {}])
    );
    assert!(manual_opt["responses"]["401"].is_null());
}

#[tokio::test]
async fn supports_openapi_resource_routes_and_modifiers() {
    use laravel::auth::AuthenticateVia;
    use laravel::routing::Action;

    #[allow(clippy::unused_async)]
    mod fixtures {
        use laravel::http::{Created, Json, NoContent};
        use laravel::model::model;
        use laravel::routing::Params;
        use laravel::str::Uuid;
        use laravel::validation::Valid;
        use laravel_rust_openapi_doc::OpenApiSchema;

        #[model]
        #[derive(OpenApiSchema)]
        pub struct Photo {
            pub id: i64,
            pub title: String,
        }

        impl Photo {
            pub fn from_id(id: i64) -> Self {
                Self {
                    id,
                    title: "demo".into(),
                    __connection: laravel::model::__Connection::default(),
                }
            }
        }

        #[laravel::input]
        #[derive(OpenApiSchema)]
        #[validate(anyone)]
        pub struct PhotoInput {
            #[validate(required, max_length(120))]
            pub title: String,
        }

        pub mod photos {
            use super::*;

            pub async fn index() -> Json<Vec<Photo>> {
                Json(vec![])
            }

            pub async fn store(Valid(_input): Valid<PhotoInput>) -> Created<Photo> {
                Created(Photo::from_id(1))
            }

            pub async fn show(photo: Photo) -> Json<Photo> {
                Json(photo)
            }

            pub async fn update(photo: Photo, Valid(_input): Valid<PhotoInput>) -> Json<Photo> {
                Json(photo)
            }

            pub async fn destroy(_photo: Photo) -> NoContent {
                NoContent
            }

            pub mod comments {
                use super::*;

                pub async fn index(Params(_photo): Params<i64>) -> Json<Vec<String>> {
                    Json(vec![])
                }

                pub async fn store(Params(_photo): Params<i64>) -> Created<String> {
                    Created("ok".into())
                }

                pub async fn show(Params(_comment): Params<i64>) -> Json<String> {
                    Json("ok".into())
                }

                pub async fn edit(Params(_comment): Params<i64>) -> &'static str {
                    "edit"
                }

                pub async fn destroy(Params(_comment): Params<i64>) -> NoContent {
                    NoContent
                }
            }
        }

        pub mod invoices {
            use super::*;

            pub async fn index() -> Json<Vec<String>> {
                Json(vec![])
            }

            pub async fn show(Params(_invoice): Params<u64>) -> Json<String> {
                Json("inv".into())
            }

            #[allow(dead_code)]
            pub async fn store() -> NoContent {
                NoContent
            }

            #[allow(dead_code)]
            pub async fn destroy(Params(_invoice): Params<u64>) -> NoContent {
                NoContent
            }
        }

        pub mod profile {
            use super::*;

            pub async fn show() -> &'static str {
                "profile"
            }

            pub async fn edit() -> &'static str {
                "edit-profile"
            }

            pub async fn update() -> NoContent {
                NoContent
            }

            pub async fn destroy() -> NoContent {
                NoContent
            }
        }

        pub mod custom_users {
            use super::*;

            pub async fn index() -> &'static str {
                "list"
            }

            pub async fn show(Params(_member_id): Params<Uuid>) -> &'static str {
                "one"
            }
        }
    }

    use fixtures::{custom_users, invoices, photos, profile};

    async fn list_custom_items() -> Json<Vec<String>> {
        Json(vec![])
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Resources API")
                .security_for_guard::<RunnerTokens>(
                    "BearerAuth",
                    SecurityScheme::bearer("API bearer token"),
                );
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    // 1. Auto-discovered CRUD resource with direct `#[model]` binding,
                    //    `middleware_for`, optional auth chain, and tags.
                    openapi_resource!(photos)
                        .tag("Photos")
                        .middleware_for(
                            [Action::Store, Action::Update, Action::Destroy],
                            Authenticate::via::<RunnerTokens>(),
                        )
                        .middleware_for(
                            Action::Index,
                            Authenticate::via::<RunnerTokens>().optional(),
                        );

                    // 2. Explicit action subset (`invoices::{index, show}`)
                    openapi_resource!(invoices::{index, show}).tag("Invoices");

                    // 3. Shallow nested resource + `.except(Action::Edit)`
                    openapi_resource!(photos::comments)
                        .shallow()
                        .except(Action::Edit);

                    // 4. Single resource (`.single()`)
                    openapi_resource!(profile).single();

                    // 5. Explicit router name + `.name(...)` + `.parameters(...)` + `.only(...)`
                    let api = route;
                    openapi_resource!(api, custom_users)
                        .name("members")
                        .parameters([("members", "member_id")])
                        .only(Action::Show);

                    // 6. Manual `OpenApiResource::new()`
                    api.resource(
                        "custom-items",
                        OpenApiResource::new().index(list_custom_items),
                    );
                });

                // 7. Protected group with `without_middleware_for` opting `show` out
                route
                    .prefix("/protected")
                    .openapi()
                    .middleware(Authenticate::via::<RunnerTokens>())
                    .group(|route| {
                        openapi_resource!(invoices::{index, show})
                            .without_middleware_for::<AuthenticateVia<RunnerTokens>>(Action::Show);
                    });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // 1. `photos` resource
    let photos_index = &spec["paths"]["/api/photos"]["get"];
    assert_eq!(photos_index["tags"], serde_json::json!(["Photos"]));
    assert_eq!(
        photos_index["security"],
        serde_json::json!([{ "BearerAuth": [] }, {}])
    );
    assert!(photos_index["responses"]["401"].is_null());

    let photos_store = &spec["paths"]["/api/photos"]["post"];
    assert_eq!(
        photos_store["security"],
        serde_json::json!([{ "BearerAuth": [] }])
    );
    assert!(photos_store["responses"]["201"].is_object());
    assert!(photos_store["responses"]["401"].is_object());
    assert!(photos_store["responses"]["422"].is_object());

    let photos_show = &spec["paths"]["/api/photos/{photo}"]["get"];
    assert_eq!(photos_show["parameters"][0]["name"], "photo");
    assert_eq!(photos_show["parameters"][0]["schema"]["type"], "integer");
    assert_eq!(photos_show["parameters"][0]["schema"]["format"], "int64");
    assert!(photos_show["responses"]["404"].is_object());
    assert!(photos_show["security"].is_null());

    // Update exposes BOTH PUT and PATCH with distinct operationIds
    let photos_put = &spec["paths"]["/api/photos/{photo}"]["put"];
    let photos_patch = &spec["paths"]["/api/photos/{photo}"]["patch"];
    assert!(photos_put.is_object());
    assert!(photos_patch.is_object());
    assert_ne!(photos_put["operationId"], photos_patch["operationId"]);
    assert_eq!(
        photos_put["security"],
        serde_json::json!([{ "BearerAuth": [] }])
    );
    assert_eq!(
        photos_patch["security"],
        serde_json::json!([{ "BearerAuth": [] }])
    );

    let photos_destroy = &spec["paths"]["/api/photos/{photo}"]["delete"];
    assert!(photos_destroy["responses"]["204"].is_object());
    assert_eq!(
        photos_destroy["security"],
        serde_json::json!([{ "BearerAuth": [] }])
    );

    // Absent `create` and `edit` actions were skipped
    assert!(spec["paths"]["/api/photos/create"].is_null());
    assert!(spec["paths"]["/api/photos/{photo}/edit"].is_null());

    // 2. `invoices::{index, show}`
    assert!(spec["paths"]["/api/invoices"]["get"].is_object());
    assert!(spec["paths"]["/api/invoices"]["post"].is_null());
    assert!(spec["paths"]["/api/invoices/{invoice}"]["get"].is_object());
    assert!(spec["paths"]["/api/invoices/{invoice}"]["delete"].is_null());

    // 3. `photos::comments` shallow + `.except(Action::Edit)`
    assert!(spec["paths"]["/api/photos/{photo}/comments"]["get"].is_object());
    assert!(spec["paths"]["/api/photos/{photo}/comments"]["post"].is_object());
    assert!(spec["paths"]["/api/comments/{comment}"]["get"].is_object());
    assert!(spec["paths"]["/api/comments/{comment}"]["delete"].is_object());
    assert!(spec["paths"]["/api/comments/{comment}/edit"].is_null());
    assert!(spec["paths"]["/api/photos/{photo}/comments/{comment}"].is_null());

    // 4. `profile` single resource
    assert!(spec["paths"]["/api/profile"]["get"].is_object());
    assert!(spec["paths"]["/api/profile/edit"]["get"].is_object());
    assert!(spec["paths"]["/api/profile"]["put"].is_object());
    assert!(spec["paths"]["/api/profile"]["patch"].is_object());
    assert!(spec["paths"]["/api/profile"]["delete"].is_object());

    // 5. Custom `.name("members").parameters([("members", "member_id")]).only(Action::Show)`
    assert!(spec["paths"]["/api/members"].is_null());
    let member_show = &spec["paths"]["/api/members/{member_id}"]["get"];
    assert_eq!(member_show["parameters"][0]["name"], "member_id");
    assert_eq!(member_show["parameters"][0]["schema"]["format"], "uuid");

    // 6. Manual `OpenApiResource::new()`
    assert!(spec["paths"]["/api/custom-items"]["get"].is_object());

    // 7. `without_middleware_for` opts `show` out of group auth while keeping `index` protected
    let prot_index = &spec["paths"]["/api/protected/invoices"]["get"];
    assert_eq!(
        prot_index["security"],
        serde_json::json!([{ "BearerAuth": [] }])
    );
    assert!(prot_index["responses"]["401"].is_object());

    let prot_show = &spec["paths"]["/api/protected/invoices/{invoice}"]["get"];
    assert!(prot_show["security"].is_null());
    assert!(prot_show["responses"]["401"].is_null());
}

#[tokio::test]
async fn supports_container_validate_auth_and_authorization_inference() {
    use laravel::auth::policy;
    use laravel::validation::{Rules, ValidRequest};

    pub struct PostPolicy;

    #[policy]
    impl PostPolicy {
        pub fn update(_user: &RunnerDto, _post: &PostModel) -> bool {
            true
        }
    }

    #[laravel::input]
    #[derive(OpenApiSchema)]
    #[validate(form = "profile", authenticated, rules = Self::extra_rules)]
    struct EditProfileInput {
        #[validate(required, max_length(120))]
        name: String,
    }

    impl EditProfileInput {
        #[allow(clippy::unused_async)]
        async fn extra_rules(&self, _request: &Request, rules: Rules) -> laravel::Result<Rules> {
            Ok(rules)
        }
    }

    #[laravel::input]
    #[derive(OpenApiSchema)]
    #[validate(authorize(PostPolicy::update, route("post")))]
    struct UpdatePostInput {
        #[validate(required, max_length(200))]
        title: String,
    }

    #[laravel::input]
    #[derive(OpenApiSchema)]
    #[validate(anyone)]
    struct PublicContactInput {
        #[validate(required)]
        message: String,
    }

    async fn edit_profile(Valid(_input): Valid<EditProfileInput>) -> NoContent {
        NoContent
    }

    async fn edit_profile_request(_req: ValidRequest<EditProfileInput>) -> NoContent {
        NoContent
    }

    async fn update_post(
        Bound(_post): Bound<PostModel>,
        Valid(_input): Valid<UpdatePostInput>,
    ) -> NoContent {
        NoContent
    }

    #[openapi(response(status = 403, description = "Only the author may edit this post"))]
    async fn update_post_custom_403(
        Bound(_post): Bound<PostModel>,
        _req: ValidRequest<UpdatePostInput>,
    ) -> NoContent {
        NoContent
    }

    async fn submit_contact(Valid(_input): Valid<PublicContactInput>) -> NoContent {
        NoContent
    }

    const {
        assert!(EditProfileInput::REQUIRES_AUTH);
        assert!(!EditProfileInput::REQUIRES_AUTHORIZATION);
        assert!(!UpdatePostInput::REQUIRES_AUTH);
        assert!(UpdatePostInput::REQUIRES_AUTHORIZATION);
        assert!(!PublicContactInput::REQUIRES_AUTH);
        assert!(!PublicContactInput::REQUIRES_AUTHORIZATION);
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Input Auth API")
                .security_for_guard::<RunnerTokens>(
                    "BearerAuth",
                    SecurityScheme::bearer("API bearer token"),
                )
                .default_auth_security("BearerAuth");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.patch("/profile", edit_profile);
                    route.put("/profile", edit_profile_request);
                    route
                        .patch("/profile-opt-mw", edit_profile)
                        .middleware(Authenticate::via::<RunnerTokens>().optional());
                    route.patch("/posts/{post}", update_post);
                    route.put("/posts/{post}", update_post_custom_403);
                    route.post("/contact", submit_contact);
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // 1. `#[validate(authenticated)]` with `Valid<T>` -> requires auth + 401 (no 403)
    let profile_patch = &spec["paths"]["/api/profile"]["patch"];
    assert_eq!(
        profile_patch["security"],
        serde_json::json!([{ "BearerAuth": [] }])
    );
    assert_eq!(
        profile_patch["responses"]["401"]["description"],
        "Unauthenticated"
    );
    assert!(profile_patch["responses"]["403"].is_null());
    assert!(profile_patch["responses"]["422"].is_object());

    // 2. `#[validate(authenticated)]` with `ValidRequest<T>` -> same
    let profile_put = &spec["paths"]["/api/profile"]["put"];
    assert_eq!(
        profile_put["security"],
        serde_json::json!([{ "BearerAuth": [] }])
    );
    assert_eq!(
        profile_put["responses"]["401"]["description"],
        "Unauthenticated"
    );
    assert!(profile_put["responses"]["403"].is_null());

    // 3. `#[validate(authenticated)]` overrides `.optional()` middleware -> no `{}` and keeps 401
    let profile_opt = &spec["paths"]["/api/profile-opt-mw"]["patch"];
    assert_eq!(
        profile_opt["security"],
        serde_json::json!([{ "BearerAuth": [] }])
    );
    assert_eq!(
        profile_opt["responses"]["401"]["description"],
        "Unauthenticated"
    );

    // 4. `#[validate(authorize(...))]` with `Valid<T>` -> infers 403 Forbidden (without forcing 401)
    let post_patch = &spec["paths"]["/api/posts/{post}"]["patch"];
    assert_eq!(post_patch["responses"]["403"]["description"], "Forbidden");
    assert!(post_patch["responses"]["401"].is_null());
    assert!(post_patch["security"].is_null());
    assert!(post_patch["responses"]["404"].is_object());
    assert!(post_patch["responses"]["422"].is_object());

    // 5. `#[validate(authorize(...))]` with `ValidRequest<T>` + explicit `#[openapi(response(status = 403, ...))]` override
    let post_put = &spec["paths"]["/api/posts/{post}"]["put"];
    assert_eq!(
        post_put["responses"]["403"]["description"],
        "Only the author may edit this post"
    );

    // 6. `#[validate(anyone)]` -> neither 401 nor 403 nor security
    let contact = &spec["paths"]["/api/contact"]["post"];
    assert!(contact["security"].is_null());
    assert!(contact["responses"]["401"].is_null());
    assert!(contact["responses"]["403"].is_null());
    assert!(contact["responses"]["422"].is_object());
}

#[tokio::test]
async fn supports_builtin_middleware_and_precognition_inference() {
    use laravel::auth::RequireVerifiedEmail;
    use laravel::feature::{RequireFeature, flag};
    use laravel::http::middleware::{
        LimitBody, LimitUploads, Throttle, Timeout, ValidateSignature,
    };
    use laravel::time::ToSpan;

    #[flag]
    fn beta_api() -> bool {
        true
    }

    #[laravel::input]
    #[derive(OpenApiSchema)]
    #[validate(anyone)]
    struct SignupInput {
        #[validate(required, email)]
        email: String,
    }

    async fn ok_handler() -> &'static str {
        "ok"
    }

    async fn signup_handler(Valid(_input): Valid<SignupInput>) -> Created<RunnerDto> {
        Created(RunnerDto {
            id: Uuid::nil(),
            name: "n".into(),
            token_hash: String::new(),
            last_seen_at: None,
            created_at: Timestamp::now(),
        })
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Middleware Inference API")
                .security_for_guard::<RunnerTokens>(
                    "BearerAuth",
                    SecurityScheme::bearer("API token"),
                );
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    // 1. Throttle (+ auth so 401 also receives rate-limit headers)
                    route
                        .get("/throttled", ok_handler)
                        .middleware(Authenticate::via::<RunnerTokens>())
                        .middleware(Throttle::per_minute(60));

                    // Throttle with explicit 429 override
                    route
                        .get("/throttled-custom", ok_handler)
                        .middleware(Throttle::per_minute(10))
                        .response(
                            "429",
                            laravel_rust_openapi_doc::ResponseSpec::empty("Slow down"),
                        );

                    // 2. RequireVerifiedEmail
                    route
                        .get("/verified-only", ok_handler)
                        .middleware(RequireVerifiedEmail);

                    // 3. ValidateSignature & ValidateSignature::ignore(...)
                    route
                        .get("/unsubscribe/{user}", ok_handler)
                        .middleware(ValidateSignature);
                    route
                        .get("/promo/{user}", ok_handler)
                        .middleware(ValidateSignature::ignore(["utm_source"]));

                    // 4. LimitBody & LimitUploads (and ::none() opt-outs)
                    route
                        .post("/imports", ok_handler)
                        .middleware(LimitBody::megabytes(10));
                    route
                        .post("/videos", ok_handler)
                        .middleware(LimitUploads::megabytes(500));
                    route
                        .post("/unlimited-stream", ok_handler)
                        .middleware(LimitBody::none())
                        .middleware(LimitUploads::none());

                    // 5. Timeout (and Timeout::none() opt-out)
                    route
                        .get("/reports/export", ok_handler)
                        .middleware(Timeout::after(2.minutes()));
                    route
                        .get("/long-poll", ok_handler)
                        .middleware(Timeout::none());

                    // 6. RequireFeature
                    route
                        .get("/beta", ok_handler)
                        .middleware(RequireFeature::new(beta_api));

                    // 7. Route-level `.precognitive()`
                    route.post("/signup", signup_handler).precognitive();
                });

                // Group-level native `.precognitive().openapi()`
                route.precognitive().openapi().group(|route| {
                    route.post("/signup-group", signup_handler);
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // 1. Throttle
    let throttled = &spec["paths"]["/api/throttled"]["get"];
    assert_eq!(
        throttled["responses"]["429"]["description"],
        "Too Many Requests"
    );
    assert_eq!(
        throttled["responses"]["429"]["headers"]["Retry-After"]["schema"]["type"],
        "integer"
    );
    assert_eq!(
        throttled["responses"]["429"]["headers"]["X-RateLimit-Limit"]["schema"]["type"],
        "integer"
    );
    assert_eq!(
        throttled["responses"]["429"]["headers"]["X-RateLimit-Remaining"]["schema"]["type"],
        "integer"
    );
    assert_eq!(
        throttled["responses"]["200"]["headers"]["X-RateLimit-Limit"]["schema"]["type"],
        "integer"
    );
    assert_eq!(
        throttled["responses"]["200"]["headers"]["X-RateLimit-Remaining"]["schema"]["type"],
        "integer"
    );
    assert_eq!(
        throttled["responses"]["401"]["headers"]["X-RateLimit-Limit"]["schema"]["type"],
        "integer"
    );

    // Explicit 429 override preserved while still getting X-RateLimit headers
    let custom_429 = &spec["paths"]["/api/throttled-custom"]["get"]["responses"]["429"];
    assert_eq!(custom_429["description"], "Slow down");
    assert_eq!(
        custom_429["headers"]["X-RateLimit-Limit"]["schema"]["type"],
        "integer"
    );

    // 2. RequireVerifiedEmail
    assert_eq!(
        spec["paths"]["/api/verified-only"]["get"]["responses"]["403"]["description"],
        "Email address is not verified"
    );

    // 3. ValidateSignature & ValidateSignatureIgnoring
    for path in ["/api/unsubscribe/{user}", "/api/promo/{user}"] {
        let op = &spec["paths"][path]["get"];
        assert_eq!(
            op["responses"]["403"]["description"],
            "Invalid or expired signature"
        );
        let params = op["parameters"].as_array().unwrap();
        let sig = params
            .iter()
            .find(|p| p["name"] == "signature" && p["in"] == "query")
            .expect("signature query param");
        assert_eq!(sig["required"], true);
        assert_eq!(sig["schema"]["type"], "string");
        let exp = params
            .iter()
            .find(|p| p["name"] == "expires" && p["in"] == "query")
            .expect("expires query param");
        assert_eq!(exp["required"], false);
        assert_eq!(exp["schema"]["type"], "integer");
        assert_eq!(exp["schema"]["format"], "int64");
    }

    // 4. LimitBody / LimitUploads & ::none()
    assert_eq!(
        spec["paths"]["/api/imports"]["post"]["responses"]["413"]["description"],
        "Content Too Large"
    );
    assert_eq!(
        spec["paths"]["/api/videos"]["post"]["responses"]["413"]["description"],
        "Content Too Large"
    );
    assert!(spec["paths"]["/api/unlimited-stream"]["post"]["responses"]["413"].is_null());

    // 5. Timeout & Timeout::none()
    assert_eq!(
        spec["paths"]["/api/reports/export"]["get"]["responses"]["503"]["description"],
        "Service Unavailable"
    );
    assert!(spec["paths"]["/api/long-poll"]["get"]["responses"]["503"].is_null());

    // 6. RequireFeature
    assert_eq!(
        spec["paths"]["/api/beta"]["get"]["responses"]["400"]["description"],
        "Required feature is not active"
    );

    // 7. Precognition (both route-level and native group-level)
    for path in ["/api/signup", "/api/signup-group"] {
        let op = &spec["paths"][path]["post"];
        let params = op["parameters"].as_array().unwrap();
        let precog = params
            .iter()
            .find(|p| p["name"] == "Precognition" && p["in"] == "header")
            .expect("Precognition header param");
        assert_eq!(precog["required"], false);
        assert_eq!(precog["schema"]["enum"], serde_json::json!(["true"]));

        let validate_only = params
            .iter()
            .find(|p| p["name"] == "Precognition-Validate-Only" && p["in"] == "header")
            .expect("Precognition-Validate-Only header param");
        assert_eq!(validate_only["required"], false);
        assert_eq!(validate_only["schema"]["type"], "string");

        assert_eq!(
            op["responses"]["204"]["description"],
            "Precognition validation passed"
        );
        assert_eq!(
            op["responses"]["204"]["headers"]["Precognition-Success"]["schema"]["enum"],
            serde_json::json!(["true"])
        );
        // Original 201 Created response is still present alongside Precognition 204
        assert!(op["responses"]["201"].is_object());
    }
}

#[tokio::test]
async fn supports_all_laravel_validate_rules_each_label_and_transform() {
    use std::collections::HashMap;

    #[laravel::input]
    #[derive(OpenApiSchema)]
    #[validate(anyone)]
    struct FileValidationInput {
        #[validate(
            file,
            image,
            extensions("jpg", "png"),
            min_kilobytes(10),
            max_kilobytes(5120)
        )]
        photo: UploadedFile,
        #[validate(file, mimes("application/pdf"))]
        contract: UploadedFile,
    }

    #[laravel::input]
    #[derive(OpenApiSchema)]
    #[validate(anyone)]
    struct RichValidationInput {
        // Metadata: label + transform
        #[transform(lowercase)]
        #[validate(required, email, label = "primary email")]
        email: String,
        #[transform(uppercase)]
        #[validate(required, ascii, alpha)]
        country_code: String,

        // Text / Digits / Formats
        #[validate(required, digits_between(4, 6))]
        pin: String,
        #[validate(starts_with("proj_", "app_"), ends_with("_v1", "_v2"))]
        prefixed: Option<String>,
        #[validate(doesnt_start_with("sys_"), doesnt_end_with("_tmp"))]
        safe_name: Option<String>,
        #[validate(same(email))]
        email_copy: Option<String>,
        #[validate(different(email))]
        backup_email: Option<String>,
        #[validate(mac_address)]
        mac: Option<String>,
        #[validate(json)]
        raw_json: Option<String>,
        #[validate(not_regex(r"\Aadmin"))]
        handle: Option<String>,
        #[validate(url("https", "wss"))]
        endpoint: Option<String>,
        #[validate(uuid(7))]
        event_id: Option<String>,

        // Numbers
        #[validate(decimal(2))]
        price: f64,
        #[validate(decimal(2, 4))]
        rate: f64,
        min_budget: f64,
        #[validate(gt(min_budget))]
        max_budget: f64,
        #[validate(gte(min_budget), lte(max_budget))]
        target_budget: f64,
        #[validate(lt(max_budget))]
        warn_budget: f64,

        // Dates / Times
        #[validate(date_format("%Y-%m-%d"))]
        start_date: String,
        #[validate(after(start_date), after_today)]
        end_date: String,
        #[validate(after_or_equal(start_date), today_or_after)]
        publish_date: String,
        #[validate(before(end_date), before_today)]
        birth_date: String,
        #[validate(before_or_equal(end_date), today_or_before)]
        cutoff_date: String,
        #[validate(date_equals(start_date))]
        mirror_date: String,
        #[validate(timezone)]
        tz: String,

        // Presence
        #[validate(filled)]
        nickname: Sometimes<String>,
        #[validate(present)]
        meta: Option<String>,
        #[validate(missing)]
        honeypot: Option<String>,
        #[validate(prohibited)]
        legacy_field: Option<String>,

        // Lists & Maps
        #[validate(
            list,
            contains(["rust", "laravel"]),
            doesnt_contain(["spam"]),
            each(max_length(50), ascii, alpha_dash).label("tag")
        )]
        tags: Vec<String>,
        #[validate(
            allowed_keys("en", "es", "fr"),
            required_keys("en"),
            each(min_length(1), max_length(200)).label("translation")
        )]
        translations: HashMap<String, String>,

        // Conditional rules
        plan: String,
        terms_accepted: bool,
        #[validate(required_if(plan, "enterprise"), required_unless(plan, "free"))]
        company: Option<String>,
        #[validate(required_if_accepted(terms_accepted))]
        signature_name: Option<String>,
        #[validate(required_if_declined(terms_accepted))]
        decline_reason: Option<String>,
        #[validate(required_with(company), required_with_all(company, signature_name))]
        billing_contact: Option<String>,
        #[validate(
            required_without(company),
            required_without_all(company, billing_contact)
        )]
        personal_id: Option<String>,
        #[validate(
            prohibited_if(plan, "free"),
            prohibited_unless(plan, "enterprise"),
            prohibited_if_accepted(terms_accepted),
            prohibited_if_declined(terms_accepted),
            prohibits(personal_id)
        )]
        vat_number: Option<String>,
        #[validate(
            present_if(plan, "enterprise"),
            present_unless(plan, "free"),
            present_with(company),
            present_with_all(company, billing_contact)
        )]
        invoice_po: Option<String>,
        #[validate(
            missing_if(plan, "free"),
            missing_unless(plan, "enterprise"),
            missing_with(personal_id),
            missing_with_all(personal_id, decline_reason)
        )]
        internal_code: Option<String>,
        #[validate(accepted_if(plan, "enterprise"))]
        sla_accepted: Option<bool>,
        #[validate(declined_if(plan, "free"))]
        beta_opt_out: Option<bool>,
    }

    async fn upload_files(Valid(_in): Valid<FileValidationInput>) -> NoContent {
        NoContent
    }

    async fn submit_rich(Valid(_in): Valid<RichValidationInput>) -> NoContent {
        NoContent
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config.section_mut::<OpenApiConfig>().title("Rules API");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.post("/files", upload_files);
                    route.post("/rich", submit_rich);
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // Files
    let file_props = &spec["components"]["schemas"]["FileValidationInput"]["properties"];
    assert_eq!(file_props["photo"]["contentMediaType"], "image/*");
    let photo_desc = file_props["photo"]["description"].as_str().unwrap();
    assert!(photo_desc.contains("must be an uploaded file"));
    assert!(photo_desc.contains("must be an image"));
    assert!(photo_desc.contains("allowed extensions: jpg, png"));
    assert!(photo_desc.contains("minimum file size: 10 KB"));
    assert!(photo_desc.contains("maximum file size: 5120 KB"));

    assert_eq!(
        file_props["contract"]["contentMediaType"],
        "application/pdf"
    );
    assert!(
        file_props["contract"]["description"]
            .as_str()
            .unwrap()
            .contains("allowed MIME types: application/pdf")
    );
    assert_eq!(
        spec["paths"]["/api/files"]["post"]["requestBody"]["content"]["multipart/form-data"]["encoding"],
        serde_json::json!({
            "photo": { "contentType": "image/*" },
            "contract": { "contentType": "application/pdf" }
        })
    );
    assert!(
        spec["paths"]["/api/rich"]["post"]["requestBody"]["content"]["application/json"]
            .get("encoding")
            .is_none()
    );

    let props = &spec["components"]["schemas"]["RichValidationInput"]["properties"];

    // Metadata: label + transform
    assert_eq!(props["email"]["title"], "primary email");
    assert!(
        props["email"]["description"]
            .as_str()
            .unwrap()
            .contains("normalized to lowercase")
    );
    assert!(
        props["country_code"]["description"]
            .as_str()
            .unwrap()
            .contains("normalized to uppercase")
    );
    assert_eq!(props["country_code"]["pattern"], "^[A-Za-z]+$");

    // Text / Digits / Formats
    assert_eq!(props["pin"]["minLength"], 4);
    assert_eq!(props["pin"]["maxLength"], 6);
    assert_eq!(props["pin"]["pattern"], "^[0-9]+$");
    let pref_desc = props["prefixed"]["description"].as_str().unwrap();
    assert!(pref_desc.contains("must start with: proj_, app_"));
    assert!(pref_desc.contains("must end with: _v1, _v2"));
    let safe_desc = props["safe_name"]["description"].as_str().unwrap();
    assert!(safe_desc.contains("must not start with: sys_"));
    assert!(safe_desc.contains("must not end with: _tmp"));
    assert!(
        props["email_copy"]["description"]
            .as_str()
            .unwrap()
            .contains("must match `email`")
    );
    assert!(
        props["backup_email"]["description"]
            .as_str()
            .unwrap()
            .contains("must differ from `email`")
    );
    assert!(
        props["mac"]["pattern"]
            .as_str()
            .unwrap()
            .contains("[0-9A-Fa-f]{4}")
    );
    assert_eq!(props["raw_json"]["contentMediaType"], "application/json");
    assert_eq!(props["handle"]["not"]["pattern"], "^admin");
    assert_eq!(props["endpoint"]["format"], "uri");
    assert!(
        props["endpoint"]["description"]
            .as_str()
            .unwrap()
            .contains("allowed URL schemes: https, wss")
    );
    assert_eq!(props["event_id"]["format"], "uuid");
    assert!(
        props["event_id"]["description"]
            .as_str()
            .unwrap()
            .contains("UUID v7")
    );

    // Numbers
    assert!(
        props["price"]["description"]
            .as_str()
            .unwrap()
            .contains("exactly 2 decimal places")
    );
    assert!(
        props["rate"]["description"]
            .as_str()
            .unwrap()
            .contains("2 to 4 decimal places")
    );
    assert!(
        props["max_budget"]["description"]
            .as_str()
            .unwrap()
            .contains("must be greater than `min_budget`")
    );
    let target_desc = props["target_budget"]["description"].as_str().unwrap();
    assert!(target_desc.contains("must be greater than or equal to `min_budget`"));
    assert!(target_desc.contains("must be less than or equal to `max_budget`"));
    assert!(
        props["warn_budget"]["description"]
            .as_str()
            .unwrap()
            .contains("must be less than `max_budget`")
    );

    // Dates / Times
    assert!(
        props["start_date"]["description"]
            .as_str()
            .unwrap()
            .contains("date format: %Y-%m-%d")
    );
    let end_desc = props["end_date"]["description"].as_str().unwrap();
    assert!(end_desc.contains("must be after `start_date`"));
    assert!(end_desc.contains("must be after today"));
    let pub_desc = props["publish_date"]["description"].as_str().unwrap();
    assert!(pub_desc.contains("must be on or after `start_date`"));
    assert!(pub_desc.contains("must be today or later"));
    let birth_desc = props["birth_date"]["description"].as_str().unwrap();
    assert!(birth_desc.contains("must be before `end_date`"));
    assert!(birth_desc.contains("must be before today"));
    let cutoff_desc = props["cutoff_date"]["description"].as_str().unwrap();
    assert!(cutoff_desc.contains("must be on or before `end_date`"));
    assert!(cutoff_desc.contains("must be today or earlier"));
    assert!(
        props["mirror_date"]["description"]
            .as_str()
            .unwrap()
            .contains("must equal date `start_date`")
    );
    assert!(
        props["tz"]["description"]
            .as_str()
            .unwrap()
            .contains("valid IANA timezone")
    );

    // Presence
    assert!(
        props["nickname"]["description"]
            .as_str()
            .unwrap()
            .contains("must not be empty when present")
    );
    assert!(
        props["meta"]["description"]
            .as_str()
            .unwrap()
            .contains("must be present")
    );
    assert!(
        props["honeypot"]["description"]
            .as_str()
            .unwrap()
            .contains("must be omitted")
    );
    assert!(
        props["legacy_field"]["description"]
            .as_str()
            .unwrap()
            .contains("must be omitted or empty")
    );

    // Lists & Maps (`each`, `contains`, `doesnt_contain`, `list`, `allowed_keys`, `required_keys`)
    let tags = &props["tags"];
    assert!(
        tags["description"]
            .as_str()
            .unwrap()
            .contains("must be a list")
    );
    assert_eq!(
        tags["allOf"],
        serde_json::json!([
            { "contains": { "const": "rust" } },
            { "contains": { "const": "laravel" } }
        ])
    );
    assert_eq!(
        tags["not"],
        serde_json::json!({ "contains": { "enum": ["spam"] } })
    );
    assert_eq!(tags["items"]["title"], "tag");
    assert_eq!(tags["items"]["maxLength"], 50);
    assert_eq!(tags["items"]["pattern"], "^[A-Za-z0-9_-]+$");

    let translations = &props["translations"];
    assert_eq!(
        translations["propertyNames"],
        serde_json::json!({ "enum": ["en", "es", "fr"] })
    );
    assert_eq!(translations["required"], serde_json::json!(["en"]));
    assert_eq!(translations["additionalProperties"]["title"], "translation");
    assert_eq!(translations["additionalProperties"]["minLength"], 1);
    assert_eq!(translations["additionalProperties"]["maxLength"], 200);

    // Conditional rules
    let company_desc = props["company"]["description"].as_str().unwrap();
    assert!(company_desc.contains("required if `plan` is \"enterprise\""));
    assert!(company_desc.contains("required unless `plan` is \"free\""));
    assert!(
        props["signature_name"]["description"]
            .as_str()
            .unwrap()
            .contains("required if `terms_accepted` is accepted")
    );
    assert!(
        props["decline_reason"]["description"]
            .as_str()
            .unwrap()
            .contains("required if `terms_accepted` is declined")
    );
    let billing_desc = props["billing_contact"]["description"].as_str().unwrap();
    assert!(billing_desc.contains("required when any of `company` is present"));
    assert!(billing_desc.contains("required when all of `company`, `signature_name` are present"));
    let personal_desc = props["personal_id"]["description"].as_str().unwrap();
    assert!(personal_desc.contains("required when any of `company` is absent"));
    assert!(personal_desc.contains("required when all of `company`, `billing_contact` are absent"));
    let vat_desc = props["vat_number"]["description"].as_str().unwrap();
    assert!(vat_desc.contains("prohibited if `plan` is \"free\""));
    assert!(vat_desc.contains("prohibited unless `plan` is \"enterprise\""));
    assert!(vat_desc.contains("prohibited if `terms_accepted` is accepted"));
    assert!(vat_desc.contains("prohibited if `terms_accepted` is declined"));
    assert!(vat_desc.contains("prohibits `personal_id` when present"));
    let po_desc = props["invoice_po"]["description"].as_str().unwrap();
    assert!(po_desc.contains("must be present if `plan` is \"enterprise\""));
    assert!(po_desc.contains("must be present unless `plan` is \"free\""));
    assert!(po_desc.contains("must be present when any of `company` is present"));
    assert!(
        po_desc.contains("must be present when all of `company`, `billing_contact` are present")
    );
    let internal_desc = props["internal_code"]["description"].as_str().unwrap();
    assert!(internal_desc.contains("must be omitted if `plan` is \"free\""));
    assert!(internal_desc.contains("must be omitted unless `plan` is \"enterprise\""));
    assert!(internal_desc.contains("must be omitted when any of `personal_id` is present"));
    assert!(
        internal_desc
            .contains("must be omitted when all of `personal_id`, `decline_reason` are present")
    );
    assert!(
        props["sla_accepted"]["description"]
            .as_str()
            .unwrap()
            .contains("must be accepted if `plan` is \"enterprise\"")
    );
    assert!(
        props["beta_opt_out"]["description"]
            .as_str()
            .unwrap()
            .contains("must be declined if `plan` is \"free\"")
    );
}

#[tokio::test]
async fn supports_richer_laravel_types_optional_paths_pagination_errors_and_router_helpers() {
    use std::time::Duration;

    use laravel::model::{MorphKey, MorphType, model, morph};
    use laravel::pagination::{CursorPaginator, SimplePaginator};
    use laravel::time::ExactDuration;

    #[model]
    #[derive(OpenApiSchema)]
    pub struct MorphPost {
        pub id: i64,
    }

    #[model(morph = "clip")]
    #[derive(OpenApiSchema)]
    pub struct MorphVideo {
        pub id: i64,
    }

    #[morph]
    pub enum Commentable {
        Post(MorphPost),
        Video(MorphVideo),
    }

    #[allow(dead_code)]
    #[derive(OpenApiSchema)]
    struct MorphAndDurationDto {
        pub commentable_type: MorphType<Commentable>,
        pub target: MorphKey<Commentable>,
        pub timeout: ExactDuration,
        pub raw_duration: Duration,
    }

    #[derive(Deserialize, OpenApiSchema)]
    struct ArchiveParams {
        #[allow(dead_code)]
        year: Option<u16>,
        #[allow(dead_code)]
        month: Option<u8>,
    }

    #[derive(OpenApiSchema)]
    struct CustomProblem {
        #[allow(dead_code)]
        code: String,
        #[allow(dead_code)]
        detail: String,
    }

    async fn archive_positional(
        Params((_year, _month)): Params<(Option<u16>, Option<u8>)>,
    ) -> &'static str {
        "archive"
    }

    async fn archive_named(Params(_p): Params<ArchiveParams>) -> &'static str {
        "named-archive"
    }

    async fn list_paginated() -> laravel::Result<Json<Paginator<RunnerDto>>> {
        Err(laravel::abort(501))
    }

    async fn list_simple_paginated() -> laravel::Result<Json<SimplePaginator<RunnerDto>>> {
        Err(laravel::abort(501))
    }

    async fn list_cursor_paginated() -> laravel::Result<Json<CursorPaginator<RunnerDto>>> {
        Err(laravel::abort(501))
    }

    async fn list_paginated_with_query(
        Query(_q): Query<ListRunnersQuery>,
    ) -> laravel::Result<Json<Paginator<RunnerDto>>> {
        Err(laravel::abort(501))
    }

    async fn authed_and_bound(
        _user: Authenticated<RunnerDto>,
        _post: Bound<PostModel>,
    ) -> &'static str {
        "ok"
    }

    async fn validated_only(Valid(_in): Valid<RegisterInput>) -> NoContent {
        NoContent
    }

    // 1. Default app (`ErrorResponseFormat::LaravelJson`), morphs, optional paths, pagination,
    //    redirects, and in-group docs routes.
    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Richer Types API")
                .security_for_guard::<RunnerTokens>(
                    "BearerAuth",
                    SecurityScheme::bearer("API bearer token"),
                )
                .default_auth_security("BearerAuth");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route
                        .get("/morph-info", || async { "ok" })
                        .json_response::<MorphAndDurationDto>("200", "Morph & duration payload");
                    route.get("/archive/{year?}/{month?}", archive_positional);
                    route.get("/calendar/{year?}/{month?}", archive_named);
                    route.get("/paginated", list_paginated);
                    route.get("/simple-paginated", list_simple_paginated);
                    route.get("/cursor-paginated", list_cursor_paginated);
                    route.get("/paginated-with-query", list_paginated_with_query);
                    route.get("/protected/{post}", authed_and_bound);
                    route.post("/validated", validated_only);
                    route.redirect("/old-docs", "/new-docs").tag("Redirects");
                    route
                        .permanent_redirect("/v1-legacy", "/v2")
                        .tag("Redirects");

                    // Mount schema & UI routes directly inside `.openapi().group(...)`
                    route.openapi_schema("/in-group-spec.json");
                    route.openapi_scalar("/in-group-scalar");
                    route.openapi_swagger("/in-group-swagger");
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // MorphType<E> & MorphKey<E> emit exact morph name enums
    let dto_props = &spec["components"]["schemas"]["MorphAndDurationDto"]["properties"];
    assert_eq!(dto_props["commentable_type"]["type"], "string");
    assert_eq!(
        dto_props["commentable_type"]["enum"],
        serde_json::json!(["morph_post", "clip"])
    );
    assert_eq!(
        dto_props["target"]["properties"]["type"]["enum"],
        serde_json::json!(["morph_post", "clip"])
    );
    assert_eq!(dto_props["target"]["properties"]["id"]["format"], "int64");

    // ExactDuration & std::time::Duration
    for field in ["timeout", "raw_duration"] {
        assert_eq!(dto_props[field]["type"], "object");
        assert_eq!(dto_props[field]["properties"]["secs"]["format"], "uint64");
        assert_eq!(dto_props[field]["properties"]["nanos"]["format"], "uint32");
        assert_eq!(
            dto_props[field]["required"],
            serde_json::json!(["secs", "nanos"])
        );
    }

    // Optional route parameters expand into concrete paths matching Laravel's matcher
    for base in ["/api/archive", "/api/calendar"] {
        let base_op = &spec["paths"][base]["get"];
        assert!(base_op.is_object(), "expected expanded base path {base}");
        assert!(
            base_op["parameters"].is_null() || base_op["parameters"].as_array().unwrap().is_empty(),
            "{base} should have no path parameters"
        );

        let year_path = format!("{base}/{{year}}");
        let year_op = &spec["paths"][&year_path]["get"];
        let year_params = year_op["parameters"].as_array().unwrap();
        assert_eq!(year_params.len(), 1);
        assert_eq!(year_params[0]["name"], "year");
        assert_eq!(year_params[0]["required"], true);
        assert_eq!(year_params[0]["schema"]["type"], "integer");

        let ym_path = format!("{base}/{{year}}/{{month}}");
        let ym_op = &spec["paths"][&ym_path]["get"];
        let ym_params = ym_op["parameters"].as_array().unwrap();
        assert_eq!(ym_params.len(), 2);
        assert_eq!(ym_params[0]["name"], "year");
        assert_eq!(ym_params[0]["required"], true);
        assert_eq!(ym_params[0]["schema"]["type"], "integer");
        assert_eq!(ym_params[1]["name"], "month");
        assert_eq!(ym_params[1]["required"], true);
        assert_eq!(ym_params[1]["schema"]["type"], "integer");

        // Distinct operationIds across expanded paths
        assert_ne!(base_op["operationId"], year_op["operationId"]);
        assert_ne!(year_op["operationId"], ym_op["operationId"]);
    }

    // Implicit pagination query params (`?page` / `?cursor`), deduplicated when explicit Query<T> exists
    for path in ["/api/paginated", "/api/simple-paginated"] {
        let params = spec["paths"][path]["get"]["parameters"].as_array().unwrap();
        let page = params
            .iter()
            .find(|p| p["name"] == "page" && p["in"] == "query")
            .expect("implicit page query param");
        assert_eq!(page["required"], false);
        assert_eq!(page["schema"]["type"], "integer");
        assert_eq!(page["schema"]["minimum"], 1);
    }

    let cursor_params = spec["paths"]["/api/cursor-paginated"]["get"]["parameters"]
        .as_array()
        .unwrap();
    let cursor = cursor_params
        .iter()
        .find(|p| p["name"] == "cursor" && p["in"] == "query")
        .expect("implicit cursor query param");
    assert_eq!(cursor["required"], false);
    assert_eq!(cursor["schema"]["type"], "string");

    let explicit_q_params = spec["paths"]["/api/paginated-with-query"]["get"]["parameters"]
        .as_array()
        .unwrap();
    assert_eq!(
        explicit_q_params
            .iter()
            .filter(|p| p["name"] == "page")
            .count(),
        1,
        "page query parameter must not be duplicated when Query<T> already declares it"
    );

    // Default RFC 9457 Problem Details error schema (`#/components/schemas/ProblemDetails`)
    let prot_op = &spec["paths"]["/api/protected/{post}"]["get"];
    assert_eq!(
        prot_op["responses"]["401"]["content"]["application/problem+json"]["schema"]["$ref"],
        "#/components/schemas/ProblemDetails"
    );
    assert_eq!(
        prot_op["responses"]["404"]["content"]["application/problem+json"]["schema"]["$ref"],
        "#/components/schemas/ProblemDetails"
    );
    assert_eq!(
        spec["components"]["schemas"]["ProblemDetails"]["properties"]["detail"]["type"],
        "string"
    );

    // 422 ValidationError is preserved as `application/problem+json` and NOT overwritten by ProblemDetails
    let val_op = &spec["paths"]["/api/validated"]["post"];
    assert_eq!(
        val_op["responses"]["422"]["content"]["application/problem+json"]["schema"]["$ref"],
        "#/components/schemas/ValidationError"
    );
    assert_eq!(
        val_op["responses"]["400"]["content"]["application/problem+json"]["schema"]["$ref"],
        "#/components/schemas/ProblemDetails"
    );

    // Redirects inside `OpenApiRouter`
    let temp_redir = &spec["paths"]["/api/old-docs"]["get"];
    assert_eq!(temp_redir["tags"], serde_json::json!(["Redirects"]));
    assert_eq!(
        temp_redir["responses"]["302"]["description"],
        "Redirect to `/new-docs`"
    );
    assert_eq!(
        temp_redir["responses"]["302"]["headers"]["Location"]["schema"]["format"],
        "uri-reference"
    );

    let perm_redir = &spec["paths"]["/api/v1-legacy"]["get"];
    assert_eq!(
        perm_redir["responses"]["301"]["description"],
        "Permanent redirect to `/v2`"
    );
    assert_eq!(
        perm_redir["responses"]["301"]["headers"]["Location"]["schema"]["format"],
        "uri-reference"
    );

    // In-group schema / Scalar / Swagger endpoints serve over HTTP
    app.get("/api/in-group-spec.json").await.assert_ok();
    app.get("/api/in-group-scalar").await.assert_ok();
    app.get("/api/in-group-swagger").await.assert_ok();

    // 2. Explicit `laravel_json_errors()` opt-in
    let laravel_err_app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Laravel JSON Error API")
                .laravel_json_errors();
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.get("/protected/{post}", authed_and_bound);
                });
            });
        })
        .with_openapi()
        .create();

    let laravel_err_spec = openapi_spec(&laravel_err_app).await.to_value().unwrap();
    assert_eq!(
        laravel_err_spec["paths"]["/api/protected/{post}"]["get"]["responses"]["401"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/ErrorResponse"
    );
    assert_eq!(
        laravel_err_spec["components"]["schemas"]["ErrorResponse"]["properties"]["message"]["type"],
        "string"
    );

    // 2b. Explicit `problem_json_errors()`
    let problem_app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Problem JSON API")
                .problem_json_errors();
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.get("/protected/{post}", authed_and_bound);
                });
            });
        })
        .with_openapi()
        .create();

    let problem_spec = openapi_spec(&problem_app).await.to_value().unwrap();
    assert_eq!(
        problem_spec["paths"]["/api/protected/{post}"]["get"]["responses"]["401"]["content"]["application/problem+json"]
            ["schema"]["$ref"],
        "#/components/schemas/ProblemDetails"
    );
    assert_eq!(
        problem_spec["components"]["schemas"]["ProblemDetails"]["properties"]["title"]["type"],
        "string"
    );

    // 3. Custom error DTO (`error_response::<CustomProblem>("application/problem+json")`)
    let custom_err_app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Custom Error API")
                .error_response::<CustomProblem>("application/problem+json");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.get("/protected/{post}", authed_and_bound);
                });
            });
        })
        .with_openapi()
        .create();

    let custom_err_spec = openapi_spec(&custom_err_app).await.to_value().unwrap();
    assert_eq!(
        custom_err_spec["paths"]["/api/protected/{post}"]["get"]["responses"]["401"]["content"]["application/problem+json"]
            ["schema"]["$ref"],
        "#/components/schemas/CustomProblem"
    );

    // 4. Empty error bodies opt-out (`empty_error_responses()`)
    let empty_err_app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Empty Error API")
                .empty_error_responses();
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.get("/protected/{post}", authed_and_bound);
                });
            });
        })
        .with_openapi()
        .create();

    let empty_err_spec = openapi_spec(&empty_err_app).await.to_value().unwrap();
    assert!(
        empty_err_spec["paths"]["/api/protected/{post}"]["get"]["responses"]["401"]["content"]
            .is_null()
    );
}

#[tokio::test]
async fn emits_oauth2_mutual_tls_and_generic_http_security_schemes() {
    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Security Schemes API")
                .version("1.0.0")
                .security_scheme(
                    "OAuth2",
                    SecurityScheme::oauth2(
                        OAuthFlows::new()
                            .authorization_code(
                                OAuthFlow::authorization_code(
                                    "https://auth.example.com/oauth/authorize",
                                    "https://auth.example.com/oauth/token",
                                )
                                .refresh_url("https://auth.example.com/oauth/refresh")
                                .scope("read:runners", "Read runner status")
                                .scope("write:runners", "Manage runners"),
                            )
                            .client_credentials(
                                OAuthFlow::client_credentials(
                                    "https://auth.example.com/oauth/token",
                                )
                                .scopes([("service:sync", "Internal sync access")]),
                            ),
                        "OAuth 2.0 access tokens",
                    ),
                )
                .security_scheme(
                    "ClientCert",
                    SecurityScheme::mutual_tls("mTLS client certificate"),
                )
                .security_scheme(
                    "DigestAuth",
                    SecurityScheme::http("digest", "HTTP Digest authentication"),
                );
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route
                        .get("/runners", runners_index)
                        .security(SecurityRequirement::scoped("OAuth2", ["read:runners"]));
                    route.post("/runners/sync", legacy_ping).security(
                        SecurityRequirement::scheme("ClientCert")
                            .and_scoped("OAuth2", ["write:runners", "service:sync"]),
                    );
                    route
                        .get("/digest-ping", legacy_ping)
                        .security("DigestAuth");
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();
    let schemes = &spec["components"]["securitySchemes"];

    assert_eq!(
        schemes["OAuth2"],
        serde_json::json!({
            "type": "oauth2",
            "description": "OAuth 2.0 access tokens",
            "flows": {
                "authorizationCode": {
                    "authorizationUrl": "https://auth.example.com/oauth/authorize",
                    "tokenUrl": "https://auth.example.com/oauth/token",
                    "refreshUrl": "https://auth.example.com/oauth/refresh",
                    "scopes": {
                        "read:runners": "Read runner status",
                        "write:runners": "Manage runners"
                    }
                },
                "clientCredentials": {
                    "tokenUrl": "https://auth.example.com/oauth/token",
                    "scopes": {
                        "service:sync": "Internal sync access"
                    }
                }
            }
        })
    );

    assert_eq!(
        schemes["ClientCert"],
        serde_json::json!({
            "type": "mutualTLS",
            "description": "mTLS client certificate"
        })
    );

    assert_eq!(
        schemes["DigestAuth"],
        serde_json::json!({
            "type": "http",
            "scheme": "digest",
            "description": "HTTP Digest authentication"
        })
    );

    let runners_get = &spec["paths"]["/api/runners"]["get"];
    assert_eq!(
        runners_get["security"],
        serde_json::json!([{ "OAuth2": ["read:runners"] }])
    );
    assert!(runners_get["responses"]["401"].is_object());

    let sync_post = &spec["paths"]["/api/runners/sync"]["post"];
    assert_eq!(
        sync_post["security"],
        serde_json::json!([{
            "ClientCert": [],
            "OAuth2": ["write:runners", "service:sync"]
        }])
    );
    assert!(sync_post["responses"]["401"].is_object());

    let digest_get = &spec["paths"]["/api/digest-ping"]["get"];
    assert_eq!(
        digest_get["security"],
        serde_json::json!([{ "DigestAuth": [] }])
    );
    assert!(digest_get["responses"]["401"].is_object());
}

#[tokio::test]
async fn supports_server_variables_domain_servers_and_path_operation_overrides() {
    use direct_model_fixtures::Author;
    use laravel::routing::Action;
    use laravel_rust_openapi_doc::ServerVariable;

    /// Deployment region subdomain.
    #[derive(Debug, Clone, Deserialize, OpenApiSchema)]
    #[serde(rename_all = "lowercase")]
    enum Region {
        Us,
        Eu,
        Ap,
    }

    #[derive(Deserialize, OpenApiSchema)]
    struct RegionalTenantParams {
        /// Deployment region.
        #[openapi(default = "eu")]
        #[allow(dead_code)]
        region: Region,
        /// Tenant account slug.
        #[validate(one_of(["acme", "globex"]))]
        #[allow(dead_code)]
        account: String,
        #[allow(dead_code)]
        project: u64,
    }

    async fn regional_project(Params(_p): Params<RegionalTenantParams>) -> &'static str {
        "ok"
    }

    async fn positional_region_item(
        Params((_region, _item)): Params<(Region, u64)>,
    ) -> &'static str {
        "ok"
    }

    async fn tenant_dashboard() -> &'static str {
        "ok"
    }

    async fn author_posts(_author: Author) -> &'static str {
        "ok"
    }

    async fn admin_health() -> &'static str {
        "ok"
    }

    async fn upload_artifact() -> &'static str {
        "ok"
    }

    #[allow(clippy::unused_async)]
    mod tenant_webhooks {
        use laravel::http::NoContent;
        use laravel::routing::Params;

        pub async fn index() -> &'static str {
            "ok"
        }

        pub async fn store() -> NoContent {
            NoContent
        }

        pub async fn show(Params(_id): Params<u64>) -> &'static str {
            "ok"
        }
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Multi-Tenant API")
                .version("1.0.0")
                .server(
                    Server::new("https://{env}.api.example.com:{port}")
                        .description("Primary API")
                        .variable(
                            "env",
                            ServerVariable::new("prod")
                                .enum_values(["prod", "staging"])
                                .description("Environment"),
                        )
                        .variable(
                            "port",
                            ServerVariable::new("443").enum_values(["443", "8443"]),
                        ),
                )
                .server(
                    Server::new("https://{tenant}.example.com")
                        .description("Configured tenant host")
                        .variable(
                            "tenant",
                            ServerVariable::new("demo")
                                .enum_values(["demo", "acme"])
                                .description("Tenant workspace"),
                        ),
                );
        })
        .with_routing(|r, _| {
            r.api(|route| {
                // 1. Multi-variable domain inferring enum/default/description from struct Params
                route
                    .domain("{region}.{account}.example.com")
                    .openapi()
                    .group(|route| {
                        route.get("/projects/{project}", regional_project);
                    });

                // 2. Positional Params<(Region, u64)> domain variable + enum inference
                route
                    .domain("{region}.example.com")
                    .openapi()
                    .group(|route| {
                        route.get("/items/{item}", positional_region_item);
                    });

                // 3. Domain matching a configured top-level Server reuses its metadata
                route
                    .domain("{tenant}.example.com")
                    .openapi()
                    .group(|route| {
                        route.get("/dashboard", tenant_dashboard);
                    });

                // 4. Domain route with direct route-model binding (`author: Author`)
                route
                    .domain("{author}.example.com")
                    .openapi()
                    .group(|route| {
                        route.get("/posts", author_posts);
                    });

                // 5. Static domain without variables
                route.domain("admin.example.com").openapi().group(|route| {
                    route.get("/health", admin_health);
                });

                // 6. Explicit group-level, nested-group, route-level, and resource-level server overrides
                route
                    .openapi()
                    .server(Server::new("https://edge.example.com").description("Edge cluster"))
                    .group(|route| {
                        route.get("/edge-status", tenant_dashboard);
                        route.post("/upload", upload_artifact).server(
                            Server::new("https://{bucket}.uploads.example.com")
                                .description("Direct upload endpoint")
                                .variable(
                                    "bucket",
                                    ServerVariable::new("primary")
                                        .enum_values(["primary", "archive"]),
                                ),
                        );

                        route
                            .prefix("/nested")
                            .server(Server::new("https://nested.example.com"))
                            .group(|route| {
                                route.get("/ping", admin_health);
                            });

                        openapi_resource!(tenant_webhooks)
                            .only([Action::Index, Action::Store, Action::Show])
                            .server_for(
                                Action::Store,
                                Server::new("https://ingest.example.com")
                                    .description("Webhook ingestion host"),
                            );
                    });
            });
        })
        .with_openapi()
        .create();

    let mut typed_spec = openapi_spec(&app).await;

    // Also verify PathItem-level servers serialize cleanly on the typed model.
    typed_spec
        .paths
        .get_mut("/api/edge-status")
        .expect("/api/edge-status path")
        .servers
        .push(Server::new("https://path-override.example.com").description("Path server"));

    let spec = typed_spec.to_value().unwrap();

    // Top-level servers with ServerVariables
    assert_eq!(
        spec["servers"][0],
        serde_json::json!({
            "url": "https://{env}.api.example.com:{port}",
            "description": "Primary API",
            "variables": {
                "env": {
                    "enum": ["prod", "staging"],
                    "default": "prod",
                    "description": "Environment"
                },
                "port": {
                    "enum": ["443", "8443"],
                    "default": "443"
                }
            }
        })
    );

    // 1. Multi-variable domain inferred from Params<RegionalTenantParams>
    let regional_op = &spec["paths"]["/api/projects/{project}"]["get"];
    let regional_params = regional_op["parameters"].as_array().unwrap();
    assert_eq!(regional_params.len(), 1);
    assert_eq!(regional_params[0]["name"], "project");
    assert_eq!(
        regional_op["servers"],
        serde_json::json!([
            {
                "url": "https://{region}.{account}.example.com",
                "variables": {
                    "region": {
                        "enum": ["us", "eu", "ap"],
                        "default": "eu",
                        "description": "Deployment region."
                    },
                    "account": {
                        "enum": ["acme", "globex"],
                        "default": "acme",
                        "description": "Tenant account slug."
                    }
                }
            }
        ])
    );

    // 2. Positional enum domain parameter
    let item_op = &spec["paths"]["/api/items/{item}"]["get"];
    let item_params = item_op["parameters"].as_array().unwrap();
    assert_eq!(item_params.len(), 1);
    assert_eq!(item_params[0]["name"], "item");
    assert_eq!(
        item_op["servers"],
        serde_json::json!([
            {
                "url": "https://{region}.example.com",
                "variables": {
                    "region": {
                        "enum": ["us", "eu", "ap"],
                        "default": "us",
                        "description": "Deployment region subdomain."
                    }
                }
            }
        ])
    );

    // 3. Domain matching configured server reuses description + variable enum/default
    let dashboard_op = &spec["paths"]["/api/dashboard"]["get"];
    assert_eq!(
        dashboard_op["servers"],
        serde_json::json!([
            {
                "url": "https://{tenant}.example.com",
                "description": "Configured tenant host",
                "variables": {
                    "tenant": {
                        "enum": ["demo", "acme"],
                        "default": "demo",
                        "description": "Tenant workspace"
                    }
                }
            }
        ])
    );

    // 4. Direct domain model binding does NOT leak `author` into path parameters
    let author_op = &spec["paths"]["/api/posts"]["get"];
    assert!(author_op["parameters"].is_null());
    assert_eq!(
        author_op["servers"],
        serde_json::json!([
            {
                "url": "https://{author}.example.com",
                "variables": {
                    "author": { "default": "author" }
                }
            }
        ])
    );

    // 5. Static domain emits server without empty variables object
    let admin_op = &spec["paths"]["/api/health"]["get"];
    assert_eq!(
        admin_op["servers"],
        serde_json::json!([{ "url": "https://admin.example.com" }])
    );

    // 6. Group, route, nested-group, resource, and PathItem servers
    assert_eq!(
        spec["paths"]["/api/edge-status"]["servers"],
        serde_json::json!([
            {
                "url": "https://path-override.example.com",
                "description": "Path server"
            }
        ])
    );
    assert_eq!(
        spec["paths"]["/api/edge-status"]["get"]["servers"],
        serde_json::json!([
            {
                "url": "https://edge.example.com",
                "description": "Edge cluster"
            }
        ])
    );
    assert_eq!(
        spec["paths"]["/api/upload"]["post"]["servers"],
        serde_json::json!([
            {
                "url": "https://{bucket}.uploads.example.com",
                "description": "Direct upload endpoint",
                "variables": {
                    "bucket": {
                        "enum": ["primary", "archive"],
                        "default": "primary"
                    }
                }
            }
        ])
    );
    assert_eq!(
        spec["paths"]["/api/nested/ping"]["get"]["servers"],
        serde_json::json!([{ "url": "https://nested.example.com" }])
    );
    assert_eq!(
        spec["paths"]["/api/tenant-webhooks"]["get"]["servers"],
        serde_json::json!([
            {
                "url": "https://edge.example.com",
                "description": "Edge cluster"
            }
        ])
    );
    assert_eq!(
        spec["paths"]["/api/tenant-webhooks"]["post"]["servers"],
        serde_json::json!([
            {
                "url": "https://ingest.example.com",
                "description": "Webhook ingestion host"
            }
        ])
    );
}

#[tokio::test]
async fn supports_openapi_3_1_webhooks_callbacks_and_reusable_components() {
    use laravel::routing::Action;
    use laravel_rust_openapi_doc::{
        CallbackSpec, OperationSpec, ParameterSpec, PathItem, RequestBodySpec, ResponseSpec,
    };

    #[derive(Serialize, OpenApiSchema)]
    struct OrderCreatedEvent {
        order_id: u64,
        total_cents: i64,
    }

    #[derive(Serialize, OpenApiSchema)]
    struct OrderCancelledEvent {
        order_id: u64,
        reason: String,
    }

    #[derive(Serialize, OpenApiSchema)]
    struct WebhookAck {
        received: bool,
    }

    #[derive(Serialize, OpenApiSchema)]
    struct PaymentUpdateEvent {
        payment_id: String,
        status: String,
    }

    #[derive(Serialize, OpenApiSchema)]
    struct JobProgressEvent {
        percent: u8,
    }

    #[derive(Serialize, OpenApiSchema)]
    struct JobCompletedEvent {
        artifact_url: String,
    }

    #[derive(Serialize, OpenApiSchema)]
    struct JobFailedEvent {
        error: String,
    }

    #[derive(Serialize, OpenApiSchema)]
    struct AuditPingEvent {
        actor: String,
    }

    #[openapi(
        summary = "Start background export",
        callback(
            name = "jobLifecycle",
            expression = "{$request.body#/successUrl}",
            method = "post",
            operation_id = "callbacks.job_completed",
            summary = "Export completed",
            description = "Called when the export artifact is ready.",
            body = JobCompletedEvent,
            response_status = 202,
            response_description = "Callback accepted",
            response_body = WebhookAck
        ),
        callback(
            name = "jobLifecycle",
            expression = "{$request.body#/failureUrl}",
            method = "PUT",
            summary = "Export failed",
            body = JobFailedEvent
        ),
        callback(
            name = "auditTrail",
            component = "AuditCallback",
            summary = "Audit trail notification"
        ),
        callback(
            name = "overriddenByRoute",
            expression = "{$request.body#/oldUrl}",
            summary = "Handler default"
        )
    )]
    async fn start_export() -> &'static str {
        "queued"
    }

    async fn create_payment() -> &'static str {
        "ok"
    }

    async fn subscribe_events() -> &'static str {
        "subscribed"
    }

    #[allow(clippy::unused_async)]
    mod async_jobs {
        use laravel::http::NoContent;
        use laravel::routing::Params;

        pub async fn index() -> &'static str {
            "ok"
        }

        pub async fn store() -> NoContent {
            NoContent
        }

        pub async fn update(Params(_id): Params<u64>) -> NoContent {
            NoContent
        }
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Events & Callbacks API")
                .version("1.0.0")
                .json_webhook::<OrderCreatedEvent>(
                    "order.created",
                    "Dispatched when a new order is created",
                )
                .webhook_with("order.fulfilled", |registry| {
                    let payload = OrderCreatedEvent::schema_ref(registry);
                    let ack = WebhookAck::schema_ref(registry);
                    PathItem::new()
                        .summary("Order fulfillment webhook")
                        .parameter(
                            ParameterSpec::header(
                                "X-Signature",
                                serde_json::json!({ "type": "string" }),
                            )
                            .description("HMAC-SHA256 webhook signature")
                            .required(true),
                        )
                        .post(
                            OperationSpec::new()
                                .operation_id("webhooks.order_fulfilled")
                                .summary("Order fulfilled")
                                .tag("Webhooks")
                                .request_body(
                                    RequestBodySpec::json(payload)
                                        .description("Fulfilled order payload"),
                                )
                                .response("200", ResponseSpec::json("Acknowledged", ack)),
                        )
                })
                .path_item_component_with("OrderCancelledHook", |registry| {
                    let payload = OrderCancelledEvent::schema_ref(registry);
                    PathItem::new().post(
                        OperationSpec::new()
                            .summary("Order cancelled")
                            .request_body(RequestBodySpec::json(payload))
                            .response("200", ResponseSpec::empty("Webhook received")),
                    )
                })
                .webhook("order.cancelled", PathItem::component("OrderCancelledHook"))
                .callback_component_with("AuditCallback", |registry| {
                    let payload = AuditPingEvent::schema_ref(registry);
                    CallbackSpec::post(
                        "{$request.header.X-Audit-Url}",
                        OperationSpec::new()
                            .summary("Audit ping")
                            .request_body(RequestBodySpec::json(payload))
                            .response("204", ResponseSpec::empty("No Content")),
                    )
                });
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    // 1. Handler `#[openapi(callback(...))]` + route override of one callback name
                    route.post("/exports", start_export).callback(
                        "overriddenByRoute",
                        CallbackSpec::post(
                            "{$request.body#/newUrl}",
                            OperationSpec::new()
                                .summary("Route override")
                                .response("200", ResponseSpec::empty("OK")),
                        ),
                    );

                    // 2. Fluent `.json_callback::<T>(...)` + `.callback(..., CallbackSpec::component(...))`
                    route
                        .post("/payments", create_payment)
                        .json_callback::<PaymentUpdateEvent>(
                            "onPaymentStatus",
                            "{$request.body#/webhookUrl}",
                            "Payment status changed",
                        )
                        .callback("audit", CallbackSpec::component("AuditCallback"));

                    // 3. Fluent `.callback_with(...)` with multiple expressions
                    route
                        .post("/subscriptions", subscribe_events)
                        .callback_with("onProgress", |registry| {
                            let schema = JobProgressEvent::schema_ref(registry);
                            CallbackSpec::post(
                                "{$request.body#/progressUrl}",
                                OperationSpec::new()
                                    .summary("Progress tick")
                                    .request_body(RequestBodySpec::json(schema))
                                    .response("200", ResponseSpec::empty("OK")),
                            )
                        });

                    // 4. Resource action callbacks (`json_callback_for` & `callback_for`)
                    openapi_resource!(async_jobs)
                        .only([Action::Index, Action::Store, Action::Update])
                        .json_callback_for::<JobProgressEvent>(
                            Action::Store,
                            "onJobProgress",
                            "{$request.body#/callbackUrl}",
                            "Job progress update",
                        )
                        .callback_for(
                            Action::Update,
                            "audit",
                            CallbackSpec::component("AuditCallback"),
                        );
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // All DTOs referenced exclusively by webhooks, callbacks, and reusable components are registered
    let schemas = &spec["components"]["schemas"];
    for name in [
        "OrderCreatedEvent",
        "OrderCancelledEvent",
        "WebhookAck",
        "PaymentUpdateEvent",
        "JobProgressEvent",
        "JobCompletedEvent",
        "JobFailedEvent",
        "AuditPingEvent",
    ] {
        assert!(
            schemas[name].is_object(),
            "expected component schema `{name}` to be registered"
        );
    }

    // Top-level `webhooks`
    let order_created = &spec["webhooks"]["order.created"]["post"];
    assert_eq!(
        order_created["summary"],
        "Dispatched when a new order is created"
    );
    assert_eq!(
        order_created["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/OrderCreatedEvent"
    );
    assert_eq!(
        order_created["responses"]["200"]["description"],
        "Webhook received"
    );

    let order_fulfilled = &spec["webhooks"]["order.fulfilled"];
    assert_eq!(order_fulfilled["summary"], "Order fulfillment webhook");
    assert_eq!(order_fulfilled["parameters"][0]["name"], "X-Signature");
    assert_eq!(order_fulfilled["parameters"][0]["in"], "header");
    assert_eq!(
        order_fulfilled["post"]["operationId"],
        "webhooks.order_fulfilled"
    );
    assert_eq!(
        order_fulfilled["post"]["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/WebhookAck"
    );

    assert_eq!(
        spec["webhooks"]["order.cancelled"],
        serde_json::json!({ "$ref": "#/components/pathItems/OrderCancelledHook" })
    );
    assert_eq!(
        spec["components"]["pathItems"]["OrderCancelledHook"]["post"]["requestBody"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/OrderCancelledEvent"
    );
    assert_eq!(
        spec["components"]["callbacks"]["AuditCallback"]["{$request.header.X-Audit-Url}"]["post"]["requestBody"]
            ["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/AuditPingEvent"
    );

    // 1. Handler `#[openapi(callback(...))]` (merged multi-expression + component ref + route override)
    let export_callbacks = &spec["paths"]["/api/exports"]["post"]["callbacks"];
    let lifecycle = &export_callbacks["jobLifecycle"];
    assert_eq!(
        lifecycle["{$request.body#/successUrl}"]["post"]["operationId"],
        "callbacks.job_completed"
    );
    assert_eq!(
        lifecycle["{$request.body#/successUrl}"]["post"]["requestBody"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/JobCompletedEvent"
    );
    assert_eq!(
        lifecycle["{$request.body#/successUrl}"]["post"]["responses"]["202"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/WebhookAck"
    );
    assert_eq!(
        lifecycle["{$request.body#/failureUrl}"]["put"]["summary"],
        "Export failed"
    );
    assert_eq!(
        lifecycle["{$request.body#/failureUrl}"]["put"]["requestBody"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/JobFailedEvent"
    );
    assert_eq!(
        export_callbacks["auditTrail"],
        serde_json::json!({
            "$ref": "#/components/callbacks/AuditCallback",
            "summary": "Audit trail notification"
        })
    );
    assert_eq!(
        export_callbacks["overriddenByRoute"]["{$request.body#/newUrl}"]["post"]["summary"],
        "Route override"
    );
    assert!(export_callbacks["overriddenByRoute"]["{$request.body#/oldUrl}"].is_null());

    // 2. Fluent `.json_callback` + `.callback(CallbackSpec::component(...))`
    let payment_callbacks = &spec["paths"]["/api/payments"]["post"]["callbacks"];
    assert_eq!(
        payment_callbacks["onPaymentStatus"]["{$request.body#/webhookUrl}"]["post"]["summary"],
        "Payment status changed"
    );
    assert_eq!(
        payment_callbacks["onPaymentStatus"]["{$request.body#/webhookUrl}"]["post"]["requestBody"]
            ["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/PaymentUpdateEvent"
    );
    assert_eq!(
        payment_callbacks["audit"],
        serde_json::json!({ "$ref": "#/components/callbacks/AuditCallback" })
    );

    // 3. Fluent `.callback_with(...)`
    let sub_callbacks = &spec["paths"]["/api/subscriptions"]["post"]["callbacks"];
    assert_eq!(
        sub_callbacks["onProgress"]["{$request.body#/progressUrl}"]["post"]["requestBody"]["content"]
            ["application/json"]["schema"]["$ref"],
        "#/components/schemas/JobProgressEvent"
    );

    // 4. Resource action callbacks (only attached to the specified actions)
    assert!(
        spec["paths"]["/api/async-jobs"]["get"]
            .get("callbacks")
            .is_none()
    );
    assert_eq!(
        spec["paths"]["/api/async-jobs"]["post"]["callbacks"]["onJobProgress"]["{$request.body#/callbackUrl}"]
            ["post"]["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/JobProgressEvent"
    );
    for method in ["put", "patch"] {
        assert_eq!(
            spec["paths"]["/api/async-jobs/{async_job}"][method]["callbacks"]["audit"],
            serde_json::json!({ "$ref": "#/components/callbacks/AuditCallback" })
        );
    }

    // 5. Webhook-only OpenAPI 3.1.0 document (no routes registered)
    let webhook_only_app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Webhooks Only")
                .json_webhook::<OrderCreatedEvent>("order.created", "Order created event");
        })
        .with_openapi()
        .create();

    let webhook_only_spec = openapi_spec(&webhook_only_app).await.to_value().unwrap();
    assert_eq!(webhook_only_spec["openapi"], "3.1.0");
    assert!(webhook_only_spec["paths"].as_object().unwrap().is_empty());
    assert_eq!(
        webhook_only_spec["webhooks"]["order.created"]["post"]["requestBody"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/OrderCreatedEvent"
    );
    assert!(webhook_only_spec["components"]["schemas"]["OrderCreatedEvent"].is_object());
}

#[tokio::test]
async fn emits_openapi_discriminator_for_tagged_enums() {
    use std::collections::HashMap;

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    struct CardPayment {
        last4: String,
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    struct BankPayment {
        iban: String,
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    struct WirePayment {
        swift: String,
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[openapi(inline)]
    struct InlineReceipt {
        code: String,
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[serde(transparent)]
    struct TransparentBank(BankPayment);

    // 1. Internally tagged enum with `$ref` newtype variants (including `Box<T>`, `#[serde(rename)]`,
    //    and skipped variants) -> `discriminator` with `propertyName` + `mapping` + `allOf` branches.
    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[serde(tag = "method", rename_all = "snake_case")]
    enum PaymentMethod {
        Card(CardPayment),
        Bank(BankPayment),
        #[serde(rename = "wire_transfer")]
        Wire(Box<WirePayment>),
        #[serde(skip)]
        InternalOnly(CardPayment),
        #[openapi(skip)]
        Hidden(BankPayment),
    }

    // 2. Internally tagged mixed enum (unit + struct + `$ref` + `#[serde(transparent)]` +
    //    `#[openapi(inline)]` + `HashMap`) -> partial `mapping` only for `$ref` variants.
    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    enum MixedTaggedEvent {
        Ping,
        Created { id: u64 },
        Card(CardPayment),
        Transparent(TransparentBank),
        Inline(InlineReceipt),
        Dynamic(HashMap<String, String>),
    }

    // 3. All-unit internally tagged enum -> `oneOf` + `discriminator` with `propertyName` only.
    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[serde(tag = "state", rename_all = "kebab-case")]
    enum AllUnitTagged {
        NotStarted,
        InProgress,
    }

    // 4. Adjacently tagged enum (`tag` + `content`) -> `oneOf` + `discriminator` with
    //    `propertyName` only (no invalid `mapping` pointing to inner `payload` `$ref`).
    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[serde(tag = "type", content = "payload", rename_all = "snake_case")]
    enum JobEvent {
        Queued,
        CardPaid(CardPayment),
        Failed {
            reason: String,
        },
        #[serde(rename = "coords")]
        Coordinates(i32, i32),
        #[serde(skip)]
        Ignored,
    }

    // 5. Generic internally tagged enum (maps `$ref` instantiations, omits mapping for inline).
    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    enum GenericTagged<T> {
        Empty,
        Item(T),
    }

    // 6. Disambiguated schema name collisions reflect exact allocated `$ref` in `mapping`.
    mod first {
        use super::*;

        #[allow(dead_code)]
        #[derive(Serialize, OpenApiSchema)]
        pub struct Detail {
            pub a: String,
        }
    }
    mod second {
        use super::*;

        #[allow(dead_code)]
        #[derive(Serialize, OpenApiSchema)]
        pub struct Detail {
            pub b: u32,
        }
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[serde(tag = "source", rename_all = "snake_case")]
    enum CollidingTagged {
        First(first::Detail),
        Second(second::Detail),
    }

    // 7. Recursive internally tagged enum -> terminates cleanly & maps recursive `$ref`.
    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[serde(tag = "node", rename_all = "snake_case")]
    enum RecursiveNode {
        Leaf { value: String },
        Nested(Box<RecursiveNode>),
    }

    // 8. Non-tagged enums must NOT emit `discriminator`.
    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    enum ExternallyTagged {
        Card(CardPayment),
        Empty,
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[serde(untagged)]
    enum UntaggedUnion {
        Card(CardPayment),
        Bank(BankPayment),
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    struct DiscriminatorShowcase {
        payment: PaymentMethod,
        mixed: MixedTaggedEvent,
        unit_tagged: AllUnitTagged,
        job_event: JobEvent,
        generic_ref: GenericTagged<CardPayment>,
        generic_inline: GenericTagged<InlineReceipt>,
        colliding: CollidingTagged,
        recursive: RecursiveNode,
        external: ExternallyTagged,
        untagged: UntaggedUnion,
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route
                        .get("/discriminators", legacy_ping)
                        .json_response::<DiscriminatorShowcase>("200", "Discriminator showcase");
                });
            });
        })
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();
    let schemas = &spec["components"]["schemas"];

    // 1. Internally tagged newtype `$ref` enum
    let payment = &schemas["PaymentMethod"];
    assert_eq!(
        payment["discriminator"],
        serde_json::json!({
            "propertyName": "method",
            "mapping": {
                "card": "#/components/schemas/CardPayment",
                "bank": "#/components/schemas/BankPayment",
                "wire_transfer": "#/components/schemas/WirePayment"
            }
        })
    );
    let payment_one_of = payment["oneOf"].as_array().unwrap();
    assert_eq!(payment_one_of.len(), 3);
    assert_eq!(
        payment_one_of[0],
        serde_json::json!({
            "allOf": [
                {
                    "type": "object",
                    "properties": { "method": { "const": "card" } },
                    "required": ["method"]
                },
                { "$ref": "#/components/schemas/CardPayment" }
            ]
        })
    );
    assert_eq!(
        payment_one_of[2],
        serde_json::json!({
            "allOf": [
                {
                    "type": "object",
                    "properties": { "method": { "const": "wire_transfer" } },
                    "required": ["method"]
                },
                { "$ref": "#/components/schemas/WirePayment" }
            ]
        })
    );
    assert!(schemas["CardPayment"].is_object());
    assert!(schemas["BankPayment"].is_object());
    assert!(schemas["WirePayment"].is_object());

    // 2. Mixed internally tagged enum
    let mixed = &schemas["MixedTaggedEvent"];
    assert_eq!(
        mixed["discriminator"],
        serde_json::json!({
            "propertyName": "kind",
            "mapping": {
                "card": "#/components/schemas/CardPayment",
                "transparent": "#/components/schemas/BankPayment"
            }
        })
    );
    let mixed_one_of = mixed["oneOf"].as_array().unwrap();
    assert_eq!(mixed_one_of.len(), 6);
    // Inline struct payload injects tag directly into properties & required
    assert_eq!(
        mixed_one_of[4]["properties"]["kind"],
        serde_json::json!({ "const": "inline" })
    );
    assert_eq!(
        mixed_one_of[4]["properties"]["code"],
        serde_json::json!({ "type": "string" })
    );
    assert_eq!(
        mixed_one_of[4]["required"],
        serde_json::json!(["kind", "code"])
    );
    // HashMap payload (no `properties`) wraps in `allOf` with tag const
    assert_eq!(
        mixed_one_of[5]["allOf"][0],
        serde_json::json!({
            "type": "object",
            "properties": { "kind": { "const": "dynamic" } },
            "required": ["kind"]
        })
    );
    assert_eq!(
        mixed_one_of[5]["allOf"][1],
        serde_json::json!({
            "type": "object",
            "additionalProperties": { "type": "string" }
        })
    );

    // 3. All-unit internally tagged enum
    let unit_tagged = &schemas["AllUnitTagged"];
    assert_eq!(
        unit_tagged["discriminator"],
        serde_json::json!({ "propertyName": "state" })
    );
    assert_eq!(
        unit_tagged["oneOf"],
        serde_json::json!([
            {
                "type": "object",
                "properties": { "state": { "const": "not-started" } },
                "required": ["state"]
            },
            {
                "type": "object",
                "properties": { "state": { "const": "in-progress" } },
                "required": ["state"]
            }
        ])
    );

    // 4. Adjacently tagged enum (`tag` + `content`)
    let job_event = &schemas["JobEvent"];
    assert_eq!(
        job_event["discriminator"],
        serde_json::json!({ "propertyName": "type" })
    );
    assert!(job_event["discriminator"].get("mapping").is_none());
    let job_one_of = job_event["oneOf"].as_array().unwrap();
    assert_eq!(job_one_of.len(), 4);
    assert_eq!(
        job_one_of[1],
        serde_json::json!({
            "type": "object",
            "properties": {
                "type": { "const": "card_paid" },
                "payload": { "$ref": "#/components/schemas/CardPayment" }
            },
            "required": ["type", "payload"]
        })
    );
    assert_eq!(
        job_one_of[3]["properties"]["type"],
        serde_json::json!({ "const": "coords" })
    );

    // 5. Generic internally tagged enum
    assert_eq!(
        schemas["GenericTagged_CardPayment"]["discriminator"],
        serde_json::json!({
            "propertyName": "kind",
            "mapping": {
                "item": "#/components/schemas/CardPayment"
            }
        })
    );
    assert_eq!(
        schemas["GenericTagged_InlineReceipt"]["discriminator"],
        serde_json::json!({ "propertyName": "kind" })
    );

    // 6. Disambiguated schema name collisions
    assert_eq!(
        schemas["CollidingTagged"]["discriminator"],
        serde_json::json!({
            "propertyName": "source",
            "mapping": {
                "first": "#/components/schemas/Detail",
                "second": "#/components/schemas/Detail2"
            }
        })
    );
    assert!(schemas["Detail"].is_object());
    assert!(schemas["Detail2"].is_object());

    // 7. Recursive internally tagged enum
    assert_eq!(
        schemas["RecursiveNode"]["discriminator"],
        serde_json::json!({
            "propertyName": "node",
            "mapping": {
                "nested": "#/components/schemas/RecursiveNode"
            }
        })
    );

    // 8. Non-tagged enums omit `discriminator`
    assert!(schemas["ExternallyTagged"].get("discriminator").is_none());
    assert!(schemas["UntaggedUnion"].get("discriminator").is_none());
}

#[tokio::test]
async fn emits_multipart_and_form_encoding_objects() {
    use laravel::axum::Form;
    use laravel_rust_openapi_doc::{
        EncodingSpec, EncodingStyle, HeaderSpec, MediaTypeSpec, RequestBodySpec,
    };

    #[derive(Debug, Clone, Deserialize, Serialize, OpenApiSchema)]
    struct ChecksumAlgorithm(#[validate(one_of(["sha256", "sha512"]))] String);

    #[laravel::input]
    #[derive(Debug, OpenApiSchema)]
    struct MetadataPayload {
        caption: String,
    }

    #[allow(dead_code)]
    #[derive(Debug, Deserialize, OpenApiSchema)]
    struct FlattenedFormEncoding {
        #[openapi(encoding(style = "spaceDelimited", explode = false))]
        #[serde(rename = "extraScopes")]
        extra_scopes: Vec<String>,
    }

    #[laravel::input]
    #[derive(OpenApiSchema)]
    #[validate(anyone)]
    #[serde(rename_all = "camelCase")]
    struct RichMultipartUpload {
        /// Plain text field should not generate a redundant encoding entry.
        title: String,
        /// Multiple MIME types infer a comma-separated `contentType`.
        #[validate(file, image, mimes("image/png", "image/jpeg"))]
        profile_avatar: UploadedFile,
        /// `each(image)` on `Vec<UploadedFile>` infers `image/*`.
        #[validate(each(image))]
        gallery: Vec<UploadedFile>,
        /// `each(mimes(...))` on `Vec<UploadedFile>` infers comma-separated MIME types.
        #[validate(each(mimes("image/webp", "image/avif")))]
        thumbnails: Vec<UploadedFile>,
        /// Extension-only `mimes(...)` without `/` does not emit invalid MIME strings.
        #[validate(file, mimes("csv", "tsv"))]
        raw_export: UploadedFile,
        /// `#[validate(json)]` infers `contentType: "application/json"`.
        #[validate(json)]
        raw_metadata: String,
        /// Explicit `#[openapi(encoding(...))]` with headers (default string + typed schema),
        /// overrides inferred `image/*`.
        #[validate(file, image)]
        #[openapi(encoding(
            content_type = "image/webp",
            header(name = "X-File-Checksum", description = "Hex digest of uploaded file"),
            header(name = "X-Checksum-Alg", description = "Digest algorithm", schema = ChecksumAlgorithm),
        ))]
        hero_banner: UploadedFile,
        /// Explicit encoding on a JSON-serialized nested struct part.
        #[openapi(encoding(content_type = "application/json"))]
        metadata: MetadataPayload,
        /// Explicit `#[serde(rename = "...")]` wire name is used as the encoding key.
        #[validate(file, mimes("application/pdf"))]
        #[serde(rename = "attachedDoc")]
        attached_doc: UploadedFile,
    }

    #[allow(dead_code)]
    #[derive(Debug, Deserialize, OpenApiSchema)]
    struct FilterForm {
        #[openapi(encoding(style = "pipeDelimited", explode = false, allow_reserved = true))]
        tags: Vec<String>,
        #[openapi(encoding(style = "deep_object", explode = true))]
        filter: MetadataPayload,
        #[serde(flatten)]
        extra: FlattenedFormEncoding,
    }

    #[laravel::input]
    #[derive(OpenApiSchema)]
    #[validate(anyone)]
    struct JsonOnlyInput {
        #[validate(json)]
        raw_json: String,
        #[openapi(encoding(style = "form", explode = true))]
        tags: Vec<String>,
    }

    async fn upload_rich(Valid(_input): Valid<RichMultipartUpload>) -> NoContent {
        NoContent
    }

    async fn submit_form(Form(_input): Form<FilterForm>) -> NoContent {
        NoContent
    }

    async fn submit_json(Valid(_input): Valid<JsonOnlyInput>) -> NoContent {
        NoContent
    }

    async fn upload_with_route_overrides(Valid(_input): Valid<AvatarUploadInput>) -> NoContent {
        NoContent
    }

    async fn custom_body_handler(_req: Request) -> NoContent {
        NoContent
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config.section_mut::<OpenApiConfig>().title("Encoding API");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.post("/uploads/rich", upload_rich);
                    route.post("/forms/filter", submit_form);
                    route.post("/json-only", submit_json).encoding(
                        "tags",
                        EncodingSpec::new().style(EncodingStyle::PipeDelimited),
                    );
                    route
                        .post("/uploads/avatar", upload_with_route_overrides)
                        .encoding(
                            "avatar",
                            EncodingSpec::new()
                                .content_type("image/png, image/jpeg")
                                .header(
                                    "X-Upload-Token",
                                    HeaderSpec::new(serde_json::json!({ "type": "string" }))
                                        .description("Upload verification token"),
                                ),
                        )
                        .encodings([(
                            "label",
                            EncodingSpec::new().content_type("text/plain; charset=utf-8"),
                        )]);
                    route
                        .post("/uploads/custom", custom_body_handler)
                        .request_body_with(|registry| {
                            let meta = MetadataPayload::schema_ref(registry);
                            RequestBodySpec::from_media(
                                "multipart/mixed",
                                MediaTypeSpec::new(serde_json::json!({
                                    "type": "object",
                                    "properties": {
                                        "metadata": meta,
                                        "payload": { "type": "string", "contentMediaType": "application/octet-stream" }
                                    }
                                }))
                                .encoding(
                                    "metadata",
                                    EncodingSpec::new().content_type("application/json"),
                                )
                                .encoding(
                                    "payload",
                                    EncodingSpec::new().content_type("application/octet-stream"),
                                ),
                            )
                            .description("Custom multipart/mixed upload")
                        });
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // 1. Rich multipart upload: automatic inference + explicit `#[openapi(encoding(...))]` + flatten + rename_all
    let rich_media = &spec["paths"]["/api/uploads/rich"]["post"]["requestBody"]["content"]["multipart/form-data"];
    assert_eq!(
        rich_media["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/RichMultipartUpload" })
    );
    let rich_encoding = &rich_media["encoding"];
    assert!(rich_encoding.get("title").is_none());
    assert!(rich_encoding.get("rawExport").is_none());
    assert_eq!(
        rich_encoding["profileAvatar"],
        serde_json::json!({ "contentType": "image/png, image/jpeg" })
    );
    assert_eq!(
        rich_encoding["gallery"],
        serde_json::json!({ "contentType": "image/*" })
    );
    assert_eq!(
        rich_encoding["thumbnails"],
        serde_json::json!({ "contentType": "image/webp, image/avif" })
    );
    assert_eq!(
        rich_encoding["rawMetadata"],
        serde_json::json!({ "contentType": "application/json" })
    );
    assert_eq!(
        rich_encoding["heroBanner"],
        serde_json::json!({
            "contentType": "image/webp",
            "headers": {
                "X-File-Checksum": {
                    "description": "Hex digest of uploaded file",
                    "schema": { "type": "string" }
                },
                "X-Checksum-Alg": {
                    "description": "Digest algorithm",
                    "schema": { "$ref": "#/components/schemas/ChecksumAlgorithm" }
                }
            }
        })
    );
    assert_eq!(
        rich_encoding["metadata"],
        serde_json::json!({ "contentType": "application/json" })
    );
    assert_eq!(
        rich_encoding["attachedDoc"],
        serde_json::json!({ "contentType": "application/pdf" })
    );
    // Typed header schema was registered in `components.schemas`
    assert_eq!(
        spec["components"]["schemas"]["ChecksumAlgorithm"]["enum"],
        serde_json::json!(["sha256", "sha512"])
    );

    // 2. `Form<T>` emits `application/x-www-form-urlencoded` with encoding styles (including `#[serde(flatten)]`)
    let form_media = &spec["paths"]["/api/forms/filter"]["post"]["requestBody"]["content"]["application/x-www-form-urlencoded"];
    assert_eq!(
        form_media["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/FilterForm" })
    );
    assert_eq!(
        form_media["encoding"],
        serde_json::json!({
            "tags": {
                "style": "pipeDelimited",
                "explode": false,
                "allowReserved": true
            },
            "filter": {
                "style": "deepObject",
                "explode": true
            },
            "extraScopes": {
                "style": "spaceDelimited",
                "explode": false
            }
        })
    );

    // 3. `application/json` request bodies NEVER emit `encoding` (even with `#[validate(json)]`,
    //    `#[openapi(encoding(...))]`, or route `.encoding(...)`)
    let json_media =
        &spec["paths"]["/api/json-only"]["post"]["requestBody"]["content"]["application/json"];
    assert!(json_media.is_object());
    assert!(json_media.get("encoding").is_none());

    // 4. Route-level `.encoding(...)` / `.encodings(...)` attach to inferred multipart bodies
    let avatar_media = &spec["paths"]["/api/uploads/avatar"]["post"]["requestBody"]["content"]["multipart/form-data"];
    assert_eq!(
        avatar_media["encoding"],
        serde_json::json!({
            "avatar": {
                "contentType": "image/png, image/jpeg",
                "headers": {
                    "X-Upload-Token": {
                        "description": "Upload verification token",
                        "schema": { "type": "string" }
                    }
                }
            },
            "label": {
                "contentType": "text/plain; charset=utf-8"
            }
        })
    );

    // 5. Route-level `.request_body_with(...)` supports custom `multipart/*` media types with encodings
    let custom_rb = &spec["paths"]["/api/uploads/custom"]["post"]["requestBody"];
    assert_eq!(custom_rb["description"], "Custom multipart/mixed upload");
    assert_eq!(
        custom_rb["content"]["multipart/mixed"]["encoding"],
        serde_json::json!({
            "metadata": { "contentType": "application/json" },
            "payload": { "contentType": "application/octet-stream" }
        })
    );
}

#[tokio::test]
async fn supports_parameter_serialization_content_declarations_and_non_json_responses() {
    use laravel::http::Response;
    use laravel::routing::Action;
    use laravel_rust_openapi_doc::{
        ExampleSpec, HeaderSpec, MediaTypeSpec, OpenApiResource, ParameterLocation, ParameterSpec,
        ParameterStyle, ResponseSpec,
    };

    #[allow(dead_code)]
    #[derive(Debug, Serialize, Deserialize, OpenApiSchema)]
    struct FilterCriteria {
        status: String,
        min_score: Option<u32>,
    }

    #[allow(dead_code)]
    #[derive(Debug, Serialize, Deserialize, OpenApiSchema)]
    struct ReportDto {
        id: Uuid,
        total_rows: u64,
    }

    #[allow(dead_code)]
    #[derive(Debug, Serialize, Deserialize, OpenApiSchema)]
    struct ProblemDto {
        title: String,
        detail: String,
    }

    #[laravel::query]
    #[derive(OpenApiSchema)]
    struct SearchQuery {
        /// Free-text search term.
        #[openapi(example = "laravel")]
        q: Option<String>,
        /// Tag filter (overridden with pipeDelimited serialization on the handler).
        tags: Option<Vec<String>>,
    }

    #[openapi(
        summary = "Search reports with custom parameter serialization & content",
        parameter(
            name = "tags",
            in = "query",
            description = "Pipe-delimited list of tags",
            schema = Vec<String>,
            style = "pipeDelimited",
            explode = false,
            allow_reserved = true,
            allow_empty_value = false,
            example(name = "single", summary = "One tag", value = ["rust"]),
            example(name = "multi", summary = "Multiple tags", value = ["rust", "openapi"]),
        ),
        parameter(
            name = "filter",
            in = "query",
            description = "JSON-encoded structured filter",
            content_type = "application/json",
            schema = FilterCriteria,
        ),
        header(
            name = "X-Request-Id",
            description = "Client correlation ID",
            required,
            schema = Uuid,
            example = "550e8400-e29b-41d4-a716-446655440000",
        ),
        cookie(
            name = "preferred_locale",
            description = "UI locale preference",
            deprecated,
            example = "en-US",
        ),
        query(
            name = "include_archived",
            description = "Allow empty flag to include archived rows",
            allow_empty_value,
            schema = bool,
        ),
        response(
            status = 200,
            description = "Report in JSON or CSV",
            content(content_type = "application/json", body = ReportDto),
            content(
                content_type = "text/csv",
                body = String,
                example = "id,total_rows\n1,42"
            ),
            header(
                name = "X-Report-Version",
                description = "Schema version of the report",
                required,
                example = "2026-01",
            ),
            header(
                name = "X-Row-Count",
                description = "Total rows returned",
                schema = u64,
            ),
        ),
        response(
            status = 304,
            description = "Not Modified",
            header(name = "ETag", description = "Current entity tag", required),
        ),
    )]
    async fn search_reports(Query(_q): Query<SearchQuery>) -> Response {
        Response::default()
    }

    #[openapi(
        summary = "Download invoice PDF",
        parameter(
            name = "invoice",
            in = "path",
            description = "Invoice ID in matrix path format",
            schema = u64,
            style = "matrix",
            explode = false,
            example = 1042,
        ),
        response(
            status = 200,
            description = "Invoice PDF document",
            content_type = "application/pdf",
            header(
                name = "Content-Disposition",
                description = "Attachment filename",
                required,
                example = "attachment; filename=\"invoice-1042.pdf\"",
            ),
        ),
    )]
    async fn download_invoice(Params(_invoice): Params<u64>) -> Response {
        Response::default()
    }

    #[openapi(header(name = "X-Tenant-Id", description = "Handler tenant header", required))]
    async fn show_item() -> Json<ReportDto> {
        Json(ReportDto {
            id: Uuid::nil(),
            total_rows: 10,
        })
    }

    async fn archive_entries(Params(_year): Params<Option<u16>>) -> NoContent {
        NoContent
    }

    async fn widget_index() -> NoContent {
        NoContent
    }

    async fn widget_show(Params(_widget): Params<u64>) -> NoContent {
        NoContent
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Parameters & Media Responses API");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route
                    .openapi()
                    .parameter(
                        ParameterSpec::header(
                            "X-Api-Version",
                            serde_json::json!({ "type": "string" }),
                        )
                        .description("Group-level API version header")
                        .example(serde_json::json!("2026-01")),
                    )
                    .group(|route| {
                        route.get("/reports", search_reports);
                        route.get("/invoices/{invoice}", download_invoice);

                        // Route-level overrides: case-insensitive header override, ad-hoc params,
                        // `parameter_with` using `content`, `media_response`, `response_with`,
                        // and `response_header` / `response_header_with` preserving inferred 200 JSON body.
                        route
                            .get("/items/current", show_item)
                            .parameter(
                                ParameterSpec::header(
                                    "x-tenant-id",
                                    serde_json::json!({ "type": "string", "format": "uuid" }),
                                )
                                .description("Route-overridden tenant header")
                                .required(true),
                            )
                            .header_param::<Uuid>("X-Idempotency-Key", "Idempotency token", false)
                            .cookie_param::<String>(
                                "session_region",
                                "Sticky routing region",
                                false,
                            )
                            .query_param::<u32>("limit", "Max rows to return", false)
                            .parameter_with(|registry| {
                                ParameterSpec::with_content(
                                    "advanced_filter",
                                    ParameterLocation::Query,
                                    "application/json",
                                    MediaTypeSpec::new(FilterCriteria::schema_ref(registry)),
                                )
                                .description("Route-level JSON content query parameter")
                            })
                            .media_response::<ProblemDto>(
                                "400",
                                "application/problem+json",
                                "Invalid filter criteria",
                            )
                            .response_with("406", |registry| {
                                ResponseSpec::media(
                                    "Not Acceptable",
                                    "application/problem+json",
                                    ProblemDto::schema_ref(registry),
                                )
                                .header(
                                    "Vary",
                                    HeaderSpec::new(serde_json::json!({ "type": "string" }))
                                        .example(serde_json::json!("Accept")),
                                )
                            })
                            .response_header(
                                "200",
                                "ETag",
                                HeaderSpec::new(serde_json::json!({ "type": "string" }))
                                    .description("Strong entity tag")
                                    .required(true),
                            )
                            .response_header_with("200", "X-Trace-Id", |registry| {
                                HeaderSpec::new(Uuid::schema_ref(registry))
                                    .description("Distributed trace ID")
                            });

                        // Optional trailing path parameter override should only appear on `/archive/{year}`,
                        // not on `/archive`.
                        route.get("/archive/{year?}", archive_entries).parameter(
                            ParameterSpec::path("year", serde_json::json!({ "type": "integer" }))
                                .description("Archive year")
                                .style(ParameterStyle::Label)
                                .named_example("y2026", ExampleSpec::new(serde_json::json!(2026))),
                        );

                        // Resource-level `.parameter(...)` and `.parameter_for(...)`
                        route
                            .resource(
                                "widgets",
                                OpenApiResource::new().index(widget_index).show(widget_show),
                            )
                            .parameter(
                                ParameterSpec::header(
                                    "X-Widget-Scope",
                                    serde_json::json!({ "type": "string" }),
                                )
                                .description("Applies to all widget actions"),
                            )
                            .parameter_for(
                                Action::Show,
                                ParameterSpec::query(
                                    "include_deleted",
                                    serde_json::json!({ "type": "boolean" }),
                                )
                                .description("Show-only query flag"),
                            );
                    });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // 1. `/api/reports`: handler `#[openapi(...)]` params, serialization, content, examples, multi-media response & headers
    let reports_op = &spec["paths"]["/api/reports"]["get"];
    let report_params = reports_op["parameters"].as_array().unwrap();

    // `q` from `Query<SearchQuery>` hoisted its `#[openapi(example = "laravel")]` onto ParameterSpec.example
    let q_param = report_params
        .iter()
        .find(|p| p["name"] == "q" && p["in"] == "query")
        .expect("q param from Query<SearchQuery>");
    assert_eq!(q_param["example"], "laravel");
    assert!(q_param["schema"].get("example").is_none());

    // `tags` was overridden by `#[openapi(parameter(...))]` with pipeDelimited + named examples
    let tags_param = report_params
        .iter()
        .find(|p| p["name"] == "tags" && p["in"] == "query")
        .expect("tags param");
    assert_eq!(tags_param["description"], "Pipe-delimited list of tags");
    assert_eq!(tags_param["style"], "pipeDelimited");
    assert_eq!(tags_param["explode"], false);
    assert_eq!(tags_param["allowReserved"], true);
    assert_eq!(tags_param["allowEmptyValue"], false);
    assert_eq!(
        tags_param["examples"]["single"],
        serde_json::json!({ "summary": "One tag", "value": ["rust"] })
    );
    assert_eq!(
        tags_param["examples"]["multi"],
        serde_json::json!({ "summary": "Multiple tags", "value": ["rust", "openapi"] })
    );
    assert!(tags_param.get("example").is_none());
    // Ensure `tags` was deduplicated (upserted, not duplicated)
    assert_eq!(
        report_params
            .iter()
            .filter(|p| p["name"] == "tags" && p["in"] == "query")
            .count(),
        1
    );

    // `filter` uses `content` (no `schema`) and registers `FilterCriteria` in `components.schemas`
    let filter_param = report_params
        .iter()
        .find(|p| p["name"] == "filter" && p["in"] == "query")
        .expect("filter content param");
    assert!(filter_param.get("schema").is_none());
    assert_eq!(
        filter_param["content"]["application/json"]["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/FilterCriteria" })
    );
    assert!(spec["components"]["schemas"]["FilterCriteria"].is_object());

    // Ad-hoc `header(...)`, `cookie(...)`, `query(...)`, plus inherited group header `X-Api-Version`
    let req_id = report_params
        .iter()
        .find(|p| p["name"] == "X-Request-Id" && p["in"] == "header")
        .expect("X-Request-Id header");
    assert_eq!(req_id["required"], true);
    assert_eq!(
        req_id["schema"],
        serde_json::json!({ "type": "string", "format": "uuid" })
    );
    assert_eq!(req_id["example"], "550e8400-e29b-41d4-a716-446655440000");

    let cookie = report_params
        .iter()
        .find(|p| p["name"] == "preferred_locale" && p["in"] == "cookie")
        .expect("preferred_locale cookie");
    assert_eq!(cookie["deprecated"], true);
    assert_eq!(cookie["example"], "en-US");

    let include_archived = report_params
        .iter()
        .find(|p| p["name"] == "include_archived" && p["in"] == "query")
        .expect("include_archived query");
    assert_eq!(include_archived["allowEmptyValue"], true);
    assert_eq!(include_archived["schema"]["type"], "boolean");

    let api_ver = report_params
        .iter()
        .find(|p| p["name"] == "X-Api-Version" && p["in"] == "header")
        .expect("inherited X-Api-Version header");
    assert_eq!(api_ver["example"], "2026-01");

    // Multi-media response + headers on `/api/reports`
    let reports_200 = &reports_op["responses"]["200"];
    assert_eq!(reports_200["description"], "Report in JSON or CSV");
    assert_eq!(
        reports_200["content"]["application/json"]["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/ReportDto" })
    );
    assert_eq!(
        reports_200["content"]["text/csv"],
        serde_json::json!({
            "schema": { "type": "string" },
            "example": "id,total_rows\n1,42"
        })
    );
    assert_eq!(
        reports_200["headers"]["X-Report-Version"],
        serde_json::json!({
            "description": "Schema version of the report",
            "required": true,
            "schema": { "type": "string" },
            "example": "2026-01"
        })
    );
    assert_eq!(
        reports_200["headers"]["X-Row-Count"]["schema"]["type"],
        "integer"
    );

    // Empty-body `304` response with header
    let reports_304 = &reports_op["responses"]["304"];
    assert!(reports_304.get("content").is_none());
    assert_eq!(reports_304["headers"]["ETag"]["required"], true);

    // 2. `/api/invoices/{invoice}`: matrix path parameter override + binary PDF response + header
    let invoice_op = &spec["paths"]["/api/invoices/{invoice}"]["get"];
    let invoice_param = invoice_op["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "invoice" && p["in"] == "path")
        .expect("invoice path param");
    assert_eq!(invoice_param["required"], true);
    assert_eq!(invoice_param["style"], "matrix");
    assert_eq!(invoice_param["explode"], false);
    assert_eq!(invoice_param["example"], 1042);

    let invoice_200 = &invoice_op["responses"]["200"];
    assert_eq!(
        invoice_200["content"]["application/pdf"]["schema"],
        serde_json::json!({
            "type": "string",
            "contentMediaType": "application/pdf"
        })
    );
    assert_eq!(
        invoice_200["headers"]["Content-Disposition"]["required"],
        true
    );

    // 3. `/api/items/current`: route-level overrides, ad-hoc typed params, non-JSON responses, and response headers
    let item_op = &spec["paths"]["/api/items/current"]["get"];
    let item_params = item_op["parameters"].as_array().unwrap();

    // Case-insensitive header override: route `x-tenant-id` replaced handler `X-Tenant-Id`
    let tenant_headers: Vec<&serde_json::Value> = item_params
        .iter()
        .filter(|p| {
            p["in"] == "header"
                && p["name"]
                    .as_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case("x-tenant-id"))
        })
        .collect();
    assert_eq!(tenant_headers.len(), 1);
    assert_eq!(
        tenant_headers[0]["description"],
        "Route-overridden tenant header"
    );
    assert_eq!(tenant_headers[0]["schema"]["format"], "uuid");

    assert!(item_params.iter().any(|p| p["name"] == "X-Idempotency-Key"
        && p["in"] == "header"
        && p["schema"]["format"] == "uuid"));
    assert!(
        item_params
            .iter()
            .any(|p| p["name"] == "session_region" && p["in"] == "cookie")
    );
    assert!(
        item_params.iter().any(|p| p["name"] == "limit"
            && p["in"] == "query"
            && p["schema"]["type"] == "integer")
    );
    let adv = item_params
        .iter()
        .find(|p| p["name"] == "advanced_filter" && p["in"] == "query")
        .expect("advanced_filter content param");
    assert!(adv.get("schema").is_none());
    assert_eq!(
        adv["content"]["application/json"]["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/FilterCriteria" })
    );

    // Route `.response_header` / `.response_header_with` preserved inferred `Json<ReportDto>` 200 body
    let item_200 = &item_op["responses"]["200"];
    assert_eq!(
        item_200["content"]["application/json"]["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/ReportDto" })
    );
    assert_eq!(item_200["headers"]["ETag"]["required"], true);
    assert_eq!(
        item_200["headers"]["X-Trace-Id"]["schema"]["format"],
        "uuid"
    );

    // Route `.media_response` and `.response_with`
    assert_eq!(
        item_op["responses"]["400"]["content"]["application/problem+json"]["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/ProblemDto" })
    );
    assert_eq!(
        item_op["responses"]["406"]["content"]["application/problem+json"]["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/ProblemDto" })
    );
    assert_eq!(
        item_op["responses"]["406"]["headers"]["Vary"]["example"],
        "Accept"
    );

    // 4. Optional path parameter override only attaches to `/api/archive/{year}`, not `/api/archive`
    let archive_base_params = spec["paths"]["/api/archive"]["get"]["parameters"]
        .as_array()
        .unwrap();
    assert!(!archive_base_params.iter().any(|p| p["in"] == "path"));

    let archive_year_params = spec["paths"]["/api/archive/{year}"]["get"]["parameters"]
        .as_array()
        .unwrap();
    let year_param = archive_year_params
        .iter()
        .find(|p| p["name"] == "year" && p["in"] == "path")
        .expect("year path param");
    assert_eq!(year_param["required"], true);
    assert_eq!(year_param["style"], "label");
    assert_eq!(year_param["examples"]["y2026"]["value"], 2026);

    // 5. Resource routes inherit group parameters and apply `.parameter(...)` / `.parameter_for(...)`
    let widget_index_params = spec["paths"]["/api/widgets"]["get"]["parameters"]
        .as_array()
        .unwrap();
    assert!(
        widget_index_params
            .iter()
            .any(|p| p["name"] == "X-Api-Version" && p["in"] == "header")
    );
    assert!(
        widget_index_params
            .iter()
            .any(|p| p["name"] == "X-Widget-Scope" && p["in"] == "header")
    );
    assert!(
        !widget_index_params
            .iter()
            .any(|p| p["name"] == "include_deleted")
    );

    let widget_show_params = spec["paths"]["/api/widgets/{widget}"]["get"]["parameters"]
        .as_array()
        .unwrap();
    assert!(
        widget_show_params
            .iter()
            .any(|p| p["name"] == "X-Widget-Scope" && p["in"] == "header")
    );
    assert!(
        widget_show_params
            .iter()
            .any(|p| p["name"] == "include_deleted" && p["in"] == "query")
    );
}

#[tokio::test]
async fn supports_example_objects_component_examples_and_request_body_metadata() {
    #[laravel::input]
    #[derive(OpenApiSchema)]
    #[validate(anyone)]
    struct CreateProjectInput {
        #[validate(required, min_length(2))]
        name: String,
        #[validate(required, email)]
        owner_email: String,
    }

    #[derive(serde::Serialize, OpenApiSchema)]
    struct ProjectView {
        id: u64,
        name: String,
    }

    #[openapi(
        summary = "Create project with named body examples",
        request_body(
            description = "Project payload to create",
            example(
                name = "minimal",
                summary = "Minimal project",
                description = "Contains only required fields",
                value = { "name": "Acme", "owner_email": "alice@example.com" }
            ),
            example(
                name = "external",
                summary = "External payload",
                external_value = "https://example.com/examples/project.json"
            ),
            example(
                name = "shared",
                component = "DefaultProject"
            )
        )
    )]
    async fn store_named(Valid(_input): Valid<CreateProjectInput>) -> Created<ProjectView> {
        Created(ProjectView {
            id: 1,
            name: "Acme".to_owned(),
        })
    }

    #[openapi(
        summary = "Quick create with singular example and optional body",
        request_body(
            description = "Optional quick-create payload",
            required = false,
            example = { "name": "Quick", "owner_email": "quick@example.com" }
        )
    )]
    async fn store_quick(Valid(_input): Valid<CreateProjectInput>) -> Created<ProjectView> {
        Created(ProjectView {
            id: 2,
            name: "Quick".to_owned(),
        })
    }

    #[openapi(
        summary = "Import projects in JSON or CSV",
        request_body(
            description = "Multi-format import payload",
            required,
            content(
                content_type = "application/json",
                body = CreateProjectInput,
                example = { "name": "Bulk", "owner_email": "bulk@example.com" }
            ),
            content(
                content_type = "text/csv",
                body = String,
                example(
                    name = "two_rows",
                    summary = "Two CSV rows",
                    value = "name,owner_email\nAlpha,a@example.com\nBeta,b@example.com"
                )
            )
        ),
        response(
            status = 200,
            description = "Import accepted",
            body = ProjectView,
            example(
                name = "imported",
                summary = "Imported project",
                value = { "id": 10, "name": "Bulk" }
            ),
            header(
                name = "X-Import-Id",
                description = "Background import job identifier",
                required,
                example(name = "sample", summary = "Sample job ID", value = "imp_01"),
                example(name = "shared", component = "SharedImportHeader")
            )
        )
    )]
    async fn import_projects(_req: laravel::http::Request) -> laravel::http::Response {
        laravel::http::Response::default()
    }

    async fn store_fluent(Valid(_input): Valid<CreateProjectInput>) -> Created<ProjectView> {
        Created(ProjectView {
            id: 3,
            name: "Fluent".to_owned(),
        })
    }

    #[openapi(
        request_body(
            description = "Handler description",
            example = { "name": "FromHandler", "owner_email": "h@example.com" }
        ),
        header(
            name = "X-Region",
            description = "Routing region",
            example(name = "us", component = "UsRegion")
        )
    )]
    async fn store_overridden(Valid(_input): Valid<CreateProjectInput>) -> Created<ProjectView> {
        Created(ProjectView {
            id: 4,
            name: "Overridden".to_owned(),
        })
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Examples & RequestBody API")
                .example_component(
                    "DefaultProject",
                    ExampleSpec::new(serde_json::json!({
                        "name": "Starter",
                        "owner_email": "starter@example.com"
                    }))
                    .summary("Default starter project")
                    .description("Reusable project example in components.examples"),
                )
                .example_components([
                    (
                        "SharedImportHeader",
                        ExampleSpec::new(serde_json::json!("imp_shared_99"))
                            .summary("Reusable import header ID"),
                    ),
                    (
                        "UsRegion",
                        ExampleSpec::new(serde_json::json!("us-east-1")).summary("US East region"),
                    ),
                ]);
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.post("/projects", store_named);
                    route.post("/projects/quick", store_quick);
                    route.post("/imports", import_projects);

                    // Route-level fluent API setting RequestBodySpec.description, required,
                    // MediaTypeSpec.example, and response examples on inferred bodies/responses.
                    route
                        .post("/projects/fluent", store_fluent)
                        .request_body_description("Fluent project creation payload")
                        .request_body_required(false)
                        .request_body_example(serde_json::json!({
                            "name": "FluentCo",
                            "owner_email": "fluent@example.com"
                        }))
                        .response_example("201", serde_json::json!({ "id": 3, "name": "FluentCo" }))
                        .response_named_example(
                            "422",
                            "missing_name",
                            ExampleSpec::new(serde_json::json!({
                                "message": "The name field is required.",
                                "errors": { "name": ["The name field is required."] }
                            }))
                            .summary("Missing project name"),
                        )
                        .response_example(
                            "400",
                            serde_json::json!({ "message": "Malformed JSON payload" }),
                        );

                    // Route-level overrides take precedence over handler `#[openapi(request_body(...))]`
                    // and switch singular `example` -> named `examples` cleanly.
                    route
                        .post("/projects/override", store_overridden)
                        .request_body_description("Route-overridden description")
                        .request_body_examples([
                            ("shared", ExampleSpec::component("DefaultProject")),
                            (
                                "custom",
                                ExampleSpec::new(serde_json::json!({
                                    "name": "Custom",
                                    "owner_email": "c@example.com"
                                }))
                                .summary("Custom route example"),
                            ),
                        ])
                        .response_examples(
                            "201",
                            [(
                                "created",
                                ExampleSpec::new(serde_json::json!({
                                    "id": 4,
                                    "name": "Custom"
                                }))
                                .summary("Created custom project"),
                            )],
                        );
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // 1. `components.examples` contains all registered reusable examples
    assert_eq!(
        spec["components"]["examples"]["DefaultProject"],
        serde_json::json!({
            "summary": "Default starter project",
            "description": "Reusable project example in components.examples",
            "value": { "name": "Starter", "owner_email": "starter@example.com" }
        })
    );
    assert_eq!(
        spec["components"]["examples"]["SharedImportHeader"]["value"],
        "imp_shared_99"
    );
    assert_eq!(
        spec["components"]["examples"]["UsRegion"]["value"],
        "us-east-1"
    );

    // 2. `POST /api/projects`: handler `#[openapi(request_body(...))]` augmented inferred `Valid<CreateProjectInput>`
    let named_body = &spec["paths"]["/api/projects"]["post"]["requestBody"];
    assert_eq!(named_body["description"], "Project payload to create");
    assert_eq!(named_body["required"], true);
    assert_eq!(
        named_body["content"]["application/json"]["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/CreateProjectInput" })
    );
    assert!(
        named_body["content"]["application/json"]
            .get("example")
            .is_none()
    );
    assert_eq!(
        named_body["content"]["application/json"]["examples"]["minimal"],
        serde_json::json!({
            "summary": "Minimal project",
            "description": "Contains only required fields",
            "value": { "name": "Acme", "owner_email": "alice@example.com" }
        })
    );
    assert_eq!(
        named_body["content"]["application/json"]["examples"]["external"],
        serde_json::json!({
            "summary": "External payload",
            "externalValue": "https://example.com/examples/project.json"
        })
    );
    assert_eq!(
        named_body["content"]["application/json"]["examples"]["shared"],
        serde_json::json!({ "$ref": "#/components/examples/DefaultProject" })
    );
    // Inferred 422 response is preserved
    assert!(spec["paths"]["/api/projects"]["post"]["responses"]["422"].is_object());

    // 3. `POST /api/projects/quick`: singular JSON object example + `required = false`
    let quick_body = &spec["paths"]["/api/projects/quick"]["post"]["requestBody"];
    assert_eq!(quick_body["description"], "Optional quick-create payload");
    assert_eq!(quick_body["required"], false);
    assert_eq!(
        quick_body["content"]["application/json"]["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/CreateProjectInput" })
    );
    assert_eq!(
        quick_body["content"]["application/json"]["example"],
        serde_json::json!({ "name": "Quick", "owner_email": "quick@example.com" })
    );
    assert!(
        quick_body["content"]["application/json"]
            .get("examples")
            .is_none()
    );

    // 4. `POST /api/imports`: explicit multi-media request body + response & header named examples
    let import_op = &spec["paths"]["/api/imports"]["post"];
    assert_eq!(
        import_op["requestBody"]["description"],
        "Multi-format import payload"
    );
    assert_eq!(import_op["requestBody"]["required"], true);
    assert_eq!(
        import_op["requestBody"]["content"]["application/json"]["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/CreateProjectInput" })
    );
    assert_eq!(
        import_op["requestBody"]["content"]["application/json"]["example"],
        serde_json::json!({ "name": "Bulk", "owner_email": "bulk@example.com" })
    );
    assert_eq!(
        import_op["requestBody"]["content"]["text/csv"]["examples"]["two_rows"]["summary"],
        "Two CSV rows"
    );
    assert_eq!(
        import_op["responses"]["200"]["content"]["application/json"]["examples"]["imported"],
        serde_json::json!({
            "summary": "Imported project",
            "value": { "id": 10, "name": "Bulk" }
        })
    );
    assert_eq!(
        import_op["responses"]["200"]["headers"]["X-Import-Id"]["examples"],
        serde_json::json!({
            "sample": { "summary": "Sample job ID", "value": "imp_01" },
            "shared": { "$ref": "#/components/examples/SharedImportHeader" }
        })
    );

    // 5. `POST /api/projects/fluent`: route-level fluent description/examples on inferred body & responses
    let fluent_op = &spec["paths"]["/api/projects/fluent"]["post"];
    assert_eq!(
        fluent_op["requestBody"]["description"],
        "Fluent project creation payload"
    );
    assert_eq!(fluent_op["requestBody"]["required"], false);
    assert_eq!(
        fluent_op["requestBody"]["content"]["application/json"]["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/CreateProjectInput" })
    );
    assert_eq!(
        fluent_op["requestBody"]["content"]["application/json"]["example"],
        serde_json::json!({ "name": "FluentCo", "owner_email": "fluent@example.com" })
    );
    assert_eq!(
        fluent_op["responses"]["201"]["content"]["application/json"]["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/ProjectView" })
    );
    assert_eq!(
        fluent_op["responses"]["201"]["content"]["application/json"]["example"],
        serde_json::json!({ "id": 3, "name": "FluentCo" })
    );
    assert_eq!(
        fluent_op["responses"]["422"]["content"]["application/problem+json"]["examples"]["missing_name"]
            ["summary"],
        "Missing project name"
    );
    assert_eq!(
        fluent_op["responses"]["400"]["content"]["application/problem+json"]["example"],
        serde_json::json!({ "message": "Malformed JSON payload" })
    );

    // 6. `POST /api/projects/override`: route overrides handler body description & switches singular -> named
    let override_op = &spec["paths"]["/api/projects/override"]["post"];
    assert_eq!(
        override_op["requestBody"]["description"],
        "Route-overridden description"
    );
    assert!(
        override_op["requestBody"]["content"]["application/json"]
            .get("example")
            .is_none()
    );
    assert_eq!(
        override_op["requestBody"]["content"]["application/json"]["examples"]["shared"],
        serde_json::json!({ "$ref": "#/components/examples/DefaultProject" })
    );
    assert_eq!(
        override_op["requestBody"]["content"]["application/json"]["examples"]["custom"]["summary"],
        "Custom route example"
    );
    assert_eq!(
        override_op["responses"]["201"]["content"]["application/json"]["examples"]["created"]["value"],
        serde_json::json!({ "id": 4, "name": "Custom" })
    );
    let region_param = override_op["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "X-Region" && p["in"] == "header")
        .expect("X-Region header param");
    assert_eq!(
        region_param["examples"]["us"],
        serde_json::json!({ "$ref": "#/components/examples/UsRegion" })
    );
}

#[tokio::test]
async fn supports_openapi_3_1_extensions_root_fields_all_components_references_links_and_rich_headers()
 {
    use laravel::http::{Created, Json, Response};
    use laravel_rust_openapi_doc::{
        CallbackSpec, Contact, ExampleSpec, ExternalDocumentation, HeaderSpec,
        JSON_SCHEMA_DIALECT_2020_12, License, LinkSpec, MediaTypeSpec, OperationSpec,
        ParameterSpec, ParameterStyle, PathItem, Reference, RequestBodySpec, ResponseSpec,
        SecurityScheme, Server, ServerVariable, Tag,
    };

    #[derive(serde::Serialize, serde::Deserialize, OpenApiSchema)]
    struct OrderItemDto {
        id: u64,
        sku: String,
    }

    #[derive(serde::Serialize, serde::Deserialize, OpenApiSchema)]
    struct HeaderMetaDto {
        trace_version: u8,
    }

    #[openapi(
        operation_id = "orders.create_full",
        summary = "Create an order using reusable components",
        external_docs(
            url = "https://docs.example.com/orders/create",
            description = "Order creation specification"
        ),
        extension(key = "x-stability", value = "stable"),
        extension(key = "cost", value = 2),
        parameter(
            component = "TenantHeader",
            summary = "Tenant identifier",
            description = "Override sibling description for tenant header"
        ),
        request_body(
            component = "OrderPayload",
            summary = "Order body",
            description = "Reusable order payload reference"
        ),
        response(
            status = 201,
            description = "Order created",
            body = OrderItemDto,
            header(
                name = "X-Trace-Tags",
                description = "Comma-separated trace tags",
                required,
                deprecated = false,
                style = "simple",
                explode = true,
                schema = Vec<String>,
                example = ["edge", "primary"]
            ),
            header(
                name = "X-Trace-Meta",
                description = "JSON-encoded trace metadata",
                content_type = "application/json",
                schema = HeaderMetaDto
            ),
            header(
                name = "X-Rate-Policy",
                component = "RatePolicyHeader",
                summary = "Rate limit policy"
            ),
            link(
                name = "GetCreatedOrder",
                operation_id = "orders.get_full",
                parameter(name = "order", value = "$response.body#/id"),
                request_body = { "expand": true },
                description = "Fetch the newly created order",
                server = "https://orders.example.com"
            ),
            link(
                name = "SharedOrderLink",
                component = "OrderSelfLink",
                summary = "Shared link",
                description = "Points to the shared link component"
            )
        ),
        response(
            status = 404,
            component = "NotFoundResponse",
            summary = "Order resource missing",
            description = "Returned if a referenced item does not exist"
        )
    )]
    async fn create_order() -> Created<OrderItemDto> {
        Created(OrderItemDto {
            id: 1,
            sku: "SKU-1".to_owned(),
        })
    }

    #[openapi(operation_id = "orders.get_full")]
    async fn show_order() -> Json<OrderItemDto> {
        Json(OrderItemDto {
            id: 1,
            sku: "SKU-1".to_owned(),
        })
    }

    async fn fluent_order_action() -> Response {
        Response::default()
    }

    let app = Application::configure()
        .with_providers(|providers| {
            providers.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Full OpenAPI 3.1 API")
                .version("3.1.0")
                .contact(
                    Contact::new()
                        .name("Platform Team")
                        .email("platform@example.com")
                        .extension("x-pager", serde_json::json!("tier-1")),
                )
                .license(
                    License::new("MIT")
                        .identifier("MIT")
                        .extension("x-osi-approved", serde_json::json!(true)),
                )
                .info_extension("x-logo", serde_json::json!({ "url": "https://example.com/logo.svg" }))
                .json_schema_dialect(JSON_SCHEMA_DIALECT_2020_12)
                .external_docs(
                    ExternalDocumentation::new("https://docs.example.com")
                        .description("Primary developer portal")
                        .extension("x-portal", serde_json::json!("public")),
                )
                .extension("x-api-family", serde_json::json!("commerce"))
                .component_extension("x-registry", serde_json::json!("central"))
                .server(
                    Server::new("https://{region}.api.example.com")
                        .description("Regional gateway")
                        .variable(
                            "region",
                            ServerVariable::new("us")
                                .enum_values(["us", "eu"])
                                .extension("x-default-pop", serde_json::json!("iad")),
                        )
                        .extension("x-edge", serde_json::json!(true)),
                )
                .tag(
                    Tag::new("Orders")
                        .description("Order lifecycle")
                        .external_docs(
                            ExternalDocumentation::new("https://docs.example.com/orders")
                                .description("Order API guide"),
                        )
                        .extension("x-displayName", serde_json::json!("Orders & Fulfillment")),
                )
                // All 10 OpenAPI 3.1.0 `components` collections
                .schema_component("CursorToken", serde_json::json!({ "type": "string", "minLength": 1 }))
                .response_component_with("NotFoundResponse", |_| {
                    ResponseSpec::json(
                        "Resource not found",
                        serde_json::json!({ "type": "object", "properties": { "message": { "type": "string" } } }),
                    )
                })
                .parameter_component(
                    "TenantHeader",
                    ParameterSpec::header("X-Tenant-Id", serde_json::json!({ "type": "string" }))
                        .required(true),
                )
                .example_component(
                    "SampleOrder",
                    ExampleSpec::new(serde_json::json!({ "id": 1, "sku": "SKU-1" }))
                        .summary("Sample order"),
                )
                .request_body_component_with("OrderPayload", |registry| {
                    RequestBodySpec::json(OrderItemDto::schema_ref(registry))
                        .description("Reusable order payload")
                })
                .header_component(
                    "RatePolicyHeader",
                    HeaderSpec::new(serde_json::json!({ "type": "string" }))
                        .description("Active rate limit policy")
                        .style(ParameterStyle::Simple)
                        .explode(false),
                )
                .security_scheme(
                    "BearerAuth",
                    SecurityScheme::bearer_jwt("JWT bearer")
                        .extension("x-issuer", serde_json::json!("https://auth.example.com")),
                )
                .security_scheme_ref(
                    "BearerAlias",
                    Reference::security_scheme("BearerAuth").description("Alias to BearerAuth"),
                )
                .link_component(
                    "OrderSelfLink",
                    LinkSpec::operation_ref("#/paths/~1api~1orders~1{order}/get")
                        .parameter("order", serde_json::json!("$response.body#/id")),
                )
                .callback_component(
                    "OrderUpdatedCallback",
                    CallbackSpec::post(
                        "{$request.body#/webhookUrl}",
                        OperationSpec::new().response("204", ResponseSpec::empty("No Content")),
                    ),
                )
                .path_item_component(
                    "ExternalHealthPath",
                    PathItem::new()
                        .summary("Shared health endpoint")
                        .get(OperationSpec::new().response("200", ResponseSpec::empty("Healthy"))),
                )
                // Path-level metadata merged onto `/api/orders/{order}` and standalone `$ref` PathItem
                .path_item(
                    "/api/orders/{order}",
                    PathItem::new()
                        .summary("Single order resource")
                        .description("Shared path-level metadata for order operations")
                        .server(Server::new("https://orders.api.example.com"))
                        .parameter(Reference::parameter("TenantHeader").summary("Shared tenant"))
                        .extension("x-path-tier", serde_json::json!("core")),
                )
                .path_item("/api/health-shared", PathItem::component("ExternalHealthPath"));
        })
        .with_routing(|routing, _| {
            routing.api(|route| {
                route
                    .openapi()
                    .tag("Orders")
                    .extension("x-group-ext", serde_json::json!("from-group"))
                    .extension("x-override-me", serde_json::json!("group"))
                    .group(|route| {
                        route
                            .post("/orders", create_order)
                            .extension("x-override-me", serde_json::json!("route"));

                        route.get("/orders/{order}", show_order);

                        route
                            .post("/orders/fluent", fluent_order_action)
                            .external_docs(
                                ExternalDocumentation::new("https://docs.example.com/fluent")
                                    .description("Fluent docs"),
                            )
                            .parameter(
                                Reference::parameter("TenantHeader")
                                    .summary("Fluent tenant ref"),
                            )
                            .request_body(
                                Reference::request_body("OrderPayload")
                                    .description("Fluent body ref"),
                            )
                            .response(
                                "200",
                                ResponseSpec::json("OK", serde_json::json!({ "type": "object" }))
                                    .header(
                                        "X-Fluent-Header",
                                        HeaderSpec::with_content(
                                            "application/json",
                                            MediaTypeSpec::new(serde_json::json!({ "type": "object" })),
                                        )
                                        .required(true)
                                        .deprecated(true)
                                        .named_example(
                                            "sample",
                                            Reference::example("SampleOrder"),
                                        ),
                                    ),
                            )
                            .response_header(
                                "200",
                                "X-Ref-Header",
                                Reference::header("RatePolicyHeader").summary("Ref header"),
                            )
                            .response_link(
                                "200",
                                "NextOrder",
                                LinkSpec::operation_id("orders.get_full")
                                    .parameter("order", serde_json::json!("$response.body#/id"))
                                    .description("Fluent response link"),
                            )
                            .response_link(
                                "200",
                                "RefLink",
                                Reference::link("OrderSelfLink").summary("Fluent ref link"),
                            )
                            .response(
                                "404",
                                Reference::response("NotFoundResponse").summary("Fluent 404 ref"),
                            )
                            .callback(
                                "onUpdate",
                                Reference::callback("OrderUpdatedCallback")
                                    .summary("Fluent callback ref"),
                            )
                            .extension("x-fluent", serde_json::json!(true));
                    });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // Root fields & extensions
    assert_eq!(spec["jsonSchemaDialect"], JSON_SCHEMA_DIALECT_2020_12);
    assert_eq!(spec["externalDocs"]["url"], "https://docs.example.com");
    assert_eq!(spec["externalDocs"]["x-portal"], "public");
    assert_eq!(spec["x-api-family"], "commerce");
    assert_eq!(
        spec["info"]["x-logo"]["url"],
        "https://example.com/logo.svg"
    );
    assert_eq!(spec["info"]["contact"]["x-pager"], "tier-1");
    assert_eq!(spec["info"]["license"]["x-osi-approved"], true);
    assert_eq!(spec["servers"][0]["x-edge"], true);
    assert_eq!(
        spec["servers"][0]["variables"]["region"]["x-default-pop"],
        "iad"
    );
    assert_eq!(
        spec["tags"][0]["externalDocs"]["url"],
        "https://docs.example.com/orders"
    );
    assert_eq!(spec["tags"][0]["x-displayName"], "Orders & Fulfillment");

    // All 10 OpenAPI 3.1.0 components collections + components extension
    let components = &spec["components"];
    assert_eq!(components["x-registry"], "central");
    for section in [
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
            components[section].is_object() && !components[section].as_object().unwrap().is_empty(),
            "expected non-empty components.{section}, got: {components}"
        );
    }
    assert_eq!(
        components["schemas"]["CursorToken"],
        serde_json::json!({ "type": "string", "minLength": 1 })
    );
    assert_eq!(
        components["securitySchemes"]["BearerAuth"]["x-issuer"],
        "https://auth.example.com"
    );
    assert_eq!(
        components["securitySchemes"]["BearerAlias"],
        serde_json::json!({
            "$ref": "#/components/securitySchemes/BearerAuth",
            "description": "Alias to BearerAuth"
        })
    );
    assert_eq!(components["headers"]["RatePolicyHeader"]["style"], "simple");
    assert_eq!(components["headers"]["RatePolicyHeader"]["explode"], false);

    // PathItem path-level `$ref`, `summary`, `description`, `servers`, shared `parameters`, `extensions`
    let order_item_path = &spec["paths"]["/api/orders/{order}"];
    assert_eq!(order_item_path["summary"], "Single order resource");
    assert_eq!(
        order_item_path["description"],
        "Shared path-level metadata for order operations"
    );
    assert_eq!(
        order_item_path["servers"][0]["url"],
        "https://orders.api.example.com"
    );
    assert_eq!(
        order_item_path["parameters"][0],
        serde_json::json!({
            "$ref": "#/components/parameters/TenantHeader",
            "summary": "Shared tenant"
        })
    );
    assert_eq!(order_item_path["x-path-tier"], "core");
    assert!(order_item_path["get"].is_object());

    assert_eq!(
        spec["paths"]["/api/health-shared"],
        serde_json::json!({ "$ref": "#/components/pathItems/ExternalHealthPath" })
    );

    // Macro-annotated `POST /api/orders`: externalDocs, extensions precedence, $ref param/body/response/header/link, rich headers & links
    let post_orders = &spec["paths"]["/api/orders"]["post"];
    assert_eq!(
        post_orders["externalDocs"],
        serde_json::json!({
            "url": "https://docs.example.com/orders/create",
            "description": "Order creation specification"
        })
    );
    assert_eq!(post_orders["x-group-ext"], "from-group");
    assert_eq!(post_orders["x-stability"], "stable");
    assert_eq!(post_orders["x-cost"], 2);
    assert_eq!(post_orders["x-override-me"], "route");
    assert_eq!(
        post_orders["parameters"][0],
        serde_json::json!({
            "$ref": "#/components/parameters/TenantHeader",
            "summary": "Tenant identifier",
            "description": "Override sibling description for tenant header"
        })
    );
    assert_eq!(
        post_orders["requestBody"],
        serde_json::json!({
            "$ref": "#/components/requestBodies/OrderPayload",
            "summary": "Order body",
            "description": "Reusable order payload reference"
        })
    );
    let resp_201 = &post_orders["responses"]["201"];
    assert_eq!(resp_201["headers"]["X-Trace-Tags"]["required"], true);
    assert_eq!(resp_201["headers"]["X-Trace-Tags"]["deprecated"], false);
    assert_eq!(resp_201["headers"]["X-Trace-Tags"]["style"], "simple");
    assert_eq!(resp_201["headers"]["X-Trace-Tags"]["explode"], true);
    assert_eq!(
        resp_201["headers"]["X-Trace-Tags"]["example"],
        serde_json::json!(["edge", "primary"])
    );
    assert!(resp_201["headers"]["X-Trace-Meta"].get("schema").is_none());
    assert_eq!(
        resp_201["headers"]["X-Trace-Meta"]["content"]["application/json"]["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/HeaderMetaDto" })
    );
    assert_eq!(
        resp_201["headers"]["X-Rate-Policy"],
        serde_json::json!({
            "$ref": "#/components/headers/RatePolicyHeader",
            "summary": "Rate limit policy"
        })
    );
    assert_eq!(
        resp_201["links"]["GetCreatedOrder"],
        serde_json::json!({
            "operationId": "orders.get_full",
            "parameters": { "order": "$response.body#/id" },
            "requestBody": { "expand": true },
            "description": "Fetch the newly created order",
            "server": { "url": "https://orders.example.com" }
        })
    );
    assert_eq!(
        resp_201["links"]["SharedOrderLink"],
        serde_json::json!({
            "$ref": "#/components/links/OrderSelfLink",
            "summary": "Shared link",
            "description": "Points to the shared link component"
        })
    );
    assert_eq!(
        post_orders["responses"]["404"],
        serde_json::json!({
            "$ref": "#/components/responses/NotFoundResponse",
            "summary": "Order resource missing",
            "description": "Returned if a referenced item does not exist"
        })
    );

    // Fluent route `POST /api/orders/fluent`: $ref objects & links & content-backed header
    let fluent_op = &spec["paths"]["/api/orders/fluent"]["post"];
    assert_eq!(
        fluent_op["externalDocs"]["url"],
        "https://docs.example.com/fluent"
    );
    assert_eq!(fluent_op["x-fluent"], true);
    assert_eq!(
        fluent_op["parameters"][0],
        serde_json::json!({
            "$ref": "#/components/parameters/TenantHeader",
            "summary": "Fluent tenant ref"
        })
    );
    assert_eq!(
        fluent_op["requestBody"],
        serde_json::json!({
            "$ref": "#/components/requestBodies/OrderPayload",
            "description": "Fluent body ref"
        })
    );
    assert_eq!(
        fluent_op["responses"]["200"]["headers"]["X-Fluent-Header"]["required"],
        true
    );
    assert_eq!(
        fluent_op["responses"]["200"]["headers"]["X-Fluent-Header"]["deprecated"],
        true
    );
    assert!(
        fluent_op["responses"]["200"]["headers"]["X-Fluent-Header"]
            .get("schema")
            .is_none()
    );
    assert_eq!(
        fluent_op["responses"]["200"]["headers"]["X-Fluent-Header"]["examples"]["sample"],
        serde_json::json!({ "$ref": "#/components/examples/SampleOrder" })
    );
    assert_eq!(
        fluent_op["responses"]["200"]["headers"]["X-Ref-Header"],
        serde_json::json!({
            "$ref": "#/components/headers/RatePolicyHeader",
            "summary": "Ref header"
        })
    );
    assert_eq!(
        fluent_op["responses"]["200"]["links"]["NextOrder"]["operationId"],
        "orders.get_full"
    );
    assert_eq!(
        fluent_op["responses"]["200"]["links"]["RefLink"],
        serde_json::json!({
            "$ref": "#/components/links/OrderSelfLink",
            "summary": "Fluent ref link"
        })
    );
    assert_eq!(
        fluent_op["responses"]["404"],
        serde_json::json!({
            "$ref": "#/components/responses/NotFoundResponse",
            "summary": "Fluent 404 ref"
        })
    );
    assert_eq!(
        fluent_op["callbacks"]["onUpdate"],
        serde_json::json!({
            "$ref": "#/components/callbacks/OrderUpdatedCallback",
            "summary": "Fluent callback ref"
        })
    );
}

#[tokio::test]
async fn supports_openapi_schema_xml_external_docs_discriminator_and_json_schema_2020_12_keywords()
{
    use laravel::http::Json;
    use std::collections::BTreeMap;

    #[derive(serde::Serialize, serde::Deserialize, OpenApiSchema)]
    struct EmbeddedConfig {
        enabled: bool,
    }

    #[derive(serde::Serialize, serde::Deserialize, OpenApiSchema)]
    struct BillingRequirement {
        billing_country: String,
    }

    #[derive(serde::Serialize, serde::Deserialize, OpenApiSchema)]
    struct CatVariant {
        meows: bool,
    }

    #[derive(serde::Serialize, serde::Deserialize, OpenApiSchema)]
    struct DogVariant {
        barks: bool,
    }

    #[derive(serde::Serialize, serde::Deserialize, OpenApiSchema)]
    #[serde(deny_unknown_fields)]
    #[openapi(
        xml(name = "CheckoutPayload", namespace = "https://example.com/ns/checkout", prefix = "chk"),
        external_docs(url = "https://docs.example.com/checkout", description = "Checkout schema docs"),
        examples = [{ "amount": 25.5, "base64_blob": "aGVsbG8=" }],
        min_properties = 2,
        max_properties = 10,
        pattern_property(pattern = "^x_meta_", schema = String),
        dependent_required(field = "credit_card", requires = ["billing_zip"]),
        dependent_schema(field = "credit_card", schema = BillingRequirement),
        extension(key = "x-schema-tier", value = "pci"),
    )]
    struct StrictCheckout {
        #[openapi(
            exclusive_minimum = 0,
            exclusive_maximum = 10000.0,
            examples = [9.99, 49.99],
            xml(attribute),
            extension(key = "x-currency", value = "USD"),
        )]
        amount: f64,
        #[validate(base64)]
        base64_blob: String,
        #[openapi(
            content_encoding = "base64url",
            content_media_type = "application/json",
            content_schema = EmbeddedConfig,
        )]
        encoded_config: String,
        #[openapi(
            min_properties = 1,
            max_properties = 5,
            additional_properties = i64,
            pattern_property(pattern = "^flag_", schema = bool),
            xml(name = "labels", wrapped),
        )]
        labels: BTreeMap<String, i64>,
        credit_card: Option<String>,
        billing_zip: Option<String>,
    }

    #[derive(serde::Serialize, serde::Deserialize, OpenApiSchema)]
    #[serde(untagged)]
    #[openapi(
        discriminator(
            property_name = "petType",
            mapping("cat" = CatVariant, "dog" = DogVariant, "other" = "#/components/schemas/OtherPet")
        ),
        external_docs(url = "https://docs.example.com/pets"),
    )]
    enum CustomDiscriminatedPet {
        Cat(CatVariant),
        Dog(DogVariant),
    }

    #[derive(serde::Serialize, serde::Deserialize, OpenApiSchema)]
    #[serde(tag = "kind", deny_unknown_fields)]
    enum StrictVariantEnum {
        Strict { code: u32 },
        Open { note: String },
    }

    async fn checkout() -> Json<StrictCheckout> {
        Json(StrictCheckout {
            amount: 10.0,
            base64_blob: "aGVsbG8=".to_owned(),
            encoded_config: "e30=".to_owned(),
            labels: BTreeMap::new(),
            credit_card: None,
            billing_zip: None,
        })
    }

    async fn pet() -> Json<CustomDiscriminatedPet> {
        Json(CustomDiscriminatedPet::Cat(CatVariant { meows: true }))
    }

    async fn event() -> Json<StrictVariantEnum> {
        Json(StrictVariantEnum::Strict { code: 7 })
    }

    let app = Application::configure()
        .with_providers(|providers| {
            providers.add(LaravelRustOpenApiProvider);
        })
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.openapi().group(|route| {
                    route.post("/checkout", checkout);
                    route.get("/pet", pet);
                    route.get("/event", event);
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();
    let schemas = &spec["components"]["schemas"];

    // `StrictCheckout`: #[serde(deny_unknown_fields)] -> additionalProperties: false + all keywords
    let checkout_schema = &schemas["StrictCheckout"];
    assert_eq!(checkout_schema["additionalProperties"], false);
    assert_eq!(checkout_schema["minProperties"], 2);
    assert_eq!(checkout_schema["maxProperties"], 10);
    assert_eq!(
        checkout_schema["patternProperties"],
        serde_json::json!({ "^x_meta_": { "type": "string" } })
    );
    assert_eq!(
        checkout_schema["dependentRequired"],
        serde_json::json!({ "credit_card": ["billing_zip"] })
    );
    assert_eq!(
        checkout_schema["dependentSchemas"],
        serde_json::json!({
            "credit_card": { "$ref": "#/components/schemas/BillingRequirement" }
        })
    );
    assert_eq!(
        checkout_schema["xml"],
        serde_json::json!({
            "name": "CheckoutPayload",
            "namespace": "https://example.com/ns/checkout",
            "prefix": "chk"
        })
    );
    assert_eq!(
        checkout_schema["externalDocs"],
        serde_json::json!({
            "url": "https://docs.example.com/checkout",
            "description": "Checkout schema docs"
        })
    );
    assert_eq!(
        checkout_schema["examples"],
        serde_json::json!([{ "amount": 25.5, "base64_blob": "aGVsbG8=" }])
    );
    assert_eq!(checkout_schema["x-schema-tier"], "pci");

    // Field-level keywords
    let amount = &checkout_schema["properties"]["amount"];
    assert_eq!(amount["exclusiveMinimum"], 0);
    assert_eq!(amount["exclusiveMaximum"], 10000.0);
    assert_eq!(amount["examples"], serde_json::json!([9.99, 49.99]));
    assert_eq!(amount["xml"], serde_json::json!({ "attribute": true }));
    assert_eq!(amount["x-currency"], "USD");

    let base64_blob = &checkout_schema["properties"]["base64_blob"];
    assert!(base64_blob.get("format").is_none());
    assert_eq!(base64_blob["contentEncoding"], "base64");

    let encoded_config = &checkout_schema["properties"]["encoded_config"];
    assert_eq!(encoded_config["contentEncoding"], "base64url");
    assert_eq!(encoded_config["contentMediaType"], "application/json");
    assert_eq!(
        encoded_config["contentSchema"],
        serde_json::json!({ "$ref": "#/components/schemas/EmbeddedConfig" })
    );
    assert!(schemas["EmbeddedConfig"].is_object());
    assert!(schemas["BillingRequirement"].is_object());

    let labels = &checkout_schema["properties"]["labels"];
    assert_eq!(labels["minProperties"], 1);
    assert_eq!(labels["maxProperties"], 5);
    assert_eq!(
        labels["additionalProperties"],
        serde_json::json!({ "type": "integer", "format": "int64" })
    );
    assert_eq!(
        labels["patternProperties"],
        serde_json::json!({ "^flag_": { "type": "boolean" } })
    );
    assert_eq!(
        labels["xml"],
        serde_json::json!({ "name": "labels", "wrapped": true })
    );

    // Explicit `discriminator` + `externalDocs` on enum
    let pet_schema = &schemas["CustomDiscriminatedPet"];
    assert_eq!(
        pet_schema["discriminator"],
        serde_json::json!({
            "propertyName": "petType",
            "mapping": {
                "cat": "#/components/schemas/CatVariant",
                "dog": "#/components/schemas/DogVariant",
                "other": "#/components/schemas/OtherPet"
            }
        })
    );
    assert_eq!(
        pet_schema["externalDocs"],
        serde_json::json!({ "url": "https://docs.example.com/pets" })
    );

    // `#[serde(deny_unknown_fields)]` on enum applies to named struct variants
    let variant_enum = &schemas["StrictVariantEnum"]["oneOf"].as_array().unwrap();
    assert_eq!(variant_enum[0]["additionalProperties"], false);
    assert_eq!(variant_enum[1]["additionalProperties"], false);
}

#[tokio::test]
async fn enforces_openapi_3_1_compliance_for_license_keywords_nullable_enums_and_deprecated_enums()
{
    use laravel::http::{Download, File, Streamed};
    use laravel::storage::FileResponse;
    use laravel::validation::Sometimes;
    use laravel_rust_openapi_doc::License;

    #[allow(dead_code)]
    #[derive(Debug, Serialize, Deserialize, OpenApiSchema)]
    #[openapi(inline)]
    #[serde(rename_all = "snake_case")]
    enum InlinePriority {
        Low,
        High,
    }

    #[allow(dead_code)]
    #[derive(Debug, Serialize, Deserialize, OpenApiSchema)]
    #[openapi(deprecated)]
    #[serde(rename_all = "snake_case")]
    enum DeprecatedUnitStatus {
        Draft,
        Published,
    }

    #[allow(dead_code)]
    #[derive(Debug, Serialize, Deserialize, OpenApiSchema)]
    struct NamedVariantPayload {
        amount: u64,
    }

    #[allow(dead_code)]
    #[derive(Debug, Serialize, Deserialize, OpenApiSchema)]
    #[openapi(deprecated)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum DeprecatedTaggedEnum {
        Named(NamedVariantPayload),
        Empty,
    }

    #[allow(dead_code)]
    #[laravel::input]
    #[derive(OpenApiSchema)]
    #[validate(anyone)]
    struct CompliancePayload {
        #[openapi(example = "single-example")]
        single_example: String,
        #[openapi(example = "first", examples = ["second", "third"])]
        merged_examples: String,
        #[validate(base64)]
        encoded: String,
        #[validate(one_of(["a", "b"]))]
        nullable_choice: Option<String>,
        #[validate(one_of(["x", "y"]))]
        sometimes_nullable_choice: Sometimes<Option<String>>,
        #[validate(one_of(["open", "closed"]))]
        required_choice: String,
        #[validate(one_of(["p1", "p2"]))]
        sometimes_non_null_choice: Sometimes<String>,
        #[validate(each(one_of(["red", "blue"])))]
        nullable_item_choices: Vec<Option<String>>,
        attachment: UploadedFile,
    }

    #[allow(dead_code)]
    #[derive(Debug, Serialize, OpenApiSchema)]
    struct ComplianceResponse {
        inline_priority: Option<InlinePriority>,
        legacy_unit: DeprecatedUnitStatus,
        legacy_tagged: DeprecatedTaggedEnum,
    }

    async fn submit(_: Valid<CompliancePayload>) -> Json<ComplianceResponse> {
        unreachable!("schema introspection never executes handlers")
    }
    async fn get_file() -> File {
        unreachable!("schema introspection never executes handlers")
    }
    async fn get_file_response() -> FileResponse {
        unreachable!("schema introspection never executes handlers")
    }
    async fn get_download() -> Download {
        unreachable!("schema introspection never executes handlers")
    }
    async fn get_streamed() -> Streamed {
        unreachable!("schema introspection never executes handlers")
    }

    let app = Application::configure()
        .with_providers(|providers| {
            providers.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config.section_mut::<OpenApiConfig>().license(
                // Setting `.url(...)` after `.identifier(...)` must clear `identifier`
                License::new("MIT")
                    .identifier("MIT")
                    .url("https://opensource.org/licenses/MIT"),
            );
        })
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.openapi().group(|route| {
                    route.post("/compliance", submit);
                    route.get("/files/file", get_file);
                    route.get("/files/response", get_file_response);
                    route.get("/files/download", get_download);
                    route.get("/files/streamed", get_streamed);
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // 1. License mutual exclusivity: only `url` is emitted (never both `identifier` and `url`)
    assert_eq!(
        spec["info"]["license"],
        serde_json::json!({
            "name": "MIT",
            "url": "https://opensource.org/licenses/MIT"
        })
    );
    assert!(spec["info"]["license"].get("identifier").is_none());

    let schemas = &spec["components"]["schemas"];
    let payload = &schemas["CompliancePayload"]["properties"];

    // 2. No deprecated OpenAPI 3.0 `example` keyword on schemas; uses JSON Schema 2020-12 `examples`
    assert!(payload["single_example"].get("example").is_none());
    assert_eq!(
        payload["single_example"]["examples"],
        serde_json::json!(["single-example"])
    );
    assert!(payload["merged_examples"].get("example").is_none());
    assert_eq!(
        payload["merged_examples"]["examples"],
        serde_json::json!(["first", "second", "third"])
    );

    // 3. `#[validate(base64)]` emits `contentEncoding: "base64"` without deprecated `format: "byte"`
    assert_eq!(payload["encoded"]["contentEncoding"], "base64");
    assert!(payload["encoded"].get("format").is_none());

    // 4. `UploadedFile` and binary responses emit `contentMediaType` without deprecated `format: "binary"`
    assert_eq!(
        payload["attachment"],
        serde_json::json!({
            "type": "string",
            "contentMediaType": "application/octet-stream"
        })
    );
    for path in [
        "/api/files/file",
        "/api/files/response",
        "/api/files/download",
        "/api/files/streamed",
    ] {
        let binary_schema = &spec["paths"][path]["get"]["responses"]["200"]["content"]["application/octet-stream"]
            ["schema"];
        assert_eq!(
            *binary_schema,
            serde_json::json!({
                "type": "string",
                "contentMediaType": "application/octet-stream"
            }),
            "expected OpenAPI 3.1.0 binary schema for {path}"
        );
        assert!(binary_schema.get("format").is_none());
    }

    // 5. Nullable + `enum` consistency in JSON Schema 2020-12
    assert_eq!(
        payload["nullable_choice"],
        serde_json::json!({
            "type": ["string", "null"],
            "enum": ["a", "b", null]
        })
    );
    assert_eq!(
        payload["sometimes_nullable_choice"],
        serde_json::json!({
            "type": ["string", "null"],
            "enum": ["x", "y", null]
        })
    );
    assert_eq!(
        payload["required_choice"],
        serde_json::json!({
            "type": "string",
            "enum": ["open", "closed"]
        })
    );
    assert_eq!(
        payload["sometimes_non_null_choice"],
        serde_json::json!({
            "type": "string",
            "enum": ["p1", "p2"]
        })
    );
    assert_eq!(
        payload["nullable_item_choices"]["items"],
        serde_json::json!({
            "type": ["string", "null"],
            "enum": ["red", "blue", null]
        })
    );
    assert_eq!(
        schemas["ComplianceResponse"]["properties"]["inline_priority"],
        serde_json::json!({
            "type": ["string", "null"],
            "enum": ["low", "high", null]
        })
    );

    // 6. `#[openapi(deprecated)]` emitted on both unit and tagged enums, and internally tagged
    //    `$ref` newtype variant wraps in `allOf` with the tag `const` + `required`
    let deprecated_unit = &schemas["DeprecatedUnitStatus"];
    assert_eq!(deprecated_unit["deprecated"], true);
    assert_eq!(
        deprecated_unit["enum"],
        serde_json::json!(["draft", "published"])
    );

    let deprecated_tagged = &schemas["DeprecatedTaggedEnum"];
    assert_eq!(deprecated_tagged["deprecated"], true);
    assert_eq!(
        deprecated_tagged["discriminator"],
        serde_json::json!({
            "propertyName": "type",
            "mapping": {
                "named": "#/components/schemas/NamedVariantPayload"
            }
        })
    );
    let branches = deprecated_tagged["oneOf"].as_array().unwrap();
    assert_eq!(
        branches[0],
        serde_json::json!({
            "allOf": [
                {
                    "type": "object",
                    "properties": { "type": { "const": "named" } },
                    "required": ["type"]
                },
                { "$ref": "#/components/schemas/NamedVariantPayload" }
            ]
        })
    );
    assert_eq!(
        branches[1],
        serde_json::json!({
            "type": "object",
            "properties": { "type": { "const": "empty" } },
            "required": ["type"]
        })
    );
}

#[tokio::test]
async fn extracts_doc_comments_for_newtypes_tuple_fields_enum_variants_and_variant_fields() {
    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    struct InnerDocId(
        /// Unique identifier from inner field doc.
        String,
    );

    /// Outer struct doc takes precedence.
    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    struct OuterDocId(
        /// Inner field doc should not override outer doc.
        String,
    );

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    struct GeoPoint(
        /// Latitude in decimal degrees.
        f64,
        /// Longitude in decimal degrees.
        f64,
    );

    /// Current runner lifecycle status.
    #[allow(dead_code)]
    #[derive(Serialize, Deserialize, OpenApiSchema)]
    #[serde(rename_all = "snake_case")]
    enum DocumentedStatus {
        /// Online and accepting jobs.
        Active,
        /// Draining active jobs before shutdown.
        #[openapi(deprecated)]
        Draining,
        #[openapi(description = "Explicitly overridden offline description.")]
        Offline,
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[openapi(inline)]
    #[serde(rename_all = "snake_case")]
    enum InlineDocumentedStatus {
        /// Ready to run.
        Ready,
        Idle,
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[serde(rename_all = "snake_case")]
    enum UndocumentedStatus {
        Pending,
        Done,
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    struct CardDetails {
        /// Last four digits of the card.
        last4: String,
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum TaggedRunnerEvent {
        /// Emitted when a runner comes online.
        Connected {
            /// Human-readable runner hostname.
            #[openapi(example = "prod-macbook")]
            hostname: String,
            /// Optional runner tags.
            tags: Option<Vec<String>>,
        },
        /// Emitted for card-backed billing updates.
        Card(CardDetails),
        /// Emitted on periodic health checks.
        #[openapi(deprecated)]
        Heartbeat,
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[serde(tag = "kind", content = "payload", rename_all = "snake_case")]
    enum AdjacentEvent {
        /// Metric reading.
        Metric {
            /// Metric name.
            key: String,
        },
        /// Simple ping with no payload.
        Ping,
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[serde(rename_all = "snake_case")]
    enum ExternalEvent {
        /// Unit variant with doc comment.
        Reset,
        /// Tuple variant with documented coordinates.
        Move(
            /// X offset.
            i32,
            /// Y offset.
            i32,
        ),
        /// Struct variant with documented field.
        Renamed {
            /// New display name.
            name: String,
        },
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    #[serde(untagged)]
    enum UntaggedValue {
        /// Plain text representation.
        Text(String),
        /// Empty null representation.
        Empty,
    }

    #[allow(dead_code)]
    #[derive(Serialize, OpenApiSchema)]
    struct DocCoverageEnvelope {
        inner_id: InnerDocId,
        outer_id: OuterDocId,
        point: GeoPoint,
        status: DocumentedStatus,
        inline_nullable_status: Option<InlineDocumentedStatus>,
        undocumented_status: UndocumentedStatus,
        tagged: TaggedRunnerEvent,
        adjacent: AdjacentEvent,
        external: ExternalEvent,
        untagged: UntaggedValue,
    }

    /// Deployment region subdomain.
    #[allow(dead_code)]
    #[derive(Deserialize, OpenApiSchema)]
    #[serde(rename_all = "kebab-case")]
    enum DeploymentRegion {
        /// US East (Virginia).
        UsEast,
        /// EU West (Ireland).
        EuWest,
    }

    #[allow(dead_code)]
    #[derive(Deserialize, OpenApiSchema)]
    struct RegionDomainParams {
        region: DeploymentRegion,
    }

    async fn show_doc_coverage() -> Json<DocCoverageEnvelope> {
        unreachable!("schema introspection only")
    }

    async fn regional_status(Params(_p): Params<RegionDomainParams>) -> &'static str {
        "ok"
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.openapi().group(|route| {
                    route.get("/doc-coverage", show_doc_coverage);
                });
                route
                    .domain("{region}.api.example.com")
                    .openapi()
                    .group(|route| {
                        route.get("/region-status", regional_status);
                    });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();
    let schemas = &spec["components"]["schemas"];

    // 1. Newtype inner field doc comment + outer doc precedence
    assert_eq!(
        schemas["InnerDocId"],
        serde_json::json!({
            "type": "string",
            "description": "Unique identifier from inner field doc."
        })
    );
    assert_eq!(
        schemas["OuterDocId"],
        serde_json::json!({
            "type": "string",
            "description": "Outer struct doc takes precedence."
        })
    );

    // 2. Tuple struct element doc comments
    assert_eq!(
        schemas["GeoPoint"]["prefixItems"],
        serde_json::json!([
            { "type": "number", "format": "double", "description": "Latitude in decimal degrees." },
            { "type": "number", "format": "double", "description": "Longitude in decimal degrees." }
        ])
    );

    // 3. Documented unit enum emits OpenAPI 3.1 `oneOf` with `const` + `description`/`deprecated`,
    //    while undocumented unit enums keep concise `"type": "string", "enum": [...]`
    assert_eq!(
        schemas["DocumentedStatus"],
        serde_json::json!({
            "description": "Current runner lifecycle status.",
            "oneOf": [
                {
                    "type": "string",
                    "const": "active",
                    "description": "Online and accepting jobs."
                },
                {
                    "type": "string",
                    "const": "draining",
                    "description": "Draining active jobs before shutdown.",
                    "deprecated": true
                },
                {
                    "type": "string",
                    "const": "offline",
                    "description": "Explicitly overridden offline description."
                }
            ]
        })
    );
    assert_eq!(
        schemas["UndocumentedStatus"],
        serde_json::json!({
            "type": "string",
            "enum": ["pending", "done"]
        })
    );

    // Nullable inline documented unit enum wraps `oneOf` cleanly inside `anyOf` with `null`
    assert_eq!(
        schemas["DocCoverageEnvelope"]["properties"]["inline_nullable_status"],
        serde_json::json!({
            "anyOf": [
                {
                    "oneOf": [
                        { "type": "string", "const": "ready", "description": "Ready to run." },
                        { "type": "string", "const": "idle" }
                    ]
                },
                { "type": "null" }
            ]
        })
    );

    // 4. Internally tagged enum: variant descriptions, struct-variant field docs/attrs, and
    //    discriminator mapping preserved
    let tagged = &schemas["TaggedRunnerEvent"];
    assert_eq!(
        tagged["discriminator"],
        serde_json::json!({
            "propertyName": "type",
            "mapping": {
                "card": "#/components/schemas/CardDetails"
            }
        })
    );
    let tagged_branches = tagged["oneOf"].as_array().unwrap();
    assert_eq!(
        tagged_branches[0],
        serde_json::json!({
            "type": "object",
            "description": "Emitted when a runner comes online.",
            "properties": {
                "type": { "const": "connected" },
                "hostname": {
                    "type": "string",
                    "description": "Human-readable runner hostname.",
                    "examples": ["prod-macbook"]
                },
                "tags": {
                    "type": ["array", "null"],
                    "items": { "type": "string" },
                    "description": "Optional runner tags."
                }
            },
            "required": ["type", "hostname", "tags"]
        })
    );
    assert_eq!(
        tagged_branches[1],
        serde_json::json!({
            "description": "Emitted for card-backed billing updates.",
            "allOf": [
                {
                    "type": "object",
                    "properties": { "type": { "const": "card" } },
                    "required": ["type"]
                },
                { "$ref": "#/components/schemas/CardDetails" }
            ]
        })
    );
    assert_eq!(
        tagged_branches[2],
        serde_json::json!({
            "type": "object",
            "description": "Emitted on periodic health checks.",
            "deprecated": true,
            "properties": { "type": { "const": "heartbeat" } },
            "required": ["type"]
        })
    );

    // 5. Adjacently tagged enum: variant + struct-variant field docs
    let adjacent_branches = schemas["AdjacentEvent"]["oneOf"].as_array().unwrap();
    assert_eq!(adjacent_branches[0]["description"], "Metric reading.");
    assert_eq!(
        adjacent_branches[0]["properties"]["payload"]["properties"]["key"]["description"],
        "Metric name."
    );
    assert_eq!(
        adjacent_branches[1]["description"],
        "Simple ping with no payload."
    );

    // 6. Externally tagged enum: unit, tuple, and struct variants + field docs
    let external_branches = schemas["ExternalEvent"]["oneOf"].as_array().unwrap();
    assert_eq!(
        external_branches[0],
        serde_json::json!({
            "const": "reset",
            "description": "Unit variant with doc comment."
        })
    );
    assert_eq!(
        external_branches[1],
        serde_json::json!({
            "type": "object",
            "description": "Tuple variant with documented coordinates.",
            "properties": {
                "move": {
                    "type": "array",
                    "prefixItems": [
                        { "type": "integer", "format": "int32", "description": "X offset." },
                        { "type": "integer", "format": "int32", "description": "Y offset." }
                    ],
                    "minItems": 2,
                    "maxItems": 2
                }
            },
            "required": ["move"]
        })
    );
    assert_eq!(
        external_branches[2]["description"],
        "Struct variant with documented field."
    );
    assert_eq!(
        external_branches[2]["properties"]["renamed"]["properties"]["name"]["description"],
        "New display name."
    );

    // 7. Untagged enum: variant docs
    let untagged_branches = schemas["UntaggedValue"]["oneOf"].as_array().unwrap();
    assert_eq!(
        untagged_branches[0],
        serde_json::json!({
            "type": "string",
            "description": "Plain text representation."
        })
    );
    assert_eq!(
        untagged_branches[1],
        serde_json::json!({
            "type": "null",
            "description": "Empty null representation."
        })
    );

    // 8. Documented unit enum still populates `.domain(...)` ServerVariable `enum` values
    let region_var =
        &spec["paths"]["/api/region-status"]["get"]["servers"][0]["variables"]["region"];
    assert_eq!(
        region_var["enum"],
        serde_json::json!(["us-east", "eu-west"])
    );
    assert_eq!(region_var["default"], "us-east");
    assert_eq!(region_var["description"], "Deployment region subdomain.");
}

#[tokio::test]
async fn supports_openapi_errors_derive_deduplication_and_runtime_problem_json() {
    use laravel::errors::Status;
    use laravel::http::{IntoResponse, StatusCode};
    use serde::Serialize;

    #[derive(Debug, Serialize, OpenApiSchema)]
    struct PairingData {
        token: String,
    }

    #[allow(dead_code)]
    #[derive(Debug, thiserror::Error, Status, OpenApiErrors)]
    enum RunnerPairingError {
        #[error("Invalid pairing poll secret.")]
        #[status(401)]
        #[error_type("INVALID_POLL_SECRET")]
        InvalidPollSecret,

        #[error("This pairing code has expired.")]
        #[status(410)]
        Expired,

        #[error("This pairing request has already been approved.")]
        #[status(409)]
        #[error_type("ALREADY_APPROVED")]
        AlreadyApproved,

        #[error("This pairing request has already been consumed.")]
        #[status(410)]
        AlreadyConsumed,

        #[error("This runner is already registered to another organization.")]
        #[status(StatusCode::CONFLICT)]
        #[openapi(type = "RUNNER_BELONGS_TO_ANOTHER_ORG")]
        RunnerBelongsToAnotherOrganization,

        #[error("Internal database failure.")]
        #[openapi(skip)]
        Internal,
    }

    impl IntoResponse for RunnerPairingError {
        fn into_response(self) -> laravel::http::Response {
            laravel::Error::from(self).into_response()
        }
    }

    #[allow(dead_code)]
    #[derive(Debug, thiserror::Error, Status, OpenApiErrors)]
    enum OverlapPairingError {
        // Exact same (status, type, detail) as RunnerPairingError::InvalidPollSecret -> deduplicated
        #[error("Invalid pairing poll secret.")]
        #[status(401)]
        #[error_type("INVALID_POLL_SECRET")]
        DuplicatePollSecret,

        // Same status + detail as InvalidPollSecret, but DIFFERENT error_type -> kept
        #[error("Invalid pairing poll secret.")]
        #[status(401)]
        #[error_type("REVOKED_POLL_SECRET")]
        RevokedPollSecret,
    }

    #[derive(Debug, thiserror::Error, Status, OpenApiErrors)]
    #[error("Quota exceeded for organization.")]
    #[status(429)]
    #[error_type("QUOTA_EXCEEDED")]
    struct QuotaExceededError;

    #[allow(dead_code)]
    #[derive(Debug, thiserror::Error, OpenApiErrors)]
    enum WrappedServiceError {
        #[error(transparent)]
        #[openapi(flatten)]
        Pairing(#[from] RunnerPairingError),

        #[error(transparent)]
        Quota(#[from] QuotaExceededError),
    }

    #[laravel::input]
    #[validate(anyone)]
    #[derive(OpenApiSchema)]
    struct PairValidationInput {
        #[validate(required, min_length(4))]
        code: String,
    }

    // Case A: `laravel::Result<T>` with `#[openapi(errors(...))]`
    #[openapi(errors(RunnerPairingError))]
    async fn poll_laravel_result() -> laravel::Result<Json<PairingData>> {
        Err(RunnerPairingError::InvalidPollSecret.into())
    }

    #[openapi(errors(RunnerPairingError))]
    async fn poll_expired() -> laravel::Result<Json<PairingData>> {
        Err(RunnerPairingError::Expired.into())
    }

    // Case B: concrete `Result<T, RunnerPairingError>` with ZERO attributes on handler
    async fn poll_concrete_result() -> std::result::Result<Json<PairingData>, RunnerPairingError> {
        Err(RunnerPairingError::AlreadyApproved)
    }

    // Multiple sources + 3-param deduplication (handler attr + route `.errors::<E>()` + concrete return)
    #[openapi(errors(RunnerPairingError, OverlapPairingError))]
    async fn poll_deduped() -> std::result::Result<Json<PairingData>, RunnerPairingError> {
        Ok(Json(PairingData {
            token: "ok".to_owned(),
        }))
    }

    // Nested `flatten` + `transparent` + explicit `response(...)` override precedence
    #[openapi(
        error = WrappedServiceError,
        response(status = 401, description = "Custom 401 override")
    )]
    async fn poll_wrapped() -> laravel::Result<Json<PairingData>> {
        Err(laravel::Error::from(RunnerPairingError::InvalidPollSecret).context("while polling"))
    }

    async fn validate_pairing(Valid(input): Valid<PairValidationInput>) -> Json<PairingData> {
        Json(PairingData { token: input.code })
    }

    async fn forbidden_endpoint() -> laravel::Result<Json<PairingData>> {
        Err(laravel::abort_with(403, "Not allowed."))
    }

    async fn non_openapi_error() -> laravel::Result<Json<PairingData>> {
        Err(laravel::abort_with(403, "Plain laravel error."))
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Pairing API")
                .version("1.0.0");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.get("/plain-error", non_openapi_error);

                route.openapi().group(|route| {
                    route.post("/poll/laravel", poll_laravel_result);
                    route.post("/poll/expired", poll_expired);
                    route.post("/poll/concrete", poll_concrete_result);
                    route
                        .post("/poll/deduped", poll_deduped)
                        .errors::<RunnerPairingError>()
                        .errors::<OverlapPairingError>();
                    route.post("/poll/wrapped", poll_wrapped);
                    route.post("/poll/validate", validate_pairing);
                    route.get("/poll/forbidden", forbidden_endpoint);
                });

                route
                    .openapi()
                    .errors::<QuotaExceededError>()
                    .group(|route| {
                        route.get("/poll/group-errors", forbidden_endpoint);
                    });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();

    // Verify ProblemDetails & ValidationError component schemas
    let problem_schema = &spec["components"]["schemas"]["ProblemDetails"];
    assert_eq!(problem_schema["properties"]["type"]["type"], "string");
    assert!(problem_schema["properties"]["type"].get("format").is_none());
    assert!(problem_schema["properties"]["type"].get("enum").is_none());
    assert_eq!(
        problem_schema["required"],
        serde_json::json!(["title", "status", "detail"])
    );

    let validation_schema = &spec["components"]["schemas"]["ValidationError"];
    assert_eq!(validation_schema["properties"]["detail"]["type"], "string");
    assert_eq!(validation_schema["properties"]["errors"]["type"], "object");
    assert_eq!(
        validation_schema["required"],
        serde_json::json!(["title", "status", "detail", "errors"])
    );

    // Case A (`#[openapi(errors(RunnerPairingError))]`) AND Case B (concrete `Result<_, RunnerPairingError>`)
    // must produce identical error responses.
    for path in ["/api/poll/laravel", "/api/poll/concrete"] {
        let responses = &spec["paths"][path]["post"]["responses"];

        // Skipped 500 Internal variant is NOT emitted
        assert!(responses.get("500").is_none());

        // 401: single typed variant -> narrowed `allOf` schema + singular `example` with `type`
        let r401 = &responses["401"];
        assert_eq!(r401["description"], "Invalid pairing poll secret.");
        assert_eq!(
            r401["content"]["application/problem+json"]["schema"],
            serde_json::json!({
                "allOf": [
                    { "$ref": "#/components/schemas/ProblemDetails" },
                    {
                        "type": "object",
                        "properties": {
                            "type": {
                                "type": "string",
                                "enum": ["INVALID_POLL_SECRET"]
                            }
                        },
                        "required": ["type"]
                    }
                ]
            })
        );
        assert_eq!(
            r401["content"]["application/problem+json"]["example"],
            serde_json::json!({
                "type": "INVALID_POLL_SECRET",
                "title": "Unauthorized",
                "status": 401,
                "detail": "Invalid pairing poll secret."
            })
        );

        // 409: 2 typed variants -> narrowed `allOf` schema with ordered `enum` + named `examples`
        let r409 = &responses["409"];
        assert_eq!(
            r409["content"]["application/problem+json"]["schema"],
            serde_json::json!({
                "allOf": [
                    { "$ref": "#/components/schemas/ProblemDetails" },
                    {
                        "type": "object",
                        "properties": {
                            "type": {
                                "type": "string",
                                "enum": ["ALREADY_APPROVED", "RUNNER_BELONGS_TO_ANOTHER_ORG"]
                            }
                        },
                        "required": ["type"]
                    }
                ]
            })
        );
        let r409_examples = &r409["content"]["application/problem+json"]["examples"];
        assert_eq!(
            r409_examples["AlreadyApproved"]["value"],
            serde_json::json!({
                "type": "ALREADY_APPROVED",
                "title": "Conflict",
                "status": 409,
                "detail": "This pairing request has already been approved."
            })
        );
        assert_eq!(
            r409_examples["RunnerBelongsToAnotherOrganization"]["value"],
            serde_json::json!({
                "type": "RUNNER_BELONGS_TO_ANOTHER_ORG",
                "title": "Conflict",
                "status": 409,
                "detail": "This runner is already registered to another organization."
            })
        );

        // 410: 2 untyped variants -> plain ProblemDetails `$ref` + named `examples` without `type`
        let r410 = &responses["410"];
        assert_eq!(
            r410["content"]["application/problem+json"]["schema"],
            serde_json::json!({ "$ref": "#/components/schemas/ProblemDetails" })
        );
        let r410_examples = &r410["content"]["application/problem+json"]["examples"];
        assert_eq!(
            r410_examples["Expired"]["value"],
            serde_json::json!({
                "title": "Gone",
                "status": 410,
                "detail": "This pairing code has expired."
            })
        );
        assert!(r410_examples["Expired"]["value"].get("type").is_none());
        assert_eq!(
            r410_examples["AlreadyConsumed"]["value"],
            serde_json::json!({
                "title": "Gone",
                "status": 410,
                "detail": "This pairing request has already been consumed."
            })
        );
        assert!(
            r410_examples["AlreadyConsumed"]["value"]
                .get("type")
                .is_none()
        );
    }

    // 3-param deduplication across concrete Result + #[openapi(errors(...))] + route `.errors::<E>()`
    let dedup_401_media = &spec["paths"]["/api/poll/deduped"]["post"]["responses"]["401"]["content"]
        ["application/problem+json"];
    assert_eq!(
        dedup_401_media["schema"],
        serde_json::json!({
            "allOf": [
                { "$ref": "#/components/schemas/ProblemDetails" },
                {
                    "type": "object",
                    "properties": {
                        "type": {
                            "type": "string",
                            "enum": ["INVALID_POLL_SECRET", "REVOKED_POLL_SECRET"]
                        }
                    },
                    "required": ["type"]
                }
            ]
        })
    );
    let dedup_401 = &dedup_401_media["examples"];
    assert_eq!(
        dedup_401.as_object().unwrap().len(),
        2,
        "exact duplicate (401, INVALID_POLL_SECRET, detail) must deduplicate, while distinct type REVOKED_POLL_SECRET stays"
    );
    assert!(dedup_401.get("InvalidPollSecret").is_some());
    assert!(dedup_401.get("RevokedPollSecret").is_some());

    // Wrapped (`flatten` + `transparent` struct) + explicit `response(status = 401, ...)` override
    let wrapped_responses = &spec["paths"]["/api/poll/wrapped"]["post"]["responses"];
    assert_eq!(
        wrapped_responses["401"]["description"],
        "Custom 401 override"
    );
    assert_eq!(
        wrapped_responses["429"]["content"]["application/problem+json"]["example"],
        serde_json::json!({
            "type": "QUOTA_EXCEEDED",
            "title": "Too Many Requests",
            "status": 429,
            "detail": "Quota exceeded for organization."
        })
    );

    // Group-level `.errors::<QuotaExceededError>()`
    assert_eq!(
        spec["paths"]["/api/poll/group-errors"]["get"]["responses"]["429"]["content"]["application/problem+json"]
            ["example"]["type"],
        "QUOTA_EXCEEDED"
    );

    // --- Live HTTP runtime checks for ProblemJsonMiddleware ---

    // 1. Domain error WITH `#[error_type("INVALID_POLL_SECRET")]`
    let res = app.post("/api/poll/laravel").await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(res.header("content-type"), Some("application/problem+json"));
    assert_eq!(
        res.json(),
        serde_json::json!({
            "type": "INVALID_POLL_SECRET",
            "title": "Unauthorized",
            "status": 401,
            "detail": "Invalid pairing poll secret."
        })
    );

    // 2. Domain error WITHOUT `#[error_type]` omits `type`
    let res = app.post("/api/poll/expired").await;
    assert_eq!(res.status(), StatusCode::GONE);
    assert_eq!(res.header("content-type"), Some("application/problem+json"));
    let body = res.json();
    assert!(body.get("type").is_none());
    assert_eq!(
        body,
        serde_json::json!({
            "title": "Gone",
            "status": 410,
            "detail": "This pairing code has expired."
        })
    );

    // 3. Concrete Result<T, RunnerPairingError> returning `#[error_type("ALREADY_APPROVED")]`
    let res = app.post("/api/poll/concrete").await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(res.header("content-type"), Some("application/problem+json"));
    assert_eq!(
        res.json(),
        serde_json::json!({
            "type": "ALREADY_APPROVED",
            "title": "Conflict",
            "status": 409,
            "detail": "This pairing request has already been approved."
        })
    );

    // 4. Nested flattened error delegates `error_type`, and `.context(...)`-wrapped errors preserve
    //    both status and `#[error_type("INVALID_POLL_SECRET")]` at runtime.
    assert_eq!(
        WrappedServiceError::Pairing(RunnerPairingError::InvalidPollSecret).error_type(),
        Some("INVALID_POLL_SECRET")
    );
    let res = app.post("/api/poll/wrapped").await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(res.header("content-type"), Some("application/problem+json"));
    assert_eq!(res.json()["type"], "INVALID_POLL_SECRET");

    // 5. Validation error (`Valid<T>`) returns 422 `application/problem+json` with `errors`
    let res = app
        .post("/api/poll/validate")
        .json(serde_json::json!({ "code": "ab" }))
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.header("content-type"), Some("application/problem+json"));
    let val_body = res.json();
    assert_eq!(val_body["status"], 422);
    assert!(val_body["title"].is_string());
    assert!(val_body["detail"].is_string());
    assert!(val_body["errors"]["code"].is_array());
    assert!(val_body.get("type").is_none());

    // 6. Plain `abort_with(403, ...)` on `.openapi()` endpoint renders `application/problem+json`
    let res = app.get("/api/poll/forbidden").await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(res.header("content-type"), Some("application/problem+json"));
    assert_eq!(
        res.json(),
        serde_json::json!({
            "title": "Forbidden",
            "status": 403,
            "detail": "Not allowed."
        })
    );

    // 7. Non-`.openapi()` route is NOT rewritten to `application/problem+json`
    let res = app
        .get("/api/plain-error")
        .header("accept", "application/json")
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(res.header("content-type"), Some("application/json"));
    assert_eq!(
        res.json(),
        serde_json::json!({ "message": "Plain laravel error." })
    );
}

#[tokio::test]
async fn supports_laravel_lang_localization_across_errors_specs_docs_and_cli() {
    use laravel::config::Env;
    use laravel::errors::Status;
    use laravel::testing::MakesConsoleRequests;
    use laravel_rust_openapi_doc::{
        LocalizeMiddleware, openapi_spec_for_locale, openapi_spec_unlocalized,
    };

    #[allow(dead_code)]
    #[derive(Debug, thiserror::Error, Status, OpenApiErrors)]
    enum LocalizedError {
        #[error("Invalid pairing poll secret.")]
        #[status(401)]
        #[error_type("INVALID_POLL_SECRET")]
        InvalidPollSecret,

        #[error("This pairing code has expired.")]
        #[status(410)]
        #[error_type("EXPIRED")]
        Expired,

        #[error("This pairing request has already been consumed.")]
        #[status(410)]
        AlreadyConsumed,
    }

    /// Payload for creating a localized subscription.
    #[laravel::input]
    #[derive(OpenApiSchema)]
    #[validate(anyone)]
    struct SubscribeInput {
        /// Subscriber email address.
        #[validate(label = "Email address", required, email)]
        email: String,
    }

    #[derive(Serialize, OpenApiSchema)]
    struct GreetingResponse {
        locale: String,
        message: String,
    }

    async fn greet() -> Json<GreetingResponse> {
        Json(GreetingResponse {
            locale: laravel::lang::locale(),
            message: laravel::lang::get!("Hello from API"),
        })
    }

    #[openapi(
        summary = "Poll pairing status",
        description = "Check whether the pairing request succeeded.",
        errors(LocalizedError)
    )]
    async fn poll_localized() -> laravel::Result<Json<GreetingResponse>> {
        Err(LocalizedError::InvalidPollSecret.into())
    }

    #[openapi(summary = "Subscribe to updates")]
    async fn subscribe(Valid(_input): Valid<SubscribeInput>) -> NoContent {
        NoContent
    }

    async fn unlocalized_ping() -> &'static str {
        "pong"
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let lang_dir = tmp.path().join("lang");
    std::fs::create_dir_all(&lang_dir).expect("create lang dir");

    std::fs::write(
        lang_dir.join("es.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "Localized API": "API Localizada",
            "API description": "Descripción de la API",
            "API Reference": "Referencia de API",
            "Hello from API": "Hola desde la API",
            "Poll pairing status": "Consultar estado de emparejamiento",
            "Check whether the pairing request succeeded.": "Comprueba si la solicitud de emparejamiento tuvo éxito.",
            "Subscribe to updates": "Suscribirse a actualizaciones",
            "Payload for creating a localized subscription.": "Datos para crear una suscripción localizada.",
            "Email address": "Correo electrónico",
            "Subscriber email address.": "Correo electrónico del suscriptor.",
            "Preferred response language.": "Idioma preferido para la respuesta.",
            "Language of the response payload.": "Idioma del cuerpo de la respuesta.",
            "Unauthorized": "No autorizado",
            "Gone": "Ya no disponible",
            "Unprocessable Entity": "Entidad no procesable",
            "Invalid pairing poll secret.": "Secreto de emparejamiento inválido.",
            "This pairing code has expired.": "Este código de emparejamiento ha expirado.",
            "This pairing request has already been consumed.": "Esta solicitud de emparejamiento ya fue consumida.",
            "The given data was invalid.": "Los datos proporcionados no son válidos.",
            "The :attribute field must be a valid email address.": "El campo :attribute debe ser un correo electrónico válido."
        }))
        .unwrap(),
    )
    .expect("write es.json");

    std::fs::write(
        lang_dir.join("pt_BR.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "Localized API": "API Localizada PT",
            "API Reference": "Referência da API",
            "Hello from API": "Olá da API",
            "Poll pairing status": "Consultar status de pareamento"
        }))
        .unwrap(),
    )
    .expect("write pt_BR.json");

    let env: Env = [("APP_LOCALE", "en")].into_iter().collect();
    let base_path = tmp.path().to_path_buf();

    let app = Application::configure()
        .replace_env(env)
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(move |config, _| {
            config.app.base_path = base_path.clone();
            config
                .section_mut::<OpenApiConfig>()
                .title("Localized API")
                .description("API description")
                .scalar("/docs");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().localized().group(|route| {
                    route.get("/greet", greet).summary("Greet caller");
                    route.post("/poll", poll_localized);
                    route.post("/subscribe", subscribe);
                });
                route.openapi().group(|route| {
                    route.get("/plain-ping", unlocalized_ping);
                });
            });
        })
        .with_openapi()
        .create();

    // 1. Auto-enabled via APP_LOCALE=en in Env, and discovered locales (`en`, `es`, `pt-BR`)
    let english_spec = openapi_spec(&app).await.to_value().unwrap();
    assert_eq!(english_spec["info"]["title"], "Localized API");

    let poll_params = english_spec["paths"]["/api/poll"]["post"]["parameters"]
        .as_array()
        .unwrap();
    let accept_lang = poll_params
        .iter()
        .find(|p| p["name"] == "Accept-Language" && p["in"] == "header")
        .expect("localized group should infer Accept-Language header parameter");
    assert_eq!(accept_lang["description"], "Preferred response language.");
    assert_eq!(accept_lang["schema"]["default"], "en");
    assert_eq!(
        accept_lang["schema"]["examples"],
        serde_json::json!(["en", "es", "pt-BR"])
    );

    let content_lang_hdr = &english_spec["paths"]["/api/poll"]["post"]["responses"]["200"]["headers"]
        ["Content-Language"];
    assert_eq!(
        content_lang_hdr["description"],
        "Language of the response payload."
    );
    assert_eq!(
        content_lang_hdr["schema"]["enum"],
        serde_json::json!(["en", "es", "pt-BR"])
    );

    // Non-localized route does not get Accept-Language / Content-Language headers by default
    assert!(
        english_spec["paths"]["/api/plain-ping"]["get"]
            .get("parameters")
            .is_none()
    );
    assert!(
        english_spec["paths"]["/api/plain-ping"]["get"]["responses"]["200"]
            .get("headers")
            .is_none()
    );

    // 2. Explicit locale spec (`openapi_spec_for_locale(&app, "es")`) translates prose & RFC 9457
    //    examples while leaving machine identifiers untouched
    let spanish_spec = openapi_spec_for_locale(&app, "es")
        .await
        .to_value()
        .unwrap();
    assert_eq!(spanish_spec["info"]["title"], "API Localizada");
    assert_eq!(spanish_spec["info"]["description"], "Descripción de la API");

    let es_poll = &spanish_spec["paths"]["/api/poll"]["post"];
    assert_eq!(es_poll["summary"], "Consultar estado de emparejamiento");
    assert_eq!(
        es_poll["description"],
        "Comprueba si la solicitud de emparejamiento tuvo éxito."
    );
    assert_eq!(
        es_poll["responses"]["401"]["content"]["application/problem+json"]["schema"],
        serde_json::json!({
            "allOf": [
                { "$ref": "#/components/schemas/ProblemDetails" },
                {
                    "type": "object",
                    "properties": {
                        "type": {
                            "type": "string",
                            "enum": ["INVALID_POLL_SECRET"]
                        }
                    },
                    "required": ["type"]
                }
            ]
        })
    );
    assert_eq!(
        es_poll["responses"]["401"]["content"]["application/problem+json"]["example"],
        serde_json::json!({
            "type": "INVALID_POLL_SECRET",
            "title": "No autorizado",
            "status": 401,
            "detail": "Secreto de emparejamiento inválido."
        })
    );
    assert_eq!(
        es_poll["responses"]["410"]["description"],
        "- `EXPIRED`: Este código de emparejamiento ha expirado.\n- Esta solicitud de emparejamiento ya fue consumida."
    );
    assert_eq!(
        es_poll["responses"]["410"]["content"]["application/problem+json"]["schema"],
        serde_json::json!({
            "allOf": [
                { "$ref": "#/components/schemas/ProblemDetails" },
                {
                    "type": "object",
                    "properties": {
                        "type": {
                            "type": "string",
                            "enum": ["EXPIRED"]
                        }
                    }
                }
            ]
        })
    );
    assert_eq!(
        es_poll["responses"]["410"]["content"]["application/problem+json"]["examples"]["Expired"]["value"],
        serde_json::json!({
            "type": "EXPIRED",
            "title": "Ya no disponible",
            "status": 410,
            "detail": "Este código de emparejamiento ha expirado."
        })
    );

    // Schema `title` (from `#[validate(label = "Email address")]`) and `description` translate
    let sub_schema = &spanish_spec["components"]["schemas"]["SubscribeInput"];
    assert_eq!(
        sub_schema["description"],
        "Datos para crear una suscripción localizada."
    );
    assert_eq!(
        sub_schema["properties"]["email"]["title"],
        "Correo electrónico"
    );
    assert_eq!(
        sub_schema["properties"]["email"]["description"],
        "Correo electrónico del suscriptor."
    );
    // Wire property names stay untouched
    assert!(sub_schema["properties"].get("email").is_some());

    // 3. Runtime `LocalizeMiddleware` negotiates Accept-Language and sets Content-Language + Vary
    let res = app
        .get("/api/greet")
        .header("accept-language", "es-MX,es;q=0.9,en;q=0.8")
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.header("content-language"), Some("es"));
    assert_eq!(res.header("vary"), Some("Accept-Language"));
    assert_eq!(
        res.json(),
        serde_json::json!({ "locale": "es", "message": "Hola desde la API" })
    );

    let res_pt = app.get("/api/greet").header("accept-language", "pt").await;
    assert_eq!(res_pt.status(), StatusCode::OK);
    assert_eq!(res_pt.header("content-language"), Some("pt-BR"));
    assert_eq!(
        res_pt.json(),
        serde_json::json!({ "locale": "pt_BR", "message": "Olá da API" })
    );

    // 4. Runtime `ProblemJsonMiddleware` localizes `title` & non-validation `detail` while keeping
    //    `type` untranslated, and preserves Laravel's localized `422` validation errors
    let spanish_err = app.post("/api/poll").header("accept-language", "es").await;
    assert_eq!(spanish_err.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        spanish_err.header("content-type"),
        Some("application/problem+json")
    );
    assert_eq!(spanish_err.header("content-language"), Some("es"));
    assert_eq!(spanish_err.header("vary"), Some("Accept-Language"));
    assert_eq!(
        spanish_err.json(),
        serde_json::json!({
            "type": "INVALID_POLL_SECRET",
            "title": "No autorizado",
            "status": 401,
            "detail": "Secreto de emparejamiento inválido."
        })
    );

    let english_err = app.post("/api/poll").await;
    assert_eq!(english_err.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(english_err.header("content-language"), Some("en"));
    assert_eq!(
        english_err.json(),
        serde_json::json!({
            "type": "INVALID_POLL_SECRET",
            "title": "Unauthorized",
            "status": 401,
            "detail": "Invalid pairing poll secret."
        })
    );

    let val_es = app
        .post("/api/subscribe")
        .header("accept-language", "es")
        .json(serde_json::json!({ "email": "not-an-email" }))
        .await;
    assert_eq!(val_es.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        val_es.header("content-type"),
        Some("application/problem+json")
    );
    assert_eq!(val_es.header("content-language"), Some("es"));
    let val_body = val_es.json();
    assert_eq!(val_body["title"], "Entidad no procesable");
    assert_eq!(val_body["status"], 422);
    assert_eq!(
        val_body["errors"]["email"][0],
        "El campo Correo electrónico debe ser un correo electrónico válido."
    );

    // 5. Live `/openapi.json` & `/docs` negotiate locale, return distinct ETags, and support `?locale=`
    let english_http = app.get("/openapi.json").await;
    assert_eq!(english_http.status(), StatusCode::OK);
    assert_eq!(english_http.header("content-language"), Some("en"));
    assert_eq!(english_http.header("vary"), Some("Accept-Language"));
    let english_etag = english_http.header("etag").unwrap().to_owned();
    assert_eq!(english_http.json()["info"]["title"], "Localized API");

    let spanish_http = app
        .get("/openapi.json")
        .header("accept-language", "es")
        .await;
    assert_eq!(spanish_http.status(), StatusCode::OK);
    assert_eq!(spanish_http.header("content-language"), Some("es"));
    assert_eq!(spanish_http.header("vary"), Some("Accept-Language"));
    let spanish_etag = spanish_http.header("etag").unwrap().to_owned();
    assert_ne!(english_etag, spanish_etag);
    assert_eq!(spanish_http.json()["info"]["title"], "API Localizada");

    // 304 Not Modified matches locale-specific ETag
    let es_304 = app
        .get("/openapi.json")
        .header("accept-language", "es")
        .header("if-none-match", &spanish_etag)
        .await;
    assert_eq!(es_304.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(es_304.header("content-language"), Some("es"));
    assert_eq!(es_304.header("vary"), Some("Accept-Language"));

    let pt_query = app.get("/openapi.json?locale=pt_BR").await;
    assert_eq!(pt_query.status(), StatusCode::OK);
    assert_eq!(pt_query.header("content-language"), Some("pt-BR"));
    assert_eq!(pt_query.json()["info"]["title"], "API Localizada PT");

    let docs_es = app.get("/docs").header("accept-language", "es").await;
    assert_eq!(docs_es.status(), StatusCode::OK);
    assert_eq!(docs_es.header("content-language"), Some("es"));
    assert_eq!(docs_es.header("vary"), Some("Accept-Language"));
    let docs_es_html = docs_es.text();
    assert!(docs_es_html.contains(r#"<html lang="es">"#));
    assert!(docs_es_html.contains("<title>API Localizada — Referencia de API</title>"));
    assert!(docs_es_html.contains(r#"data-url="/openapi.json""#));

    let docs_pt = app.get("/docs?locale=pt_BR").await;
    assert_eq!(docs_pt.status(), StatusCode::OK);
    assert_eq!(docs_pt.header("content-language"), Some("pt-BR"));
    let docs_pt_html = docs_pt.text();
    assert!(docs_pt_html.contains(r#"<html lang="pt-BR">"#));
    assert!(docs_pt_html.contains("<title>API Localizada PT — Referência da API</title>"));
    assert!(docs_pt_html.contains(r#"data-url="/openapi.json?locale=pt_BR""#));

    // 6. CLI `openapi:lang-publish` creates and merges `lang/fr.json` cleanly
    app.command("openapi:lang-publish fr")
        .await
        .assert_successful()
        .assert_error_output_contains("OpenAPI messages added");

    let fr_json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(lang_dir.join("fr.json")).unwrap()).unwrap();
    assert_eq!(fr_json["Localized API"], "");
    assert_eq!(fr_json["API Reference"], "");
    assert_eq!(fr_json["Email address"], "");
    assert_eq!(fr_json["Invalid pairing poll secret."], "");
    assert_eq!(fr_json["Unauthorized"], "");
    assert_eq!(fr_json["Gone"], "");
    assert!(fr_json.get("INVALID_POLL_SECRET").is_none());
    assert!(fr_json.get("EXPIRED").is_none());

    // Re-running is idempotent
    app.command("openapi:lang-publish fr")
        .await
        .assert_successful()
        .assert_error_output_contains("No OpenAPI messages to add");

    // 7. CLI `openapi:generate --locale es` writes localized spec and `--check` validates it
    let es_out = tmp.path().join("openapi.es.json");
    let gen_cmd = format!("openapi:generate --locale es --output {}", es_out.display());
    app.command(&gen_cmd).await.assert_successful();
    let written_es: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&es_out).unwrap()).unwrap();
    assert_eq!(written_es["info"]["title"], "API Localizada");
    assert_eq!(
        written_es["paths"]["/api/poll"]["post"]["summary"],
        "Consultar estado de emparejamiento"
    );

    let check_cmd = format!(
        "openapi:generate --locale es --check --output {}",
        es_out.display()
    );
    app.command(&check_cmd)
        .await
        .assert_successful()
        .assert_error_output_contains("up to date");

    // 8. `openapi_spec_unlocalized` always returns canonical English keys
    let raw_spec = openapi_spec_unlocalized(&app).await.to_value().unwrap();
    assert_eq!(raw_spec["info"]["title"], "Localized API");

    // 9. Global `OpenApiConfig::accept_language(true)` + explicit `supported_locales(...)` +
    //    standalone `LocalizeMiddleware` attached outside `.openapi()`
    let global_app = Application::configure()
        .replace_env(Env::default())
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Global Localized API")
                .localize(true)
                .accept_language(true)
                .supported_locales(["en", "es", "de"]);
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route
                    .middleware(LocalizeMiddleware)
                    .openapi()
                    .group(|route| {
                        route.get("/ping", unlocalized_ping);
                    });
            });
        })
        .with_openapi()
        .create();

    let global_spec = openapi_spec(&global_app).await.to_value().unwrap();
    let ping_params = global_spec["paths"]["/api/ping"]["get"]["parameters"]
        .as_array()
        .unwrap();
    let ping_accept = ping_params
        .iter()
        .find(|p| p["name"] == "Accept-Language" && p["in"] == "header")
        .unwrap();
    assert_eq!(ping_accept["schema"]["default"], "en");
    assert_eq!(
        ping_accept["schema"]["examples"],
        serde_json::json!(["en", "es", "de"])
    );
    assert_eq!(
        global_spec["paths"]["/api/ping"]["get"]["responses"]["200"]["headers"]["Content-Language"]
            ["schema"]["enum"],
        serde_json::json!(["en", "es", "de"])
    );

    // 10. `APP_FALLBACK_LOCALE` auto-enables localization, while explicit `.localize(false)` disables it
    let fallback_env: Env = [("APP_FALLBACK_LOCALE", "en")].into_iter().collect();
    let base_path_fallback = tmp.path().to_path_buf();
    let fallback_app = Application::configure()
        .replace_env(fallback_env)
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(move |config, _| {
            config.app.base_path = base_path_fallback.clone();
            config
                .section_mut::<OpenApiConfig>()
                .title("Localized API")
                .serve_schema(true);
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.post("/poll", poll_localized);
                });
            });
        })
        .with_openapi()
        .create();

    let fallback_es = fallback_app
        .get("/openapi.json")
        .header("accept-language", "es")
        .await;
    assert_eq!(fallback_es.status(), StatusCode::OK);
    assert_eq!(fallback_es.header("content-language"), Some("es"));
    assert_eq!(fallback_es.json()["info"]["title"], "API Localizada");

    let disabled_env: Env = [("APP_LOCALE", "en")].into_iter().collect();
    let base_path_disabled = tmp.path().to_path_buf();
    let disabled_app = Application::configure()
        .replace_env(disabled_env)
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(move |config, _| {
            config.app.base_path = base_path_disabled.clone();
            config
                .section_mut::<OpenApiConfig>()
                .title("Localized API")
                .localize(false)
                .serve_schema(true);
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.post("/poll", poll_localized);
                });
            });
        })
        .with_openapi()
        .create();

    let disabled_res = disabled_app
        .get("/openapi.json")
        .header("accept-language", "es")
        .await;
    assert_eq!(disabled_res.status(), StatusCode::OK);
    assert_eq!(disabled_res.header("content-language"), None);
    assert_eq!(disabled_res.json()["info"]["title"], "Localized API");
}

#[tokio::test]
async fn supports_self_documenting_middleware_guards_instance_inspection_and_precedence() {
    use laravel::auth::{Authenticate, RequestGuard};
    use laravel::container::singleton;
    use laravel::errors::Status;
    use laravel::http::middleware::{LimitBody, Throttle};
    use laravel::http::{Middleware, Next, Request, Response};
    use laravel_rust_openapi_doc::{
        MiddlewareDocContext, MiddlewareInstanceDoc, OpenApiMiddleware, ParameterSpec,
        openapi_middleware, openapi_spec_for_locale, openapi_spec_unlocalized,
    };

    #[allow(dead_code)]
    #[derive(Debug, thiserror::Error, Status, OpenApiErrors)]
    enum TenantMiddlewareError {
        #[error("Tenant account is suspended.")]
        #[status(403)]
        #[error_type("TENANT_SUSPENDED")]
        Suspended,

        #[error("Invalid tenant signature token.")]
        #[status(401)]
        #[error_type("INVALID_TENANT_TOKEN")]
        InvalidToken,
    }

    #[derive(Debug, Clone, Serialize, Deserialize, OpenApiSchema)]
    struct TraceInfoDto {
        trace_id: String,
    }

    // 1. Custom zero-sized middleware using `#[openapi_middleware(...)]` with security scheme,
    // compound security, request parameters, custom responses, OpenApiErrors, and all-response +
    // status-specific headers.
    #[openapi_middleware(
        security_scheme(name = "TenantBearer", bearer, description = "Tenant bearer token"),
        security_scheme(
            name = "TenantKey",
            api_key_header("X-Tenant-Key"),
            description = "Tenant API key"
        ),
        security("TenantBearer+TenantKey"),
        header(name = "X-Tenant-Id", required, description = "Target tenant identifier"),
        query(name = "audit", schema = bool, description = "Include audit metadata"),
        response(status = 423, description = "Tenant resource locked"),
        response_header(name = "X-Trace-Id", description = "Distributed trace ID"),
        response_header(status = 200, name = "X-Tenant-Cache", description = "Cache status"),
        errors(TenantMiddlewareError),
    )]
    #[derive(Debug, Clone, Copy, Default)]
    struct TenantContextMiddleware;

    impl Middleware for TenantContextMiddleware {
        async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
            Ok(next.run(request).await)
        }
    }

    // 2. Unused self-documented middleware — its security scheme MUST NOT leak into
    // `components.securitySchemes`.
    #[openapi_middleware(
        security_scheme(
            name = "UnusedSecretScheme",
            bearer,
            description = "Should never appear"
        ),
        security("UnusedSecretScheme"),
        header(name = "X-Unused", required)
    )]
    #[derive(Debug, Clone, Copy, Default)]
    struct UnusedSelfDocMiddleware;

    impl Middleware for UnusedSelfDocMiddleware {
        async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
            Ok(next.run(request).await)
        }
    }

    // 3. Middleware with `no_unauthorized_response` (declares security + 403, does not force 401).
    #[openapi_middleware(
        security_scheme(name = "WebhookHmac", api_key_header("X-Webhook-Signature")),
        security("WebhookHmac"),
        no_unauthorized_response,
        response(status = 403, description = "Invalid webhook signature")
    )]
    #[derive(Debug, Clone, Copy, Default)]
    struct WebhookHmacMiddleware;

    impl Middleware for WebhookHmacMiddleware {
        async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
            Ok(next.run(request).await)
        }
    }

    // 4. Custom `RequestGuard` structs with `#[singleton]` in BOTH attribute orders — NO
    // `OpenApiConfig::guard_security` or `register_guard` calls needed!
    #[singleton]
    #[openapi_middleware(
        security_scheme(
            name = "SelfDocRunnerToken",
            bearer_jwt,
            description = "Self-documented runner JWT"
        ),
        security("SelfDocRunnerToken"),
        header(name = "X-Runner-Version", description = "Runner agent version")
    )]
    #[derive(Debug, Default)]
    struct SelfDocRunnerGuard;

    impl RequestGuard for SelfDocRunnerGuard {
        type User = RunnerDto;

        async fn user(&self, _request: &mut Request) -> laravel::Result<Option<RunnerDto>> {
            Ok(None)
        }
    }

    #[openapi_middleware(
        security_scheme(
            name = "SelfDocDeviceKey",
            api_key_header("X-Device-Key"),
            description = "Self-documented device key"
        ),
        security("SelfDocDeviceKey")
    )]
    #[singleton]
    #[derive(Debug, Default)]
    struct SelfDocDeviceGuard;

    impl RequestGuard for SelfDocDeviceGuard {
        type User = RunnerDto;

        async fn user(&self, _request: &mut Request) -> laravel::Result<Option<RunnerDto>> {
            Ok(None)
        }
    }

    // 5. Self-documented guard whose security is overridden by `OpenApiConfig::guard_security`.
    #[openapi_middleware(
        security_scheme(name = "DefaultOverriddenScheme", bearer),
        security("DefaultOverriddenScheme"),
        header(
            name = "X-Override-Guard-Header",
            description = "Still attached from guard"
        )
    )]
    #[derive(Debug, Default)]
    struct OverriddenSelfDocGuard;

    impl RequestGuard for OverriddenSelfDocGuard {
        type User = RunnerDto;

        async fn user(&self, _request: &mut Request) -> laravel::Result<Option<RunnerDto>> {
            Ok(None)
        }
    }

    // 6. Manual `#[openapi_middleware]` on `impl OpenApiMiddleware` with dynamic config access
    // AND instance-level inspection (`RequireHeader::new("...")`).
    #[derive(Debug, Clone)]
    struct RequireHeader {
        name: &'static str,
        description: &'static str,
    }

    impl RequireHeader {
        const fn new(name: &'static str, description: &'static str) -> Self {
            Self { name, description }
        }
    }

    impl Middleware for RequireHeader {
        async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
            Ok(next.run(request).await)
        }
    }

    #[openapi_middleware]
    impl OpenApiMiddleware for RequireHeader {
        fn describe_openapi(ctx: &mut MiddlewareDocContext<'_>) {
            let api_title = ctx.config().title.clone();
            ctx.parameter(
                ParameterSpec::header(
                    "X-Required-Default",
                    serde_json::json!({ "type": "string" }),
                )
                .required(true)
                .description(format!("Required header for {api_title}")),
            );
        }

        fn describe_instance(&self) -> Option<MiddlewareInstanceDoc> {
            let name = self.name;
            let description = self.description;
            Some(MiddlewareInstanceDoc::new(move |ctx| {
                ctx.parameter(
                    ParameterSpec::header(name, serde_json::json!({ "type": "string" }))
                        .required(true)
                        .description(description),
                );
            }))
        }
    }

    // 7. Global / outer-router middleware (never passed to `.openapi().middleware(...)`).
    #[openapi_middleware(
        response_header(name = "X-Global-Correlation", description = "Global correlation ID"),
        response(status = 502, description = "Upstream gateway failure")
    )]
    #[derive(Debug, Clone, Copy, Default)]
    struct GlobalAuditMiddleware;

    impl Middleware for GlobalAuditMiddleware {
        async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
            Ok(next.run(request).await)
        }
    }

    async fn simple_ok() -> Json<TraceInfoDto> {
        Json(TraceInfoDto {
            trace_id: "t1".to_owned(),
        })
    }

    async fn optional_runner_handler(_user: Option<Authenticated<RunnerDto>>) -> &'static str {
        "ok"
    }

    #[openapi(public)]
    async fn public_annotated_handler() -> &'static str {
        "public"
    }

    #[openapi(security("HandlerOverrideScheme"))]
    async fn handler_sec_override() -> &'static str {
        "handler-sec"
    }

    let tmp = tempfile::tempdir().unwrap();
    let lang_dir = tmp.path().join("lang");
    std::fs::create_dir_all(&lang_dir).unwrap();
    std::fs::write(
        lang_dir.join("es.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "Tenant bearer token": "Token portador del inquilino",
            "Target tenant identifier": "Identificador del inquilino",
            "Tenant resource locked": "Recurso del inquilino bloqueado",
            "Distributed trace ID": "ID de traza distribuida"
        }))
        .unwrap(),
    )
    .unwrap();

    let base_path = tmp.path().to_path_buf();
    let app = Application::configure()
        .replace_env([("APP_LOCALE", "en")].into_iter().collect())
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(move |config, _| {
            config.app.base_path = base_path.clone();
            config
                .section_mut::<OpenApiConfig>()
                .title("Self-Doc Middleware API")
                .security_scheme(
                    "HandlerOverrideScheme",
                    SecurityScheme::bearer("Handler override scheme"),
                )
                .security_scheme(
                    "GroupOverrideScheme",
                    SecurityScheme::bearer("Group override scheme"),
                )
                .security_scheme(
                    "RouteOverrideScheme",
                    SecurityScheme::bearer("Route override scheme"),
                )
                .security_for_guard::<OverriddenSelfDocGuard>(
                    "ConfigOverrideScheme",
                    SecurityScheme::bearer("Config override beats self-doc"),
                )
                .security_for_session(
                    "SessionCookie",
                    SecurityScheme::api_key_cookie("laravel_session", "Session cookie"),
                );
        })
        .with_routing(|r, _| {
            r.api(|route| {
                // Global/outer middleware outside `.openapi()`, plus outer `Throttle` & outer
                // `RequireHeader` (testing type-level fallback from `RouteTable`).
                route
                    .middleware(GlobalAuditMiddleware)
                    .openapi()
                    .group(|route| {
                        // A. Full custom declarative middleware
                        route
                            .get("/tenant", simple_ok)
                            .middleware(TenantContextMiddleware);

                        // B. `.without_middleware::<TenantContextMiddleware>()` suppresses everything
                        route
                            .prefix("/suppressed")
                            .middleware(TenantContextMiddleware)
                            .group(|route| {
                                route
                                    .get("/open", simple_ok)
                                    .without_middleware::<TenantContextMiddleware>();
                            });

                        // C. `no_unauthorized_response` middleware
                        route
                            .post("/webhook", simple_ok)
                            .middleware(WebhookHmacMiddleware);

                        // D. Self-documented RequestGuard chain `.or().or_session().optional()`
                        // WITHOUT any `OpenApiConfig` registration!
                        route
                            .get("/runner-feed", optional_runner_handler)
                            .middleware(
                                Authenticate::via::<SelfDocRunnerGuard>()
                                    .or::<SelfDocDeviceGuard>()
                                    .or_session()
                                    .optional(),
                            );

                        // E. Self-documented guard overridden by `OpenApiConfig::guard_security`
                        route
                            .get("/config-override", simple_ok)
                            .middleware(Authenticate::via::<OverriddenSelfDocGuard>());

                        // F. Precedence: route > handler `#[openapi(...)]` > group > middleware
                        route
                            .prefix("/precedence")
                            .middleware(Authenticate::via::<SelfDocRunnerGuard>())
                            .security("GroupOverrideScheme")
                            .group(|route| {
                                // Inherits group override (beats middleware)
                                route.get("/group-wins", simple_ok);
                                // Handler `#[openapi(public)]` beats group override
                                route.get("/handler-public-wins", public_annotated_handler);
                                // Handler `#[openapi(security(...))]` beats group override
                                route.get("/handler-sec-wins", handler_sec_override);
                                // Route `.security(...)` beats handler `#[openapi(security(...))]`
                                route
                                    .get("/route-wins", handler_sec_override)
                                    .security("RouteOverrideScheme");
                            });

                        // G. Instance-level parameterized middleware (two instances on one route)
                        route
                            .get("/instance-headers", simple_ok)
                            .middleware(RequireHeader::new("X-Region", "Deployment region"))
                            .middleware(RequireHeader::new("X-Workspace", "Workspace slug"));

                        // H. Instance-level Throttle enrichment
                        route
                            .get("/throttled-enriched", simple_ok)
                            .middleware(Throttle::per_minute(60));

                        // I. LimitBody override precedence: group limit -> route none (suppressed),
                        // and group none -> route limit (re-enabled).
                        route
                            .prefix("/limits-off")
                            .middleware(LimitBody::megabytes(5))
                            .group(|route| {
                                route
                                    .post("/stream", simple_ok)
                                    .middleware(LimitBody::none());
                            });
                        route
                            .prefix("/limits-on")
                            .middleware(LimitBody::none())
                            .group(|route| {
                                route
                                    .post("/bounded", simple_ok)
                                    .middleware(LimitBody::megabytes(2));
                            });
                    });

                // J. Outer-router self-documented guard, outer RequireHeader, and outer Throttle
                // (never passed to `.openapi().middleware(...)`, resolved purely via `RouteTable`).
                route
                    .prefix("/outer")
                    .middleware(Authenticate::via::<SelfDocRunnerGuard>())
                    .middleware(RequireHeader::new("X-Ignored-At-Type-Level", "Ignored"))
                    .middleware(Throttle::per_minute(30))
                    .openapi()
                    .group(|route| {
                        route.get("/item", simple_ok);
                    });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec_unlocalized(&app).await.to_value().unwrap();

    // Verify unused security schemes do NOT leak into `components.securitySchemes`.
    let schemes = spec["components"]["securitySchemes"].as_object().unwrap();
    assert!(!schemes.contains_key("UnusedSecretScheme"));
    assert!(!schemes.contains_key("DefaultOverriddenScheme"));
    assert!(schemes.contains_key("TenantBearer"));
    assert!(schemes.contains_key("TenantKey"));
    assert!(schemes.contains_key("WebhookHmac"));
    assert!(schemes.contains_key("SelfDocRunnerToken"));
    assert!(schemes.contains_key("SelfDocDeviceKey"));
    assert_eq!(schemes["SelfDocRunnerToken"]["bearerFormat"], "JWT");
    assert_eq!(schemes["SelfDocDeviceKey"]["in"], "header");
    assert_eq!(schemes["SelfDocDeviceKey"]["name"], "X-Device-Key");

    // A. Full custom declarative middleware + global outer middleware + ProblemDetails formatting
    let tenant_op = &spec["paths"]["/api/tenant"]["get"];
    assert_eq!(
        tenant_op["security"],
        serde_json::json!([{ "TenantBearer": [], "TenantKey": [] }])
    );
    let tenant_params = tenant_op["parameters"].as_array().unwrap();
    assert!(tenant_params.iter().any(|p| {
        p["name"] == "X-Tenant-Id"
            && p["in"] == "header"
            && p["required"] == true
            && p["description"] == "Target tenant identifier"
    }));
    assert!(tenant_params.iter().any(|p| {
        p["name"] == "audit" && p["in"] == "query" && p["schema"]["type"] == "boolean"
    }));
    // 401 came from `TenantMiddlewareError` (rich RFC 9457 type), NOT overwritten by generic 401!
    assert_eq!(
        tenant_op["responses"]["401"]["content"]["application/problem+json"]["example"]["type"],
        "INVALID_TENANT_TOKEN"
    );
    assert_eq!(
        tenant_op["responses"]["403"]["content"]["application/problem+json"]["example"]["type"],
        "TENANT_SUSPENDED"
    );
    // 423 and 502 (empty 4xx/5xx from middleware) received `ProblemDetails` body format!
    assert_eq!(
        tenant_op["responses"]["423"]["description"],
        "Tenant resource locked"
    );
    assert_eq!(
        tenant_op["responses"]["423"]["content"]["application/problem+json"]["schema"]["$ref"],
        "#/components/schemas/ProblemDetails"
    );
    assert_eq!(
        tenant_op["responses"]["502"]["description"],
        "Upstream gateway failure"
    );
    assert_eq!(
        tenant_op["responses"]["502"]["content"]["application/problem+json"]["schema"]["$ref"],
        "#/components/schemas/ProblemDetails"
    );
    // All-response headers (`X-Trace-Id` & `X-Global-Correlation`) attached to 200, 401, 403, 423, 502
    for status in ["200", "401", "403", "423", "502"] {
        assert_eq!(
            tenant_op["responses"][status]["headers"]["X-Trace-Id"]["description"],
            "Distributed trace ID"
        );
        assert_eq!(
            tenant_op["responses"][status]["headers"]["X-Global-Correlation"]["description"],
            "Global correlation ID"
        );
    }
    // Status-specific header `X-Tenant-Cache` only on 200, not 423
    assert!(tenant_op["responses"]["200"]["headers"]["X-Tenant-Cache"].is_object());
    assert!(tenant_op["responses"]["423"]["headers"]["X-Tenant-Cache"].is_null());

    // B. `.without_middleware::<TenantContextMiddleware>()` suppresses security, params, responses, headers
    let suppressed_op = &spec["paths"]["/api/suppressed/open"]["get"];
    assert!(suppressed_op["security"].is_null());
    assert!(suppressed_op["parameters"].is_null());
    assert!(suppressed_op["responses"]["401"].is_null());
    assert!(suppressed_op["responses"]["403"].is_null());
    assert!(suppressed_op["responses"]["423"].is_null());
    assert!(suppressed_op["responses"]["200"]["headers"]["X-Trace-Id"].is_null());
    // Global outer middleware is still active
    assert!(suppressed_op["responses"]["200"]["headers"]["X-Global-Correlation"].is_object());

    // C. `no_unauthorized_response` does not add 401
    let webhook_op = &spec["paths"]["/api/webhook"]["post"];
    assert_eq!(
        webhook_op["security"],
        serde_json::json!([{ "WebhookHmac": [] }])
    );
    assert!(webhook_op["responses"]["401"].is_null());
    assert_eq!(
        webhook_op["responses"]["403"]["description"],
        "Invalid webhook signature"
    );

    // D. Self-documented guard chain `.or().or_session().optional()` without `OpenApiConfig`
    let runner_feed = &spec["paths"]["/api/runner-feed"]["get"];
    assert_eq!(
        runner_feed["security"],
        serde_json::json!([
            { "SelfDocRunnerToken": [] },
            { "SelfDocDeviceKey": [] },
            { "SessionCookie": [] },
            {}
        ])
    );
    assert!(runner_feed["responses"]["401"].is_null());
    assert!(
        runner_feed["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "X-Runner-Version" && p["in"] == "header")
    );

    // E. `OpenApiConfig::guard_security` takes precedence over self-documented guard security,
    // while non-security metadata (headers) from the guard still applies!
    let config_override = &spec["paths"]["/api/config-override"]["get"];
    assert_eq!(
        config_override["security"],
        serde_json::json!([{ "ConfigOverrideScheme": [] }])
    );
    assert!(
        config_override["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "X-Override-Guard-Header")
    );

    // F. Full precedence chain: route > handler > group > middleware
    assert_eq!(
        spec["paths"]["/api/precedence/group-wins"]["get"]["security"],
        serde_json::json!([{ "GroupOverrideScheme": [] }])
    );
    assert_eq!(
        spec["paths"]["/api/precedence/handler-public-wins"]["get"]["security"],
        serde_json::json!([])
    );
    assert_eq!(
        spec["paths"]["/api/precedence/handler-sec-wins"]["get"]["security"],
        serde_json::json!([{ "HandlerOverrideScheme": [] }])
    );
    assert_eq!(
        spec["paths"]["/api/precedence/route-wins"]["get"]["security"],
        serde_json::json!([{ "RouteOverrideScheme": [] }])
    );

    // G. Instance-level parameterized middleware captured BOTH instances
    let inst_params = spec["paths"]["/api/instance-headers"]["get"]["parameters"]
        .as_array()
        .unwrap();
    assert!(inst_params.iter().any(|p| {
        p["name"] == "X-Region" && p["required"] == true && p["description"] == "Deployment region"
    }));
    assert!(inst_params.iter().any(|p| {
        p["name"] == "X-Workspace" && p["required"] == true && p["description"] == "Workspace slug"
    }));

    // H. Instance-level Throttle enrichment
    let enriched_throttle = &spec["paths"]["/api/throttled-enriched"]["get"];
    assert_eq!(
        enriched_throttle["responses"]["429"]["description"],
        "Too Many Requests"
    );
    assert_eq!(
        enriched_throttle["responses"]["429"]["headers"]["Retry-After"]["example"],
        60
    );
    assert_eq!(
        enriched_throttle["responses"]["200"]["headers"]["X-RateLimit-Limit"]["example"],
        60
    );
    assert!(
        enriched_throttle["responses"]["200"]["headers"]["X-RateLimit-Limit"]["description"]
            .as_str()
            .unwrap()
            .contains("60 per minute")
    );

    // I. LimitBody group/route suppression and re-enabling
    assert!(spec["paths"]["/api/limits-off/stream"]["post"]["responses"]["413"].is_null());
    assert_eq!(
        spec["paths"]["/api/limits-on/bounded"]["post"]["responses"]["413"]["description"],
        "Content Too Large"
    );

    // J. Outer-router self-documented guard, RequireHeader (type-level fallback using config.title),
    // and outer Throttle (type-level fallback without instance example)
    let outer_op = &spec["paths"]["/api/outer/item"]["get"];
    assert_eq!(
        outer_op["security"],
        serde_json::json!([{ "SelfDocRunnerToken": [] }])
    );
    assert!(outer_op["responses"]["401"].is_object());
    let outer_params = outer_op["parameters"].as_array().unwrap();
    assert!(outer_params.iter().any(|p| p["name"] == "X-Runner-Version"));
    assert!(outer_params.iter().any(|p| {
        p["name"] == "X-Required-Default"
            && p["description"] == "Required header for Self-Doc Middleware API"
    }));
    assert_eq!(
        outer_op["responses"]["429"]["description"],
        "Too Many Requests"
    );
    assert!(outer_op["responses"]["200"]["headers"]["X-RateLimit-Limit"]["example"].is_null());

    // K. Localization translates self-documented middleware strings too!
    let es_spec = openapi_spec_for_locale(&app, "es")
        .await
        .to_value()
        .unwrap();
    assert_eq!(
        es_spec["components"]["securitySchemes"]["TenantBearer"]["description"],
        "Token portador del inquilino"
    );
    let es_tenant = &es_spec["paths"]["/api/tenant"]["get"];
    assert_eq!(
        es_tenant["responses"]["423"]["description"],
        "Recurso del inquilino bloqueado"
    );
    assert_eq!(
        es_tenant["responses"]["200"]["headers"]["X-Trace-Id"]["description"],
        "ID de traza distribuida"
    );
    assert!(
        es_tenant["parameters"].as_array().unwrap().iter().any(
            |p| p["name"] == "X-Tenant-Id" && p["description"] == "Identificador del inquilino"
        )
    );
}

mod nullability_model_fixtures {
    use laravel::db::Json as DbJson;
    use laravel::model::{BelongsTo, HasMany, HasOne, model};
    use laravel::time::Timestamp;
    use laravel_rust_openapi_doc::OpenApiSchema;
    use serde::{Deserialize, Serialize};

    #[model]
    #[derive(OpenApiSchema)]
    pub struct OrgAccount {
        pub id: i64,
        pub name: String,
    }

    #[model]
    #[derive(OpenApiSchema)]
    pub struct ProfileRecord {
        pub id: i64,
        pub member_model_id: i64,
        pub bio: Option<String>,
    }

    #[model]
    #[derive(OpenApiSchema)]
    pub struct NoteRecord {
        pub id: i64,
        pub member_model_id: i64,
        pub body: String,
    }

    #[allow(dead_code)]
    #[derive(Debug, Clone, Serialize, Deserialize, OpenApiSchema)]
    pub struct SettingsBlob {
        pub theme: String,
        pub accent: Option<String>,
    }

    #[model]
    #[derive(OpenApiSchema)]
    pub struct MemberModel {
        pub id: i64,
        pub org_account_id: i64,
        pub email: String,
        pub display_name: Option<String>,
        pub last_login_at: Option<Timestamp>,
        pub settings: DbJson<Option<SettingsBlob>>,
        #[belongs_to]
        pub org_account: BelongsTo<OrgAccount>,
        #[has_one]
        pub profile: HasOne<ProfileRecord>,
        #[has_many]
        pub notes: HasMany<NoteRecord>,
    }
}

#[tokio::test]
async fn decouples_nullability_from_omissibility_across_dtos_enums_models_and_queries() {
    use laravel::Enum as LaravelEnum;
    use laravel::db::Json as DbJson;
    use laravel::validation::Sometimes;
    use nullability_model_fixtures::MemberModel;
    use std::sync::Arc;

    #[allow(dead_code, clippy::ref_option)]
    fn is_custom_skip(v: &Option<String>) -> bool {
        v.as_deref().is_some_and(str::is_empty)
    }

    #[allow(dead_code)]
    #[derive(Serialize, Deserialize, OpenApiSchema)]
    struct NestedTarget {
        id: u64,
    }

    #[allow(dead_code)]
    #[derive(Debug, Clone, Serialize, Deserialize, LaravelEnum, OpenApiSchema)]
    #[serde(rename_all = "snake_case")]
    enum FilterStatus {
        Active,
        Archived,
    }

    #[allow(dead_code)]
    #[derive(OpenApiSchema)]
    struct WrappedNullable(Option<String>);

    #[allow(dead_code)]
    #[derive(OpenApiSchema)]
    struct WrappedSometimes(Sometimes<String>);

    #[allow(dead_code)]
    #[derive(OpenApiSchema)]
    struct MatrixResponseDto {
        // Plain T: required, non-null
        required_str: String,
        // Plain Option<T>: required, nullable (2-state, no #[openapi(required)] needed)
        nullable_str: Option<String>,
        nullable_nested: Option<NestedTarget>,
        // Option<T> with #[openapi(optional)] and #[serde(default)]: not required, nullable
        #[openapi(optional)]
        opt_attr_nullable: Option<String>,
        #[serde(default)]
        serde_default_nullable: Option<String>,
        // Sometimes<T>: not required, non-null (even with #[validate(required)])
        sometimes_str: Sometimes<String>,
        #[validate(required)]
        sometimes_validated_req: Sometimes<String>,
        // Sometimes<Option<T>>: not required, nullable (intentional tri-state)
        sometimes_nullable: Sometimes<Option<String>>,
        // skip_serializing_if = Option::is_none (all path variants): not required, non-null
        #[serde(skip_serializing_if = "Option::is_none")]
        skip_short: Option<String>,
        #[serde(skip_serializing_if = "std::option::Option::is_none")]
        skip_std: Option<String>,
        #[serde(skip_serializing_if = "core::option::Option::is_none")]
        skip_core: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        skip_nested: Option<NestedTarget>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[validate(one_of(["a", "b"]))]
        skip_enum: Option<String>,
        // Other skip_serializing_if predicates: not required, schema preserved
        #[serde(skip_serializing_if = "Vec::is_empty")]
        skip_vec: Vec<String>,
        #[serde(skip_serializing_if = "is_custom_skip")]
        skip_custom_opt: Option<String>,
        // Explicit override: #[openapi(required)] on Sometimes<T>
        #[openapi(required)]
        forced_required_sometimes: Sometimes<String>,
        // Wrappers forwarding IS_NULLABLE / IS_OPTIONAL_FIELD / IS_OMISSIBLE
        boxed_nullable: Box<Option<String>>,
        arc_sometimes: Arc<Sometimes<String>>,
        db_json_sometimes: DbJson<Sometimes<String>>,
        newtype_nullable: WrappedNullable,
        newtype_sometimes: WrappedSometimes,
    }

    #[allow(dead_code)]
    #[derive(OpenApiSchema)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    enum VariantMatrixEvent {
        Record {
            id: u64,
            summary: Option<String>,
            patch_title: Sometimes<String>,
            #[validate(required)]
            patch_required_title: Sometimes<String>,
            patch_clearable: Sometimes<Option<String>>,
            #[serde(skip_serializing_if = "Option::is_none")]
            note: Option<String>,
            #[serde(skip_serializing_if = "std::option::Option::is_none")]
            target: Option<NestedTarget>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            labels: Vec<String>,
            #[openapi(optional)]
            optional_meta: Option<String>,
        },
    }

    #[allow(dead_code)]
    #[derive(OpenApiSchema)]
    #[serde(tag = "kind", rename_all = "snake_case", default)]
    enum ContainerDefaultEvent {
        Draft {
            title: String,
            #[validate(required)]
            code: String,
            #[validate(required)]
            maybe_code: Sometimes<String>,
        },
    }

    #[laravel::query]
    #[derive(OpenApiSchema)]
    struct SearchMatrixQuery {
        pub org: String,
        pub q: Option<String>,
        pub status: Option<FilterStatus>,
        #[validate(one_of(["asc", "desc"]))]
        pub dir: Option<String>,
        #[default = 20]
        pub limit: u32,
        #[openapi(required)]
        pub explicit_required_opt: Option<String>,
        #[validate(required)]
        pub validated_required_opt: Option<String>,
    }

    #[allow(dead_code)]
    #[derive(OpenApiSchema)]
    struct OmissibleQueryParams {
        #[validate(required)]
        pub omissible_validated: Sometimes<Option<String>>,
    }

    async fn get_member() -> Json<MemberModel> {
        unreachable!("schema introspection only")
    }

    async fn search_matrix(Query(_q): Query<SearchMatrixQuery>) -> NoContent {
        NoContent
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route
                        .get("/matrix", legacy_ping)
                        .json_response::<MatrixResponseDto>("200", "Matrix DTO");
                    route.get("/member", get_member);
                    route
                        .get("/events", legacy_ping)
                        .json_response::<VariantMatrixEvent>("200", "Variant matrix");
                    route
                        .get("/default-events", legacy_ping)
                        .json_response::<ContainerDefaultEvent>("200", "Default events");
                    route.get("/search", search_matrix);
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();
    let schemas = &spec["components"]["schemas"];

    // 1. MatrixResponseDto
    let dto = &schemas["MatrixResponseDto"];
    let dto_props = &dto["properties"];
    let dto_req: Vec<&str> = dto["required"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();

    // Required fields: T, Option<T>, forced #[openapi(required)], and non-optional wrappers
    for field in [
        "required_str",
        "nullable_str",
        "nullable_nested",
        "forced_required_sometimes",
        "boxed_nullable",
        "newtype_nullable",
    ] {
        assert!(
            dto_req.contains(&field),
            "expected `{field}` in required, got {dto_req:?}"
        );
    }

    // Optional fields: #[openapi(optional)], #[serde(default)], Sometimes<T>, Sometimes<Option<T>>,
    // skip_serializing_if, and optional wrappers
    for field in [
        "opt_attr_nullable",
        "serde_default_nullable",
        "sometimes_str",
        "sometimes_validated_req",
        "sometimes_nullable",
        "skip_short",
        "skip_std",
        "skip_core",
        "skip_nested",
        "skip_enum",
        "skip_vec",
        "skip_custom_opt",
        "arc_sometimes",
        "db_json_sometimes",
        "newtype_sometimes",
    ] {
        assert!(
            !dto_req.contains(&field),
            "did not expect `{field}` in required, got {dto_req:?}"
        );
    }

    // Verify exact property schemas
    assert_eq!(
        dto_props["required_str"],
        serde_json::json!({ "type": "string" })
    );
    assert_eq!(
        dto_props["nullable_str"],
        serde_json::json!({ "type": ["string", "null"] })
    );
    assert_eq!(
        dto_props["nullable_nested"],
        serde_json::json!({
            "anyOf": [{ "$ref": "#/components/schemas/NestedTarget" }, { "type": "null" }]
        })
    );
    assert_eq!(
        dto_props["opt_attr_nullable"],
        serde_json::json!({ "type": ["string", "null"] })
    );
    assert_eq!(
        dto_props["serde_default_nullable"],
        serde_json::json!({ "type": ["string", "null"] })
    );
    assert_eq!(
        dto_props["sometimes_str"],
        serde_json::json!({ "type": "string" })
    );
    assert_eq!(
        dto_props["sometimes_validated_req"],
        serde_json::json!({ "type": "string" })
    );
    assert_eq!(
        dto_props["sometimes_nullable"],
        serde_json::json!({ "type": ["string", "null"] })
    );
    assert_eq!(
        dto_props["skip_short"],
        serde_json::json!({ "type": "string" })
    );
    assert_eq!(
        dto_props["skip_std"],
        serde_json::json!({ "type": "string" })
    );
    assert_eq!(
        dto_props["skip_core"],
        serde_json::json!({ "type": "string" })
    );
    assert_eq!(
        dto_props["skip_nested"],
        serde_json::json!({ "$ref": "#/components/schemas/NestedTarget" })
    );
    assert_eq!(
        dto_props["skip_enum"],
        serde_json::json!({ "type": "string", "enum": ["a", "b"] })
    );
    assert_eq!(
        dto_props["skip_vec"],
        serde_json::json!({ "type": "array", "items": { "type": "string" } })
    );
    assert_eq!(
        dto_props["skip_custom_opt"],
        serde_json::json!({ "type": ["string", "null"] })
    );

    // 2. #[model] with nullable columns (required) AND relations (optional)
    let member = &schemas["MemberModel"];
    let member_req: Vec<&str> = member["required"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    for col in [
        "id",
        "org_account_id",
        "email",
        "display_name",
        "last_login_at",
        "settings",
    ] {
        assert!(
            member_req.contains(&col),
            "expected column `{col}` in MemberModel.required, got {member_req:?}"
        );
    }
    for rel in [
        "org_account",
        "org_account_count",
        "org_account_exists",
        "profile",
        "profile_count",
        "profile_exists",
        "notes",
        "notes_count",
        "notes_exists",
    ] {
        assert!(
            !member_req.contains(&rel),
            "expected relation `{rel}` to stay optional in MemberModel, got {member_req:?}"
        );
    }
    assert_eq!(
        member["properties"]["display_name"],
        serde_json::json!({ "type": ["string", "null"] })
    );
    assert_eq!(
        member["properties"]["last_login_at"],
        serde_json::json!({ "type": ["string", "null"], "format": "date-time" })
    );

    // 3. Enum struct variants parity (Option<T>, Sometimes<T>, skip_serializing_if, container default)
    let record_variant = &schemas["VariantMatrixEvent"]["oneOf"][0];
    let variant_req: Vec<&str> = record_variant["required"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert_eq!(variant_req, vec!["kind", "id", "summary"]);
    assert_eq!(
        record_variant["properties"]["summary"],
        serde_json::json!({ "type": ["string", "null"] })
    );
    assert_eq!(
        record_variant["properties"]["patch_title"],
        serde_json::json!({ "type": "string" })
    );
    assert_eq!(
        record_variant["properties"]["patch_clearable"],
        serde_json::json!({ "type": ["string", "null"] })
    );
    assert_eq!(
        record_variant["properties"]["note"],
        serde_json::json!({ "type": "string" })
    );
    assert_eq!(
        record_variant["properties"]["target"],
        serde_json::json!({ "$ref": "#/components/schemas/NestedTarget" })
    );
    assert_eq!(
        record_variant["properties"]["labels"],
        serde_json::json!({ "type": "array", "items": { "type": "string" } })
    );
    assert_eq!(
        record_variant["properties"]["optional_meta"],
        serde_json::json!({ "type": ["string", "null"] })
    );

    let draft_variant = &schemas["ContainerDefaultEvent"]["oneOf"][0];
    let draft_req: Vec<&str> = draft_variant["required"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    // `title` omitted via container #[serde(default)], `code` required via #[validate(required)],
    // `maybe_code` omitted because Sometimes<T>::IS_OMISSIBLE = true.
    assert_eq!(draft_req, vec!["kind", "code"]);

    // 4. Query<SearchMatrixQuery> parameters
    let search_params = spec["paths"]["/api/search"]["get"]["parameters"]
        .as_array()
        .unwrap();
    let find_param = |name: &str| {
        search_params
            .iter()
            .find(|p| p["name"] == name)
            .unwrap_or_else(|| panic!("missing query param `{name}`"))
    };

    assert_eq!(find_param("org")["required"], true);
    assert_eq!(
        find_param("org")["schema"],
        serde_json::json!({ "type": "string" })
    );

    assert_eq!(find_param("q")["required"], false);
    assert_eq!(
        find_param("q")["schema"],
        serde_json::json!({ "type": "string" })
    );

    assert_eq!(find_param("status")["required"], false);
    assert_eq!(
        find_param("status")["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/FilterStatus" })
    );

    assert_eq!(find_param("dir")["required"], false);
    assert_eq!(
        find_param("dir")["schema"],
        serde_json::json!({ "type": "string", "enum": ["asc", "desc"] })
    );

    assert_eq!(find_param("limit")["required"], false);
    assert_eq!(find_param("limit")["schema"]["default"], 20);

    assert_eq!(find_param("explicit_required_opt")["required"], true);
    assert_eq!(
        find_param("explicit_required_opt")["schema"],
        serde_json::json!({ "type": "string" })
    );

    assert_eq!(find_param("validated_required_opt")["required"], true);
    assert_eq!(
        find_param("validated_required_opt")["schema"],
        serde_json::json!({ "type": "string" })
    );

    // Omissible Sometimes<Option<String>> with #[validate(required)] in as_parameters(Query)
    let mut reg = laravel_rust_openapi_doc::SchemaRegistry::new();
    let omissible_params = <OmissibleQueryParams as OpenApiSchema>::as_parameters(
        &mut reg,
        laravel_rust_openapi_doc::ParameterLocation::Query,
    );
    assert_eq!(omissible_params.len(), 1);
    assert!(!omissible_params[0].required);
    assert_eq!(
        omissible_params[0].schema,
        Some(serde_json::json!({ "type": "string" }))
    );
}

#[tokio::test]
async fn emits_typed_error_type_enums_in_problem_details_error_schemas() {
    use laravel::errors::Status;
    use laravel::http::StatusCode;

    #[derive(Debug, Serialize, OpenApiSchema)]
    struct CustomConflictBody {
        retry_token: String,
    }

    #[allow(dead_code)]
    #[derive(Debug, thiserror::Error, Status, OpenApiErrors)]
    enum TypedErrorMatrix {
        // 400: single untyped variant -> plain ProblemDetails $ref
        #[error("Malformed request.")]
        #[status(400)]
        Malformed,

        // 401: single typed variant -> allOf with required type + 1-element enum + singular example
        #[error("Poll secret is invalid.")]
        #[status(401)]
        #[error_type("INVALID_POLL_SECRET")]
        InvalidPollSecret,

        // 404: multiple untyped variants -> plain ProblemDetails $ref
        #[error("Runner not found.")]
        #[status(404)]
        RunnerNotFound,

        #[error("Organization not found.")]
        #[status(404)]
        OrgNotFound,

        // 409: multiple typed variants with distinct codes + duplicate code with different detail
        #[error("Pairing request has already been approved.")]
        #[status(StatusCode::CONFLICT)]
        #[error_type("PAIRING_CONFLICT")]
        AlreadyApproved,

        #[error("Runner belongs to another organization.")]
        #[status(409)]
        #[openapi(type = "WRONG_ORGANIZATION")]
        WrongOrganization,

        #[error("Pairing request is locked by another operation.")]
        #[status(409)]
        #[error_type("PAIRING_CONFLICT")]
        LockedByOtherOperation,

        // 410: mixed typed + untyped variants -> allOf with enum, `type` NOT required
        #[error("Pairing code has expired.")]
        #[status(410)]
        #[error_type("PAIRING_EXPIRED")]
        PairingExpired,

        #[error("Pairing session is no longer available.")]
        #[status(410)]
        SessionGone,

        #[error("Pairing code was already consumed.")]
        #[status(410)]
        #[openapi(type = "PAIRING_ALREADY_CONSUMED")]
        PairingAlreadyConsumed,

        // 423: mixed custom body + typed ProblemDetails variants on same status
        #[error("Custom locked payload.")]
        #[status(423)]
        #[openapi(body = CustomConflictBody)]
        CustomLocked,

        #[error("Resource locked for maintenance.")]
        #[status(423)]
        #[error_type("MAINTENANCE_LOCK")]
        MaintenanceLock,

        #[error("Resource locked for billing review.")]
        #[status(423)]
        #[error_type("BILLING_LOCK")]
        BillingLock,
    }

    #[openapi(errors(TypedErrorMatrix))]
    async fn error_matrix_handler() -> laravel::Result<NoContent> {
        Ok(NoContent)
    }

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Typed Errors API")
                .version("1.0.0");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.post("/matrix", error_matrix_handler);
                });
            });
        })
        .with_openapi()
        .create();

    let spec = openapi_spec(&app).await.to_value().unwrap();
    let responses = &spec["paths"]["/api/matrix"]["post"]["responses"];

    // 400: single untyped variant -> bare $ref
    assert_eq!(
        responses["400"]["content"]["application/problem+json"]["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/ProblemDetails" })
    );
    assert_eq!(
        responses["400"]["content"]["application/problem+json"]["example"],
        serde_json::json!({
            "title": "Bad Request",
            "status": 400,
            "detail": "Malformed request."
        })
    );

    // 401: single typed variant -> allOf extending ProblemDetails with required 1-element enum + singular example
    assert_eq!(responses["401"]["description"], "Poll secret is invalid.");
    assert_eq!(
        responses["401"]["content"]["application/problem+json"]["schema"],
        serde_json::json!({
            "allOf": [
                { "$ref": "#/components/schemas/ProblemDetails" },
                {
                    "type": "object",
                    "properties": {
                        "type": {
                            "type": "string",
                            "enum": ["INVALID_POLL_SECRET"]
                        }
                    },
                    "required": ["type"]
                }
            ]
        })
    );
    assert_eq!(
        responses["401"]["content"]["application/problem+json"]["example"],
        serde_json::json!({
            "type": "INVALID_POLL_SECRET",
            "title": "Unauthorized",
            "status": 401,
            "detail": "Poll secret is invalid."
        })
    );
    assert!(
        responses["401"]["content"]["application/problem+json"]
            .get("examples")
            .is_none()
    );

    // 404: multiple untyped variants -> bare $ref + named examples
    assert_eq!(
        responses["404"]["content"]["application/problem+json"]["schema"],
        serde_json::json!({ "$ref": "#/components/schemas/ProblemDetails" })
    );
    assert_eq!(
        responses["404"]["content"]["application/problem+json"]["examples"]
            .as_object()
            .unwrap()
            .len(),
        2
    );

    // 409: deduplicated ordered enum + required type + all 3 named examples preserved
    assert_eq!(
        responses["409"]["content"]["application/problem+json"]["schema"],
        serde_json::json!({
            "allOf": [
                { "$ref": "#/components/schemas/ProblemDetails" },
                {
                    "type": "object",
                    "properties": {
                        "type": {
                            "type": "string",
                            "enum": ["PAIRING_CONFLICT", "WRONG_ORGANIZATION"]
                        }
                    },
                    "required": ["type"]
                }
            ]
        })
    );
    let r409_examples = responses["409"]["content"]["application/problem+json"]["examples"]
        .as_object()
        .unwrap();
    assert_eq!(r409_examples.len(), 3);
    assert!(r409_examples.contains_key("AlreadyApproved"));
    assert!(r409_examples.contains_key("WrongOrganization"));
    assert!(r409_examples.contains_key("LockedByOtherOperation"));

    // 410: mixed typed + untyped -> enum present, `type` NOT required
    let r410_schema = &responses["410"]["content"]["application/problem+json"]["schema"];
    assert_eq!(
        r410_schema,
        &serde_json::json!({
            "allOf": [
                { "$ref": "#/components/schemas/ProblemDetails" },
                {
                    "type": "object",
                    "properties": {
                        "type": {
                            "type": "string",
                            "enum": ["PAIRING_EXPIRED", "PAIRING_ALREADY_CONSUMED"]
                        }
                    }
                }
            ]
        })
    );
    assert!(r410_schema["allOf"][1].get("required").is_none());
    assert_eq!(
        responses["410"]["content"]["application/problem+json"]["examples"]
            .as_object()
            .unwrap()
            .len(),
        3
    );

    // 423: mixed custom body + typed ProblemDetails variants -> oneOf with narrowed ProblemDetails
    assert_eq!(
        responses["423"]["content"]["application/problem+json"]["schema"],
        serde_json::json!({
            "oneOf": [
                { "$ref": "#/components/schemas/CustomConflictBody" },
                {
                    "allOf": [
                        { "$ref": "#/components/schemas/ProblemDetails" },
                        {
                            "type": "object",
                            "properties": {
                                "type": {
                                    "type": "string",
                                    "enum": ["MAINTENANCE_LOCK", "BILLING_LOCK"]
                                }
                            },
                            "required": ["type"]
                        }
                    ]
                }
            ]
        })
    );
    let r423_examples = responses["423"]["content"]["application/problem+json"]["examples"]
        .as_object()
        .unwrap();
    assert_eq!(r423_examples.len(), 2);
    assert!(r423_examples.contains_key("MaintenanceLock"));
    assert!(r423_examples.contains_key("BillingLock"));

    // components.schemas.ProblemDetails remains unchanged (`type` optional untyped string)
    let problem_details = &spec["components"]["schemas"]["ProblemDetails"];
    assert_eq!(problem_details["properties"]["type"]["type"], "string");
    assert!(problem_details["properties"]["type"].get("enum").is_none());
    assert_eq!(
        problem_details["required"],
        serde_json::json!(["title", "status", "detail"])
    );
}

#[tokio::test]
async fn documents_internal_error_variants_deduplicates_across_enums_and_collects_localization() {
    use laravel::errors::Status;
    use laravel_rust_openapi_doc::{OpenApiErrors, collect_translatable_strings};

    #[allow(dead_code)]
    #[derive(Debug, thiserror::Error, Status, OpenApiErrors)]
    enum FirstInternalError {
        #[error("Invalid pairing poll secret.")]
        #[status(401)]
        #[error_type("INVALID_POLL_SECRET")]
        InvalidPollSecret,

        #[error("{0}")]
        #[openapi(internal)]
        Internal(laravel::Error),
    }

    #[allow(dead_code)]
    #[derive(Debug, thiserror::Error, Status, OpenApiErrors)]
    #[status(400)]
    #[error_type("SECOND_CONTAINER_TYPE")]
    enum SecondInternalError {
        #[error("Invalid request state.")]
        BadState,

        #[error("{0}")]
        #[openapi(internal)]
        Internal(laravel::Error),
    }

    #[openapi(errors(FirstInternalError))]
    async fn single_internal_handler() -> laravel::Result<NoContent> {
        Ok(NoContent)
    }

    #[openapi(errors(FirstInternalError, SecondInternalError))]
    async fn combined_internal_handler() -> laravel::Result<NoContent> {
        Ok(NoContent)
    }

    // Verify runtime `OpenApiErrors::error_type` returns `None` for internal variants, even when
    // the container declares a default `#[error_type(...)]`.
    let first_internal = FirstInternalError::Internal(laravel::Error::msg("db connection refused"));
    assert_eq!(first_internal.error_type(), None);
    let second_internal = SecondInternalError::Internal(laravel::Error::msg("secret stack trace"));
    assert_eq!(second_internal.error_type(), None);
    assert_eq!(
        SecondInternalError::BadState.error_type(),
        Some("SECOND_CONTAINER_TYPE")
    );

    let app = Application::configure()
        .with_providers(|p| {
            p.add(LaravelRustOpenApiProvider);
        })
        .with_config(|config, _| {
            config
                .section_mut::<OpenApiConfig>()
                .title("Internal Errors API")
                .version("1.0.0");
        })
        .with_routing(|r, _| {
            r.api(|route| {
                route.openapi().group(|route| {
                    route.post("/internal/single", single_internal_handler);
                    route.post("/internal/combined", combined_internal_handler);
                });
            });
        })
        .with_openapi()
        .create();

    let typed_spec = openapi_spec(&app).await;
    let spec = typed_spec.to_value().unwrap();

    // Both single and combined routes should emit the exact same single deduplicated 500 response
    for path in ["/api/internal/single", "/api/internal/combined"] {
        let r500 = &spec["paths"][path]["post"]["responses"]["500"];
        assert_eq!(r500["description"], "Internal Server Error");
        let media = &r500["content"]["application/problem+json"];
        assert_eq!(
            media["schema"],
            serde_json::json!({ "$ref": "#/components/schemas/ProblemDetails" })
        );
        assert_eq!(
            media["example"],
            serde_json::json!({
                "title": "Internal Server Error",
                "status": 500,
                "detail": "Server Error"
            })
        );
        // Must NOT emit multiple named examples (`Internal` / `Internal_2`)
        assert!(media.get("examples").is_none());
    }

    // Ensure `{0}` never leaked anywhere into the generated spec
    let rendered_spec = serde_json::to_string(&spec).unwrap();
    assert!(!rendered_spec.contains("{0}"));

    // Verify `SecondInternalError`'s non-internal variant still used container-level 400 + error_type
    let r400 = &spec["paths"]["/api/internal/combined"]["post"]["responses"]["400"];
    assert_eq!(
        r400["content"]["application/problem+json"]["example"],
        serde_json::json!({
            "type": "SECOND_CONTAINER_TYPE",
            "title": "Bad Request",
            "status": 400,
            "detail": "Invalid request state."
        })
    );

    // Verify localization collects both "Internal Server Error" and "Server Error"
    let translatable = collect_translatable_strings(&typed_spec);
    assert!(
        translatable.contains("Internal Server Error"),
        "expected \"Internal Server Error\" in translatable strings: {translatable:?}"
    );
    assert!(
        translatable.contains("Server Error"),
        "expected \"Server Error\" in translatable strings: {translatable:?}"
    );
}
