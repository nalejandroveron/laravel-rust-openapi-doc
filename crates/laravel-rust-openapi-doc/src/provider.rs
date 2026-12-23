//! `LaravelRustOpenApiProvider`, `OpenApiDocument`, `ApplicationExt`, and the `openapi:generate`
//! console command.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

use laravel::Application;
use laravel::config::{Config, Env};
use laravel::console::{Console, clap};
use laravel::container::{Container, Registrar};
use laravel::foundation::{ApplicationBuilder, ServiceProvider, StartupError};
use laravel::routing::RouteTable;
use sha2::{Digest, Sha256};

use crate::builder::{build_openapi_spec, build_openapi_spec_raw};
use crate::config::{DocsUi, OpenApiConfig, ScalarConfig};
use crate::docs;
use crate::localization::{
    current_locale, discover_supported_locales, has_laravel_context, localize_spec,
    normalize_locale, publish_openapi_translations, validate_locale_code,
};
use crate::routing::{OpenApiCollector, set_active_collector};
use crate::spec::OpenApiSpec;

/// Service provider that registers [`OpenApiConfig`], the [`OpenApiDocument`] service, the
/// `openapi:generate` CLI command, and optional runtime `/openapi.json` + docs UI routes.
///
/// Register it in `src/app.rs`:
/// ```no_run
/// use laravel::Application;
/// use laravel::foundation::ApplicationBuilder;
/// use laravel_rust_openapi_doc::{LaravelRustOpenApiProvider, OpenApiConfig};
///
/// pub fn configure() -> ApplicationBuilder {
///     Application::configure()
///         .with_providers(|providers| {
///             providers.add(LaravelRustOpenApiProvider);
///         })
///         .with_config(|config, _| {
///             config
///                 .section_mut::<OpenApiConfig>()
///                 .title("My API")
///                 .version("1.0.0")
///                 .scalar("/docs");
///         })
/// }
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct LaravelRustOpenApiProvider;

/// Per-application handle stored in [`Config`] so [`ApplicationExt::with_openapi`] can hydrate
/// [`OpenApiDocument`] synchronously without needing a Tokio runtime.
#[derive(Default)]
struct OpenApiHandle {
    document: OnceLock<OpenApiDocument>,
    wired: AtomicBool,
}

impl ServiceProvider for LaravelRustOpenApiProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.set(OpenApiConfig::from_env(env));
        config.set(OpenApiHandle::default());
    }

    fn register(&self, app: &mut Registrar) {
        let mut openapi_config = app
            .config()
            .get::<OpenApiConfig>()
            .cloned()
            .unwrap_or_default();
        if openapi_config.supported_locales.is_empty() {
            openapi_config.discovered_locales = discover_supported_locales(&app.config().app);
        }
        let collector = Arc::new(OpenApiCollector::with_guard_inspectors(
            openapi_config.guard_inspectors.clone(),
        ));

        let document = OpenApiDocument::new(openapi_config.clone(), Arc::clone(&collector));
        if let Some(handle) = app.config().get::<OpenApiHandle>() {
            let _ = handle.document.set(document.clone());
        }
        app.instance(document);
        app.instance(Arc::clone(&collector));

        // Runs first inside `routing.collect()` on the same thread before user route files so all
        // `route.openapi().group(...)` registrations record into this application's collector.
        let hook_collector = Arc::clone(&collector);
        app.routing().routes(move |_| {
            set_active_collector(Arc::clone(&hook_collector));
        });

        app.commands().add::<OpenApiGenerateCommand>();
        app.commands().add::<OpenApiLangPublishCommand>();

        if openapi_config.serve_schema || openapi_config.docs_ui != DocsUi::None {
            let schema_path = openapi_config.schema_path.clone();
            let docs_path = openapi_config.docs_path.clone();
            let docs_ui = openapi_config.docs_ui;
            let protect = openapi_config.protect_docs;
            app.routing().routes(move |route| {
                let schema_route = route.get(&schema_path, docs::serve_schema);
                if let Some(configure) = protect {
                    configure(schema_route);
                }
                if docs_ui != DocsUi::None {
                    let docs_route = route.get(&docs_path, docs::serve_docs_ui);
                    if let Some(configure) = protect {
                        configure(docs_route);
                    }
                }
            });
        }
    }

    fn boot(
        &self,
        app: &Container,
    ) -> impl std::future::Future<Output = laravel::Result<()>> + Send {
        let args: Vec<OsString> = std::env::args_os().skip(1).collect();
        std::future::ready(validate_openapi_wired(app.config(), &args))
    }
}

struct Snapshot {
    spec: OpenApiSpec,
    json: String,
    etag: String,
}

impl Snapshot {
    fn from_spec(spec: OpenApiSpec) -> Self {
        let json = spec
            .to_json_pretty()
            .expect("OpenApiSpec serialization should not fail");
        let mut etag = String::with_capacity(66);
        etag.push('"');
        for byte in Sha256::digest(json.as_bytes()) {
            let _ = write!(&mut etag, "{byte:02x}");
        }
        etag.push('"');
        Self { spec, json, etag }
    }
}

/// Injectable OpenAPI 3.1.0 document bound by [`LaravelRustOpenApiProvider`].
#[derive(Clone)]
pub struct OpenApiDocument {
    config: OpenApiConfig,
    collector: Arc<OpenApiCollector>,
    snapshot: Arc<OnceLock<Snapshot>>,
    localized_snapshots: Arc<RwLock<HashMap<String, Arc<Snapshot>>>>,
}

impl OpenApiDocument {
    pub(crate) fn new(config: OpenApiConfig, collector: Arc<OpenApiCollector>) -> Self {
        Self {
            config,
            collector,
            snapshot: Arc::new(OnceLock::new()),
            localized_snapshots: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Hydrate the cached document using Laravel's compiled [`RouteTable`].
    ///
    /// Called automatically by [`ApplicationExt::with_openapi`].
    pub fn hydrate_with_routes(&self, routes: &RouteTable) {
        let spec = build_openapi_spec_raw(&self.config, &self.collector, Some(routes));
        let _ = self.snapshot.set(Snapshot::from_spec(spec));
    }

    /// Build a fresh [`OpenApiSpec`] reconciled against `routes`.
    ///
    /// When [`OpenApiConfig::localize`] is `true` and called inside an active Laravel context, the
    /// returned spec is translated into the active `laravel::lang::locale()`.
    pub fn build_with_routes(&self, routes: &RouteTable) -> OpenApiSpec {
        build_openapi_spec(&self.config, &self.collector, Some(routes))
    }

    /// Build a fresh untranslated (canonical English) [`OpenApiSpec`] reconciled against `routes`.
    pub fn build_unlocalized_with_routes(&self, routes: &RouteTable) -> OpenApiSpec {
        build_openapi_spec_raw(&self.config, &self.collector, Some(routes))
    }

    /// Whether `laravel::lang` localization is enabled for this OpenAPI document.
    pub fn is_localized(&self) -> bool {
        self.config.localize
    }

    /// Access the cached base [`OpenApiSpec`].
    pub fn spec(&self) -> &OpenApiSpec {
        &self.snapshot().spec
    }

    /// Pretty-printed OpenAPI 3.1.0 JSON string for the base spec.
    pub fn json_string(&self) -> String {
        self.snapshot().json.clone()
    }

    /// Strong SHA-256 `ETag` for the serialized base OpenAPI document.
    pub fn etag(&self) -> &str {
        &self.snapshot().etag
    }

    /// Return a cached [`OpenApiSpec`] localized for `locale` (must be called inside an active
    /// Laravel context to load translations from `lang/<locale>.json`).
    pub fn spec_for_locale(&self, locale: &str) -> OpenApiSpec {
        self.localized_snapshot(locale).spec.clone()
    }

    /// Pretty-printed OpenAPI 3.1.0 JSON string localized for `locale`.
    pub fn json_string_for_locale(&self, locale: &str) -> String {
        self.localized_snapshot(locale).json.clone()
    }

    /// Strong SHA-256 `ETag` for the OpenAPI document localized for `locale`.
    pub fn etag_for_locale(&self, locale: &str) -> String {
        self.localized_snapshot(locale).etag.clone()
    }

    pub(crate) fn json_and_etag_for_locale(&self, locale: &str) -> (String, String) {
        let snap = self.localized_snapshot(locale);
        (snap.json.clone(), snap.etag.clone())
    }

    /// Configured API title.
    pub fn title(&self) -> &str {
        &self.config.title
    }

    /// Configured schema endpoint path.
    pub fn schema_path(&self) -> &str {
        &self.config.schema_path
    }

    /// Configured interactive docs UI.
    pub fn docs_ui(&self) -> DocsUi {
        self.config.docs_ui
    }

    /// Configured Scalar API Reference options.
    pub fn scalar_config(&self) -> &ScalarConfig {
        &self.config.scalar_config
    }

    fn snapshot(&self) -> &Snapshot {
        self.snapshot.get_or_init(|| {
            let spec = build_openapi_spec_raw(&self.config, &self.collector, None);
            Snapshot::from_spec(spec)
        })
    }

    fn localized_snapshot(&self, locale: &str) -> Arc<Snapshot> {
        let key = normalize_locale(locale);
        if let Ok(guard) = self.localized_snapshots.read()
            && let Some(existing) = guard.get(&key)
        {
            return Arc::clone(existing);
        }

        let mut spec = self.snapshot().spec.clone();
        if has_laravel_context() {
            let previous = current_locale();
            laravel::lang::set_locale(locale);
            localize_spec(&mut spec);
            if let Some(prev) = previous {
                laravel::lang::set_locale(prev);
            }
        }
        let built = Arc::new(Snapshot::from_spec(spec));

        if let Ok(mut guard) = self.localized_snapshots.write() {
            return Arc::clone(guard.entry(key).or_insert_with(|| Arc::clone(&built)));
        }
        built
    }
}

async fn resolve_openapi_document(app: &Application) -> OpenApiDocument {
    if let Some(handle) = app.config().get::<OpenApiHandle>()
        && let Some(doc) = handle.document.get()
    {
        return doc.clone();
    }
    (*app.resolve::<OpenApiDocument>().await).clone()
}

/// Build the full [`OpenApiSpec`] for a running [`Application`], reconciled against `app.routes()`.
///
/// When [`OpenApiConfig::localize`] is `true`, the returned specification is translated into the
/// active `laravel::lang::locale()` (or `APP_LOCALE` when called outside a request/command scope).
///
/// Ideal for feature tests, contract assertions, and custom export tools.
pub async fn openapi_spec(app: &Application) -> OpenApiSpec {
    let doc = resolve_openapi_document(app).await;
    if !doc.is_localized() || has_laravel_context() {
        return doc.build_with_routes(app.routes());
    }
    let routes = app.routes();
    app.scope(async || doc.build_with_routes(routes)).await
}

/// Build the full [`OpenApiSpec`] for a running [`Application`] translated into an explicit
/// `locale` (such as `"es"` or `"pt_BR"`), regardless of [`OpenApiConfig::localize`].
pub async fn openapi_spec_for_locale(app: &Application, locale: &str) -> OpenApiSpec {
    let doc = resolve_openapi_document(app).await;
    let routes = app.routes();
    let locale = locale.to_owned();
    app.scope(async || {
        laravel::lang::set_locale(&locale);
        let mut spec = doc.build_unlocalized_with_routes(routes);
        localize_spec(&mut spec);
        spec
    })
    .await
}

/// Build the untranslated (canonical English) [`OpenApiSpec`] for a running [`Application`],
/// useful for inspecting or exporting raw translation keys.
pub async fn openapi_spec_unlocalized(app: &Application) -> OpenApiSpec {
    let doc = resolve_openapi_document(app).await;
    doc.build_unlocalized_with_routes(app.routes())
}

/// An [`ApplicationBuilder`] configured to hydrate [`OpenApiDocument`] with Laravel's compiled
/// [`RouteTable`] upon startup, ensuring live `/openapi.json` and `/docs` endpoints reflect outer
/// route prefixes, domains, and middleware.
pub struct OpenApiApplication {
    builder: ApplicationBuilder,
}

impl OpenApiApplication {
    /// Build the application, hydrate OpenAPI routes, and run the console command or server.
    #[must_use = "return the exit code from `main`"]
    pub fn run(self) -> ExitCode {
        match self.try_create() {
            Ok(app) => app.run(),
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        }
    }

    /// Build the application, panicking if startup fails, and hydrate OpenAPI routes.
    #[track_caller]
    pub fn create(self) -> Application {
        self.builder.create().with_openapi()
    }

    /// Build the application or return a [`StartupError`], hydrating OpenAPI routes on success.
    pub fn try_create(self) -> Result<Application, StartupError> {
        self.builder.try_create().map(ApplicationExt::with_openapi)
    }
}

/// Extension methods on [`ApplicationBuilder`] and [`Application`] for hydrating live OpenAPI
/// docs with Laravel's compiled [`RouteTable`].
pub trait ApplicationExt: Sized {
    /// Return type of [`with_openapi`](Self::with_openapi).
    type Output;

    /// Hydrate [`OpenApiDocument`] with [`Application::routes()`] so live `/openapi.json` and
    /// `/docs` endpoints include outer `.prefix(...)`, `.domain(...)`, and `.middleware(...)`.
    fn with_openapi(self) -> Self::Output;
}

impl ApplicationExt for ApplicationBuilder {
    type Output = OpenApiApplication;

    fn with_openapi(self) -> OpenApiApplication {
        OpenApiApplication { builder: self }
    }
}

impl ApplicationExt for Application {
    type Output = Self;

    fn with_openapi(self) -> Self {
        if let Some(handle) = self.config().get::<OpenApiHandle>() {
            handle.wired.store(true, Ordering::Release);
            if let Some(doc) = handle.document.get() {
                doc.hydrate_with_routes(self.routes());
            }
        }
        self
    }
}

/// Validate that [`ApplicationExt::with_openapi`] was called when booting a `serve` process.
///
/// Skipped in `APP_ENV=testing`, for non-`serve` console commands (e.g. `openapi:generate`,
/// `migrate`, `route:list`), and when [`OpenApiConfig::require_wired`] is `false`.
pub fn validate_openapi_wired<I, S>(config: &Config, args: I) -> laravel::Result<()>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let Some(openapi_config) = config.get::<OpenApiConfig>() else {
        return Ok(());
    };
    if !openapi_config.require_wired
        || config.app.env.as_str() == "testing"
        || !is_serve_invocation(args)
    {
        return Ok(());
    }

    let wired = config
        .get::<OpenApiHandle>()
        .is_some_and(|handle| handle.wired.load(Ordering::Acquire));

    if wired {
        return Ok(());
    }

    Err(laravel::Error::msg(
        "laravel-rust-openapi-doc: `LaravelRustOpenApiProvider` is registered, but `with_openapi()` was not called. \
         Update `src/main.rs` to call `app::configure().with_openapi().run()` (importing `laravel_rust_openapi_doc::ApplicationExt`).",
    ))
}

/// Returns `true` if `args` (excluding `argv[0]`) represents a `serve` invocation (either explicit
/// `serve` or no subcommand, matching `laravel-rust`'s default-to-serve behavior), and `false` for
/// explicit subcommands (`openapi:generate`, `migrate`, `route:list`, etc.), `--help`/`--version`,
/// or `cargo test` runner flags.
pub fn is_serve_invocation<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let Some(s) = arg.as_ref().to_str() else {
            return false;
        };
        if matches!(
            s,
            "-h" | "--help"
                | "-V"
                | "--version"
                | "--list"
                | "--nocapture"
                | "--show-output"
                | "--exact"
                | "--ignored"
                | "--include-ignored"
                | "--test-threads"
                | "--"
        ) || s.starts_with("--test-threads=")
            || s.starts_with("--format=")
        {
            return false;
        }
        if matches!(s, "--host" | "--port" | "--env") {
            let _ = iter.next();
            continue;
        }
        if s.starts_with('-') {
            continue;
        }
        return s == "serve";
    }
    true
}

/// Generate the OpenAPI 3.1.0 JSON specification file (`laravel openapi:generate`).
#[derive(Debug, clap::Parser)]
#[command(
    name = "openapi:generate",
    about = "Generate an OpenAPI 3.1.0 JSON specification from documented routes"
)]
pub struct OpenApiGenerateCommand {
    /// Override the configured output file path.
    #[arg(short, long, value_name = "PATH")]
    pub output: Option<PathBuf>,

    /// Verify that the file on disk matches generated output without writing (exits 1 on diff).
    #[arg(long)]
    pub check: bool,

    /// Translate the generated OpenAPI specification into this locale (e.g. `es` or `pt_BR`).
    #[arg(long, value_name = "LOCALE")]
    pub locale: Option<String>,
}

/// Add all translatable OpenAPI strings to a `lang/<locale>.json` file
/// (`laravel openapi:lang-publish <locale>`).
#[derive(Debug, clap::Parser)]
#[command(
    name = "openapi:lang-publish",
    about = "Add translatable OpenAPI strings and error titles to a language file in `lang/`"
)]
pub struct OpenApiLangPublishCommand {
    /// The language to translate into, such as `es` or `pt_BR`.
    #[arg(value_parser = validate_locale_code)]
    pub locale: String,
}

/// Outcome of syncing a generated OpenAPI document against disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteOutcome {
    /// The file was created or updated on disk.
    Written(PathBuf),
    /// The file on disk already matched byte-for-byte.
    Unchanged(PathBuf),
    /// In `--check` mode, the file on disk was missing or differed.
    OutOfDate(PathBuf),
}

/// Write or check `spec` at `path`.
pub fn sync_openapi_file(
    path: &Path,
    spec: &OpenApiSpec,
    check: bool,
) -> laravel::Result<WriteOutcome> {
    let mut expected = spec
        .to_json_pretty()
        .map_err(|err| laravel::Error::msg(format!("failed to serialize OpenAPI spec: {err}")))?;
    expected.push('\n');

    let existing = match fs::read_to_string(path) {
        Ok(content) => Some(content),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            return Err(laravel::Error::msg(format!(
                "failed to read `{}`: {err}",
                path.display()
            )));
        }
    };

    if existing.as_deref() == Some(expected.as_str()) {
        return Ok(WriteOutcome::Unchanged(path.to_path_buf()));
    }

    if check {
        return Ok(WriteOutcome::OutOfDate(path.to_path_buf()));
    }

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| {
            laravel::Error::msg(format!(
                "failed to create directory `{}`: {err}",
                parent.display()
            ))
        })?;
    }

    fs::write(path, expected).map_err(|err| {
        laravel::Error::msg(format!("failed to write `{}`: {err}", path.display()))
    })?;

    Ok(WriteOutcome::Written(path.to_path_buf()))
}

#[laravel::console::command]
impl OpenApiGenerateCommand {
    async fn handle(self, app: &Application, console: &mut Console) -> laravel::Result<u8> {
        let app_config = app.config();
        let openapi_config = app_config.section::<OpenApiConfig>();
        let output_path = resolve_output_path(app_config, self.output, &openapi_config.output_path);
        let spec = if let Some(locale) = self.locale.as_deref() {
            openapi_spec_for_locale(app, locale).await
        } else {
            openapi_spec(app).await
        };

        match sync_openapi_file(&output_path, &spec, self.check)? {
            WriteOutcome::Written(path) => {
                console.info(format!(
                    "Generated OpenAPI 3.1.0 spec at {}",
                    path.display()
                ));
                Ok(0)
            }
            WriteOutcome::Unchanged(path) => {
                console.info(format!("OpenAPI spec is up to date at {}", path.display()));
                Ok(0)
            }
            WriteOutcome::OutOfDate(path) => {
                console.error(format!(
                    "OpenAPI spec is out of date at {} (run `laravel openapi:generate`)",
                    path.display()
                ));
                Ok(1)
            }
        }
    }
}

#[laravel::console::command]
impl OpenApiLangPublishCommand {
    async fn handle(self, app: &Application, console: &mut Console) -> laravel::Result<u8> {
        let lang_dir = app.config().app.base_path.join("lang");
        let spec = openapi_spec_unlocalized(app).await;
        let outcome =
            publish_openapi_translations(&lang_dir, &self.locale, &spec, &["API Reference"])?;
        let display = outcome.path.display();

        match outcome.added {
            0 => console.info(format!("No OpenAPI messages to add to `{display}`.")),
            1 => console.info(format!("1 OpenAPI message added to `{display}`.")),
            added => console.info(format!("{added} OpenAPI messages added to `{display}`.")),
        }

        Ok(0)
    }
}

fn resolve_output_path(
    config: &Config,
    override_path: Option<PathBuf>,
    configured: &Path,
) -> PathBuf {
    let target = override_path.unwrap_or_else(|| configured.to_path_buf());
    if target.is_absolute()
        || config.app.base_path == Path::new(".")
        || config.app.base_path.as_os_str().is_empty()
    {
        target
    } else {
        config.app.base_path.join(target)
    }
}
