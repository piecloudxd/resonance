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
use std::{env, net::SocketAddr};
use tower_http::{services::ServeDir, trace::TraceLayer};
use uuid::Uuid;

#[derive(Clone)]
struct AppState {
    db: PgPool,
    http: reqwest::Client,
    curseforge_key: Option<String>,
}

#[derive(sqlx::FromRow, Clone)]
struct Modpack {
    id: Uuid,
    name: String,
    minecraft_version: String,
    loader: String,
    created_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow, Clone)]
struct PackProject {
    id: Uuid,
    project_id: String,
    title: String,
    source: String,
}

#[derive(Template)]
#[template(path = "index.html")]
struct IndexTemplate {
    packs: Vec<Modpack>,
}

#[derive(Template)]
#[template(path = "pack.html")]
struct PackTemplate {
    pack: Modpack,
    projects: Vec<PackProject>,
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
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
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

    let state = AppState {
        db,
        http: reqwest::Client::builder()
            .user_agent("Resonance/0.2 (mod discovery)")
            .build()?,
        curseforge_key: env::var("CURSEFORGE_API_KEY").ok().filter(|s| !s.trim().is_empty()),
    };

    let app = Router::new()
        .route("/", get(index))
        .route("/packs", post(create_pack))
        .route("/packs/:id", get(show_pack))
        .route("/packs/:id/projects", post(add_project))
        .route("/packs/:id/projects/:project_id", post(remove_project))
        .route("/api/search/modrinth", get(search_modrinth))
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

async fn index(State(s): State<AppState>) -> Result<Html<String>, AppError> {
    let packs = sqlx::query_as::<_, Modpack>(
        "SELECT id, name, minecraft_version, loader, created_at FROM modpacks ORDER BY created_at DESC"
    ).fetch_all(&s.db).await?;
    Ok(Html(IndexTemplate { packs }.render()?))
}

async fn create_pack(State(s): State<AppState>, Form(f): Form<NewPack>) -> Result<Redirect, AppError> {
    let name = f.name.trim();
    if name.is_empty() || name.len() > 80 { return Err(AppError::BadRequest("Pack name must be 1–80 characters".into())); }
    let loader = match f.loader.as_str() {
        "fabric" | "forge" | "neoforge" | "quilt" => f.loader,
        _ => "fabric".into(),
    };
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO modpacks (id, name, minecraft_version, loader) VALUES ($1,$2,$3,$4)")
        .bind(id).bind(name).bind(f.minecraft_version.trim()).bind(loader)
        .execute(&s.db).await?;
    Ok(Redirect::to(&format!("/packs/{id}")))
}

async fn show_pack(State(s): State<AppState>, Path(id): Path<Uuid>) -> Result<Html<String>, AppError> {
    let pack = sqlx::query_as::<_, Modpack>(
        "SELECT id, name, minecraft_version, loader, created_at FROM modpacks WHERE id=$1"
    ).bind(id).fetch_optional(&s.db).await?.ok_or(AppError::NotFound)?;
    let projects = sqlx::query_as::<_, PackProject>(
        "SELECT id, project_id, title, source FROM pack_projects WHERE modpack_id=$1 ORDER BY title"
    ).bind(id).fetch_all(&s.db).await?;
    Ok(Html(PackTemplate { pack, projects }.render()?))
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
    sqlx::query("INSERT INTO pack_projects (id, modpack_id, project_id, title, source) VALUES ($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING")
        .bind(Uuid::new_v4()).bind(id).bind(project_id).bind(title).bind(source)
        .execute(&s.db).await?;
    Ok(Redirect::to(&format!("/packs/{id}")))
}

async fn remove_project(State(s): State<AppState>, Path((id, project_row_id)): Path<(Uuid, Uuid)>) -> Result<Redirect, AppError> {
    sqlx::query("DELETE FROM pack_projects WHERE id=$1 AND modpack_id=$2")
        .bind(project_row_id).bind(id).execute(&s.db).await?;
    Ok(Redirect::to(&format!("/packs/{id}")))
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
}
fn default_project_type() -> String { "mod".to_string() }

#[derive(Deserialize)]
struct ModrinthResponse { hits: Vec<ModrinthHit> }

async fn search_modrinth(State(s): State<AppState>, Query(q): Query<SearchQuery>) -> Result<Json<Vec<SearchResult>>, AppError> {
    let query = q.q.trim();
    if query.is_empty() { return Ok(Json(vec![])); }
    let response = s.http.get("https://api.modrinth.com/v2/search")
        .query(&[("query", query), ("limit", "12"), ("index", "downloads")])
        .send().await?.error_for_status()?.json::<ModrinthResponse>().await?;
    Ok(Json(response.hits.into_iter().map(|h| SearchResult {
        project_id: h.project_id,
        slug: h.slug,
        title: h.title,
        description: h.description,
        icon_url: h.icon_url,
        downloads: h.downloads,
        project_type: h.project_type,
        source: "modrinth".into(),
    }).collect()))
}

async fn search_curseforge(State(s): State<AppState>, Query(_q): Query<SearchQuery>) -> Result<Response, AppError> {
    if s.curseforge_key.is_none() {
        return Ok((StatusCode::SERVICE_UNAVAILABLE, "CurseForge search needs CURSEFORGE_API_KEY configured securely in the deployment environment.").into_response());
    }
    Ok((StatusCode::NOT_IMPLEMENTED, "CurseForge API adapter is not implemented yet.").into_response())
}

enum AppError { Db(sqlx::Error), Http(reqwest::Error), Template(askama::Error), NotFound, BadRequest(String) }
impl From<sqlx::Error> for AppError { fn from(e: sqlx::Error) -> Self { Self::Db(e) } }
impl From<reqwest::Error> for AppError { fn from(e: reqwest::Error) -> Self { Self::Http(e) } }
impl From<askama::Error> for AppError { fn from(e: askama::Error) -> Self { Self::Template(e) } }
impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, msg) = match self {
            Self::Db(e) => { tracing::error!("database error: {e}"); (StatusCode::INTERNAL_SERVER_ERROR, "Database error".to_string()) },
            Self::Http(e) => { tracing::error!("upstream error: {e}"); (StatusCode::BAD_GATEWAY, "Mod source request failed".to_string()) },
            Self::Template(e) => { tracing::error!("template error: {e}"); (StatusCode::INTERNAL_SERVER_ERROR, "Page rendering error".to_string()) },
            Self::NotFound => (StatusCode::NOT_FOUND, "Not found".into()),
            Self::BadRequest(m) => (StatusCode::BAD_REQUEST, m),
        };
        (status, msg).into_response()
    }
}
