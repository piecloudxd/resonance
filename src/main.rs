use askama::Template;
use axum::{
    extract::{Form, Path, Query, State},
    http::StatusCode,
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{collections::HashMap, env, net::SocketAddr, sync::{Arc, Mutex}, time::Instant};
use tower_http::{services::ServeDir, trace::TraceLayer};
use uuid::Uuid;

mod project;

#[derive(Clone)]
struct AppState {
    db: PgPool,
    http: reqwest::Client,
    curseforge_key: Option<String>,
    cache: Arc<Mutex<HashMap<String, (Instant, String)>>>,
    api: String,
}

#[derive(sqlx::FromRow, Clone)]
struct Modpack {
    id: Uuid,
    name: String,
    minecraft_version: String,
    loader: String,
    created_at: DateTime<Utc>,
    icon_symbol: String,
    icon_background: String,
    background_url: Option<String>,
    background_overlay: i32,
}

#[derive(sqlx::FromRow, Clone)]
struct PackProject {
    id: Uuid,
    project_id: String,
    title: String,
    source: String,
    slug: Option<String>,
    icon_url: Option<String>,
}

#[derive(sqlx::FromRow, Clone)]
struct PackRelease {
    id: Uuid,
    version: String,
    minecraft_version: String,
    loader: String,
    changelog: String,
    created_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow, Clone)]
struct ReleaseProject {
    project_id: String,
    title: String,
    source: String,
    slug: Option<String>,
    icon_url: Option<String>,
}

#[derive(Clone)]
struct PackReleaseView {
    id: Uuid,
    version: String,
    minecraft_version: String,
    loader: String,
    changelog: String,
    created_at: DateTime<Utc>,
    projects: Vec<ReleaseProject>,
}

#[derive(Template)]
#[template(path = "index.html")]
struct IndexTemplate {
    packs: Vec<Modpack>,
}

#[derive(Template)]
#[template(path = "library.html")]
struct LibraryTemplate {
    packs: Vec<Modpack>,
}

#[derive(Template)]
#[template(path = "pack.html")]
struct PackTemplate {
    pack: Modpack,
    projects: Vec<PackProject>,
    releases: Vec<PackReleaseView>,
    next_version: String,
}

#[derive(Deserialize)]
struct NewPack {
    name: String,
    minecraft_version: String,
    loader: String,
}

#[derive(Deserialize)]
struct AddProject {
    project_id: String,
    title: String,
    source: String,
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    icon_url: Option<String>,
}

#[derive(Deserialize)]
struct PublishRelease {
    version: String,
    minecraft_version: String,
    loader: String,
    changelog: String,
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    project_type: Option<String>,
    category: Option<String>,
    version: Option<String>,
    loader: Option<String>,
    client_side: Option<String>,
    server_side: Option<String>,
    sort: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
}

#[derive(Serialize)]
struct SearchResult {
    project_id: String,
    slug: Option<String>,
    title: String,
    description: String,
    icon_url: Option<String>,
    downloads: u64,
    project_type: String,
    source: String,
    #[serde(default)]
    versions: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    display_categories: Vec<String>,
    author: String,
    follows: u64,
    date_modified: Option<String>,
    banner_url: Option<String>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter("resonance=info,tower_http=info")
        .init();

    let database_url = env::var("DATABASE_URL")?;
    let db = PgPoolOptions::new().max_connections(10).connect(&database_url).await?;
    sqlx::raw_sql(include_str!("../migrations/0001_init.sql")).execute(&db).await?;
    sqlx::raw_sql(include_str!("../migrations/0002_releases.sql")).execute(&db).await?;
    sqlx::raw_sql(include_str!("../migrations/0003_project_meta.sql")).execute(&db).await?;
    sqlx::raw_sql(include_str!("../migrations/0004_release_project_meta.sql")).execute(&db).await?;
    sqlx::raw_sql(include_str!("../migrations/0005_pack_appearance.sql")).execute(&db).await?;

    let state = AppState {
        db,
        http: reqwest::Client::builder()
            .user_agent("Resonance/0.2 (mod discovery)")
            .build()?,
        curseforge_key: env::var("CURSEFORGE_API_KEY").ok().filter(|s| !s.trim().is_empty()),
        cache: Arc::new(Mutex::new(HashMap::new())),
        api: env::var("MODRINTH_API_BASE").unwrap_or_else(|_| project::API.to_string()),
    };

    let app = Router::new()
        .route("/", get(index))
        .route("/library", get(library))
        .route("/packs", post(create_pack))
        .route("/packs/:id", get(show_pack))
        .route("/packs/:id/appearance", post(update_pack_appearance))
        .route("/packs/:id/projects", post(add_project))
        .route("/packs/:id/projects/:project_id", post(remove_project))
        .route("/packs/:id/releases", post(publish_release))
        .route("/project/:slug", get(project::project_page))
        .route("/project/:slug/gallery", get(project::gallery_page))
        .route("/project/:slug/versions", get(project::versions_page))
        .route("/project/:slug/version/:version", get(project::version_page))
        .route("/project/:slug/add", post(project::add_from_project))
        .route("/api/packs", get(sidebar_packs))
        .route("/api/search/modrinth", get(search_modrinth))
        .route("/api/minecraft/versions", get(minecraft_versions))
        .route("/api/search/curseforge", get(search_curseforge))
        .route("/health", get(|| async { "ok" }))
        .nest_service("/static", ServeDir::new("static"))
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let host = env::var("HOST").unwrap_or_else(|_| "0.0.0.0".into());
    let port: u16 = env::var("PORT").unwrap_or_else(|_| "3000".into()).parse()?;
    let addr: SocketAddr = format!("{host}:{port}").parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("Resonance listening on {addr}");
    axum::serve(listener, app).await?;
    Ok(())
}

#[derive(Serialize)] struct SidebarPack { id: Uuid, name: String, minecraft_version: String, loader: String }
async fn sidebar_packs(State(s): State<AppState>) -> Result<Json<Vec<SidebarPack>>, AppError> {
let rows=sqlx::query_as::<_,Modpack>("SELECT id,name,minecraft_version,loader,created_at,icon_symbol,icon_background,background_url,background_overlay FROM modpacks ORDER BY created_at DESC").fetch_all(&s.db).await?;
Ok(Json(rows.into_iter().map(|p|SidebarPack{id:p.id,name:p.name,minecraft_version:p.minecraft_version,loader:p.loader}).collect()))
}

async fn index(State(s): State<AppState>) -> Result<Html<String>, AppError> {
    let packs = sqlx::query_as::<_, Modpack>(
        "SELECT id, name, minecraft_version, loader, created_at, icon_symbol, icon_background, background_url, background_overlay FROM modpacks ORDER BY created_at DESC"
    ).fetch_all(&s.db).await?;
    Ok(Html(IndexTemplate { packs }.render()?))
}

async fn library(State(s): State<AppState>) -> Result<Html<String>, AppError> {
    let packs = sqlx::query_as::<_, Modpack>(
        "SELECT id, name, minecraft_version, loader, created_at, icon_symbol, icon_background, background_url, background_overlay FROM modpacks ORDER BY created_at DESC"
    ).fetch_all(&s.db).await?;
    Ok(Html(LibraryTemplate { packs }.render()?))
}

async fn create_pack(State(s): State<AppState>, Form(f): Form<NewPack>) -> Result<Redirect, AppError> {
    let name = f.name.trim();
    if name.is_empty() || name.len() > 80 { return Err(AppError::BadRequest("Pack name must be 1–80 characters".into())); }
    let loader = match f.loader.as_str() {
        "fabric" | "forge" | "neoforge" | "quilt" => f.loader,
        _ => "fabric".into(),
    };
    let id = Uuid::new_v4();
    let minecraft_version = f.minecraft_version.trim();
    sqlx::query("INSERT INTO modpacks (id, name, minecraft_version, loader) VALUES ($1,$2,$3,$4)")
        .bind(id).bind(name).bind(minecraft_version).bind(&loader)
        .execute(&s.db).await?;
    sqlx::query("INSERT INTO pack_releases (id, modpack_id, version, minecraft_version, loader, changelog) VALUES ($1,$2,'1.0.0',$3,$4,'Initial release.')")
        .bind(Uuid::new_v4()).bind(id).bind(minecraft_version).bind(loader)
        .execute(&s.db).await?;
    Ok(Redirect::to(&format!("/packs/{id}")))
}

async fn show_pack(State(s): State<AppState>, Path(id): Path<Uuid>) -> Result<Html<String>, AppError> {
    let pack = sqlx::query_as::<_, Modpack>(
        "SELECT id, name, minecraft_version, loader, created_at, icon_symbol, icon_background, background_url, background_overlay FROM modpacks WHERE id=$1"
    ).bind(id).fetch_optional(&s.db).await?.ok_or(AppError::NotFound)?;
    let projects = sqlx::query_as::<_, PackProject>(
        "SELECT id, project_id, title, source, slug, icon_url FROM pack_projects WHERE modpack_id=$1 ORDER BY title"
    ).bind(id).fetch_all(&s.db).await?;
    let release_rows = sqlx::query_as::<_, PackRelease>(
        "SELECT id, version, minecraft_version, loader, changelog, created_at FROM pack_releases WHERE modpack_id=$1 ORDER BY created_at DESC"
    ).bind(id).fetch_all(&s.db).await?;
    let mut releases = Vec::with_capacity(release_rows.len());
    for release in release_rows {
        let release_projects = sqlx::query_as::<_, ReleaseProject>(
            "SELECT project_id, title, source, slug, icon_url FROM release_projects WHERE release_id=$1 ORDER BY title"
        ).bind(release.id).fetch_all(&s.db).await?;
        releases.push(PackReleaseView {
            id: release.id,
            version: release.version,
            minecraft_version: release.minecraft_version,
            loader: release.loader,
            changelog: release.changelog,
            created_at: release.created_at,
            projects: release_projects,
        });
    }
    let next_version = releases.first().and_then(|r| {
        let mut parts = r.version.split('.').map(str::parse::<u64>);
        let major = parts.next()?.ok()?;
        let minor = parts.next()?.ok()?;
        let patch = parts.next()?.ok()?;
        Some(format!("{major}.{minor}.{}", patch + 1))
    }).unwrap_or_else(|| "1.0.0".to_string());
    Ok(Html(PackTemplate { pack, projects, releases, next_version }.render()?))
}

#[derive(Deserialize)]
struct PackAppearance {
    icon_symbol: String,
    icon_background: String,
    background_url: String,
    background_overlay: i32,
}

async fn update_pack_appearance(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
    Form(f): Form<PackAppearance>,
) -> Result<Redirect, AppError> {
    const SYMBOLS: &[&str] = &["⬡", "✦", "⚒", "🌿", "🔥", "💎", "🌙", "⚙", "🧭", "🐉", "🌸", "🪄", "⛏", "🧪", "🌊", "☀"];
    const COLORS: &[&str] = &["#7c3aed", "#2563eb", "#0891b2", "#059669", "#65a30d", "#ca8a04", "#ea580c", "#dc2626", "#db2777", "#64748b", "#1f2937", "#f8fafc"];
    if !SYMBOLS.contains(&f.icon_symbol.as_str()) || !COLORS.contains(&f.icon_background.as_str()) {
        return Err(AppError::BadRequest("Choose one of the available icon symbols and backgrounds.".into()));
    }
    let background = f.background_url.trim();
    if background.len() > 2048 || (!background.is_empty() && (
        !background.starts_with("https://")
        || !background.chars().all(|c| c.is_ascii_alphanumeric() || ":/?#[]@!async fn add_project(State(s): State<AppState>, Path(id): Path<Uuid>, Form(f): Form<AddProject>) -> Result<Redirect, AppError> {'*+,;=%._~-".contains(c))
    )) {
        return Err(AppError::BadRequest("Background must be a valid HTTPS image URL.".into()));
    }
    let overlay = f.background_overlay.clamp(0, 90);
    let result = sqlx::query(
        "UPDATE modpacks SET icon_symbol=$2, icon_background=$3, background_url=$4, background_overlay=$5 WHERE id=$1"
    )
        .bind(id)
        .bind(f.icon_symbol)
        .bind(f.icon_background)
        .bind(if background.is_empty() { None::<String> } else { Some(background.to_string()) })
        .bind(overlay)
        .execute(&s.db).await?;
    if result.rows_affected() == 0 { return Err(AppError::NotFound); }
    Ok(Redirect::to(&format!("/packs/{id}")))
}

async fn add_project(State(s): State<AppState>, Path(id): Path<Uuid>, Form(f): Form<AddProject>) -> Result<Redirect, AppError> {
    let source = if f.source == "curseforge" { "curseforge" } else { "modrinth" };
    let project_id = f.project_id.trim();
    let title = f.title.trim();
    if project_id.is_empty() || title.is_empty() || project_id.len() > 160 || title.len() > 160 {
        return Err(AppError::BadRequest("Project ID and title are required.".into()));
    }
    let pack_exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM modpacks WHERE id=$1)")
        .bind(id).fetch_one(&s.db).await?;
    if !pack_exists { return Err(AppError::NotFound); }
    let slug = f.slug.filter(|v| project::valid_slug(v));
    let icon_url = project::safe_icon(f.icon_url);
    sqlx::query("INSERT INTO pack_projects (id, modpack_id, project_id, title, source, slug, icon_url) VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING")
        .bind(Uuid::new_v4()).bind(id).bind(project_id).bind(title).bind(source).bind(slug).bind(icon_url)
        .execute(&s.db).await?;
    Ok(Redirect::to(&format!("/packs/{id}")))
}

async fn publish_release(State(s): State<AppState>, Path(id): Path<Uuid>, Form(f): Form<PublishRelease>) -> Result<Redirect, AppError> {
    let version = f.version.trim();
    let minecraft_version = f.minecraft_version.trim();
    let changelog = f.changelog.trim();
    if version.len() > 32 || !version.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) || version.split('.').count() != 3 {
        return Err(AppError::BadRequest("Use a semantic pack version such as 1.1.0.".into()));
    }
    if minecraft_version.is_empty() || minecraft_version.len() > 32 || changelog.len() > 2000 {
        return Err(AppError::BadRequest("Check the Minecraft version and release notes.".into()));
    }
    let loader = match f.loader.as_str() { "fabric" | "forge" | "neoforge" | "quilt" => f.loader, _ => "fabric".into() };
    let mut tx = s.db.begin().await?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM modpacks WHERE id=$1)").bind(id).fetch_one(&mut *tx).await?;
    if !exists { return Err(AppError::NotFound); }
    let release_id = Uuid::new_v4();
    sqlx::query("INSERT INTO pack_releases (id, modpack_id, version, minecraft_version, loader, changelog) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(release_id).bind(id).bind(version).bind(minecraft_version).bind(&loader).bind(if changelog.is_empty() { "No release notes provided." } else { changelog }).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO release_projects (id, release_id, project_id, title, source, slug, icon_url) SELECT gen_random_uuid(), $1, project_id, title, source, slug, icon_url FROM pack_projects WHERE modpack_id=$2")
        .bind(release_id).bind(id).execute(&mut *tx).await?;
    sqlx::query("UPDATE modpacks SET minecraft_version=$2, loader=$3 WHERE id=$1").bind(id).bind(minecraft_version).bind(loader).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/packs/{id}")))
}

async fn remove_project(State(s): State<AppState>, Path((id, project_row_id)): Path<(Uuid, Uuid)>) -> Result<Redirect, AppError> {
    sqlx::query("DELETE FROM pack_projects WHERE id=$1 AND modpack_id=$2")
        .bind(project_row_id).bind(id).execute(&s.db).await?;
    Ok(Redirect::to(&format!("/packs/{id}")))
}

#[derive(Deserialize)]
struct MinecraftVersionQuery { include_beta: Option<bool> }

#[derive(Deserialize, Serialize, Clone)]
struct MinecraftVersion {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "releaseTime", default)]
    release_time: String,
}

#[derive(Deserialize)]
struct MinecraftManifest {
    versions: Vec<MinecraftVersion>,
}

async fn minecraft_versions(
    State(s): State<AppState>,
    Query(q): Query<MinecraftVersionQuery>,
) -> Result<Json<Vec<MinecraftVersion>>, AppError> {
    // Prism Launcher refreshes this same Mojang v2 manifest for its Minecraft metadata.
    const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
    let body = s.http.get(MANIFEST_URL)
        .send().await?
        .error_for_status()?
        .text().await?;
    let manifest: MinecraftManifest = serde_json::from_str(&body)
        .map_err(|e| AppError::Upstream(e.to_string()))?;
    let include_beta = q.include_beta.unwrap_or(false);
    let versions = manifest.versions.into_iter()
        .filter(|v| include_beta || v.kind == "release")
        .collect();
    Ok(Json(versions))
}

#[derive(Deserialize)]
struct ModrinthHit {
    project_id: String,
    slug: Option<String>,
    title: String,
    description: String,
    icon_url: Option<String>,
    #[serde(default)]
    downloads: u64,
    #[serde(default = "default_project_type")]
    project_type: String,
    #[serde(default)]
    versions: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    display_categories: Vec<String>,
    #[serde(default)]
    author: String,
    #[serde(default)]
    follows: u64,
    #[serde(default)]
    date_modified: Option<String>,
    #[serde(default)]
    banner_url: Option<String>,
}
fn default_project_type() -> String { "mod".to_string() }

#[derive(Deserialize)]
struct ModrinthResponse { hits: Vec<ModrinthHit>, total_hits: u64 }

async fn search_modrinth(State(s): State<AppState>, Query(q): Query<SearchQuery>) -> Result<([(&'static str, String); 1], Json<Vec<SearchResult>>), AppError> {
    let query = q.q.trim();
    let project_type = q.project_type.as_deref().filter(|v| ["mod","modpack","resourcepack","datapack","shader"].contains(v)).unwrap_or("mod");
    let sort = q.sort.as_deref().filter(|v| ["downloads","follows","updated","newest","relevance"].contains(v)).unwrap_or("relevance");
    let mut facet_groups: Vec<Vec<String>> = vec![vec![format!("project_type:{project_type}")]];
    if let Some(category) = q.category.as_deref().filter(|v| ["adventure","decoration","economy","equipment","food","magic","management","minigame","mobs","optimization","social","storage","technology","transportation","utility","worldgen"].contains(v)) {
        facet_groups.push(vec![format!("categories:{category}")]);
    }
    if let Some(version) = q.version.as_deref().filter(|v| !v.is_empty() && v.len() <= 16 && v.chars().all(|c| c.is_ascii_digit() || c == '.')) {
        facet_groups.push(vec![format!("versions:{version}")]);
    }
    if let Some(loaders) = q.loader.as_deref() {
        let loader_facets: Vec<String> = loaders.split(',').map(str::trim).filter(|v| ["fabric","forge","neoforge","quilt","liteloader"].contains(v)).map(|v| format!("categories:{v}")).collect();
        if !loader_facets.is_empty() { facet_groups.push(loader_facets); }
    }
    for (value, facet_name) in [(q.client_side.as_deref(), "client_side"), (q.server_side.as_deref(), "server_side")] {
        if let Some(value) = value.filter(|value| *value == "required") {
            facet_groups.push(vec![format!("{facet_name}:{value}")]);
        }
    }
    let facets = serde_json::to_string(&facet_groups).map_err(|e| AppError::BadRequest(e.to_string()))?;
    let offset = q.offset.unwrap_or(0).min(10000).to_string();
    let limit = q.limit.unwrap_or(25).clamp(1, 100).to_string();
    let mut request = s.http.get("https://api.modrinth.com/v2/search")
        .query(&[("limit", limit.as_str()), ("offset", offset.as_str()), ("index", sort)])
        .query(&[("facets", facets.as_str())]);
    if !query.is_empty() { request = request.query(&[("query", query)]); }
    let response = request
        .send().await?.error_for_status()?.json::<ModrinthResponse>().await?;
    Ok(([("x-total-hits", response.total_hits.to_string())], Json(response.hits.into_iter().map(|h| SearchResult {
        project_id: h.project_id,
        slug: h.slug,
        title: h.title,
        description: h.description,
        icon_url: h.icon_url,
        downloads: h.downloads,
        project_type: h.project_type,
        source: "modrinth".into(),
        versions: h.versions,
        loaders: h.loaders,
        categories: h.categories,
        display_categories: h.display_categories,
        author: h.author,
        follows: h.follows,
        date_modified: h.date_modified,
        banner_url: h.banner_url,
    }).collect())))
}

async fn search_curseforge(State(s): State<AppState>, Query(_q): Query<SearchQuery>) -> Result<Response, AppError> {
    if s.curseforge_key.is_none() {
        return Ok((StatusCode::SERVICE_UNAVAILABLE, "CurseForge search needs CURSEFORGE_API_KEY configured securely in the deployment environment.").into_response());
    }
    Ok((StatusCode::NOT_IMPLEMENTED, "CurseForge API adapter is not implemented yet.").into_response())
}

enum AppError { Db(sqlx::Error), Http(reqwest::Error), Template(askama::Error), Upstream(String), NotFound, BadRequest(String) }
impl From<sqlx::Error> for AppError { fn from(e: sqlx::Error) -> Self { Self::Db(e) } }
impl From<reqwest::Error> for AppError { fn from(e: reqwest::Error) -> Self { Self::Http(e) } }
impl From<askama::Error> for AppError { fn from(e: askama::Error) -> Self { Self::Template(e) } }
impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, msg) = match self {
            Self::Db(e) => { tracing::error!("database error: {e}"); (StatusCode::INTERNAL_SERVER_ERROR, "Database error".to_string()) },
            Self::Http(e) => { tracing::error!("upstream error: {e}"); (StatusCode::BAD_GATEWAY, "Mod source request failed".to_string()) },
            Self::Template(e) => { tracing::error!("template error: {e}"); (StatusCode::INTERNAL_SERVER_ERROR, "Page rendering error".to_string()) },
            Self::Upstream(e) => { tracing::error!("unexpected upstream data: {e}"); (StatusCode::BAD_GATEWAY, "Mod source returned unexpected data".to_string()) },
            Self::NotFound => (StatusCode::NOT_FOUND, "Not found".into()),
            Self::BadRequest(m) => (StatusCode::BAD_REQUEST, m),
        };
        (status, msg).into_response()
    }
}
