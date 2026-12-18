//! Project pages (description, gallery, versions, version detail) rendered from Modrinth's public API,
//! plus "add to modpack" from a project page.
use crate::{AppError, AppState};
use askama::Template;
use axum::{
    extract::{Form, Path, Query, State},
    response::{Html, Redirect},
};
use chrono::DateTime;
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use uuid::Uuid;

pub(crate) const API: &str = "https://api.modrinth.com/v2";
const CDN: &str = "https://cdn.modrinth.com/";
const CACHE_TTL: Duration = Duration::from_secs(120);

// ---------- Modrinth API shapes (only what we use) ----------
#[derive(Deserialize)]
struct ApiProject {
    id: String,
    slug: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    body: String,
    icon_url: Option<String>,
    #[serde(default)]
    project_type: String,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    followers: u64,
    #[serde(default)]
    updated: String,
    #[serde(default)]
    published: String,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    additional_categories: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    client_side: String,
    #[serde(default)]
    server_side: String,
    license: Option<ApiLicense>,
    #[serde(default)]
    gallery: Vec<ApiGallery>,
    issues_url: Option<String>,
    source_url: Option<String>,
    wiki_url: Option<String>,
    discord_url: Option<String>,
}
#[derive(Deserialize)]
struct ApiLicense {
    #[serde(default)]
    name: String,
    url: Option<String>,
}
#[derive(Deserialize)]
struct ApiGallery {
    url: String,
    #[serde(default)]
    featured: bool,
    title: Option<String>,
    description: Option<String>,
}
#[derive(Deserialize)]
struct ApiMember {
    user: ApiUser,
    #[serde(default)]
    role: String,
}
#[derive(Deserialize)]
struct ApiUser {
    username: String,
    avatar_url: Option<String>,
}
#[derive(Deserialize)]
struct ApiDependency {
    project_id: Option<String>,
    version_id: Option<String>,
    #[serde(default)]
    dependency_type: String,
}
#[derive(Deserialize)]
struct ApiVersion {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    version_number: String,
    #[serde(default)]
    version_type: String,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    date_published: String,
    #[serde(default)]
    downloads: u64,
    changelog: Option<String>,
    #[serde(default)]
    files: Vec<ApiFile>,
    #[serde(default)]
    dependencies: Vec<ApiDependency>,
}
#[derive(Deserialize)]
struct ApiFile {
    url: String,
    #[serde(default)]
    filename: String,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    size: u64,
}

// ---------- view models ----------
struct Tag {
    name: String,
    color: String,
}
struct Link {
    label: &'static str,
    icon: &'static str,
    url: String,
}
struct Member {
    name: String,
    role: String,
    avatar: Option<String>,
}
struct GalleryItem {
    url: String,
    title: String,
    description: String,
}
struct FileView {
    url: String,
    filename: String,
    size: String,
    primary: bool,
}
struct IncludedMod {
    title: String,
    slug: String,
    icon_url: Option<String>,
    dependency_type: String,
}
struct VersionView {
    id: String,
    name: String,
    version_number: String,
    kind: String,
    gv_short: Vec<String>,
    gv_more: usize,
    gv_all: Vec<String>,
    loaders: Vec<Tag>,
    published: String,
    downloads: String,
    changelog_html: String,
    files: Vec<FileView>,
    included_mods: Vec<IncludedMod>,
}
struct ProjectView {
    slug: String,
    title: String,
    description: String,
    type_label: String,
    type_plural: String,
    icon_url: Option<String>,
    downloads: String,
    downloads_full: String,
    followers: String,
    updated: String,
    published: String,
    categories: Vec<String>,
    loaders: Vec<Tag>,
    gv_head: Vec<String>,
    gv_tail: Vec<String>,
    client: String,
    server: String,
    license: String,
    license_url: Option<String>,
    links: Vec<Link>,
    members: Vec<Member>,
    gallery: Vec<GalleryItem>,
    body_html: String,
}
#[derive(sqlx::FromRow)]
struct PackOption {
    id: Uuid,
    name: String,
}

#[derive(Template)]
#[template(path = "project.html")]
struct ProjectPage {
    p: ProjectView,
    packs: Vec<PackOption>,
    tab: &'static str,
}
#[derive(Template)]
#[template(path = "gallery.html")]
struct GalleryPage {
    p: ProjectView,
    packs: Vec<PackOption>,
    tab: &'static str,
}
#[derive(Template)]
#[template(path = "versions.html")]
struct VersionsPage {
    p: ProjectView,
    packs: Vec<PackOption>,
    tab: &'static str,
    versions: Vec<VersionView>,
    total: usize,
    game_versions: Vec<String>,
    loaders: Vec<String>,
    sel_gv: String,
    sel_loader: String,
    sel_type: String,
}
#[derive(Template)]
#[template(path = "version.html")]
struct VersionPage {
    p: ProjectView,
    packs: Vec<PackOption>,
    tab: &'static str,
    v: VersionView,
}

// ---------- helpers ----------
pub(crate) fn valid_slug(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}
fn valid_version_key(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+'))
}
fn https_url(u: Option<String>) -> Option<String> {
    u.filter(|u| u.starts_with("https://") && u.len() <= 500 && !u.contains(char::is_whitespace))
}
pub(crate) fn safe_icon(u: Option<String>) -> Option<String> {
    u.filter(|u| u.starts_with(CDN) && u.len() <= 500 && !u.contains(char::is_whitespace))
}
fn fmt1(v: f64, suffix: &str) -> String {
    let s = format!("{v:.1}");
    format!("{}{suffix}", s.trim_end_matches(".0"))
}
fn compact(n: u64) -> String {
    let f = n as f64;
    if n >= 1_000_000_000 {
        fmt1(f / 1e9, "B")
    } else if n >= 1_000_000 {
        fmt1(f / 1e6, "M")
    } else if n >= 1_000 {
        fmt1(f / 1e3, "K")
    } else {
        n.to_string()
    }
}
fn commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
fn fmt_date(iso: &str) -> String {
    DateTime::parse_from_rfc3339(iso).map(|d| d.format("%b %-d, %Y").to_string()).unwrap_or_default()
}
fn bytes(n: u64) -> String {
    let f = n as f64;
    if n >= 1_048_576 {
        format!("{:.1} MiB", f / 1_048_576.0)
    } else if n >= 1024 {
        format!("{:.0} KiB", f / 1024.0)
    } else {
        format!("{n} B")
    }
}
fn capitalize(n: &str) -> String {
    let n = n.replace('-', " ");
    let mut c = n.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}
fn loader_tag(n: &str) -> Tag {
    let name = match n {
        "neoforge" => "NeoForge".to_string(),
        "liteloader" => "LiteLoader".to_string(),
        "bungeecord" => "BungeeCord".to_string(),
        _ => capitalize(n),
    };
    let safe = !n.is_empty() && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let color = if safe { format!("var(--color-platform-{n}, var(--color-gray))") } else { "var(--color-gray)".to_string() };
    Tag { name, color }
}
fn type_names(t: &str) -> (String, String) {
    let (a, b) = match t {
        "mod" => ("Mod", "Mods"),
        "modpack" => ("Modpack", "Modpacks"),
        "resourcepack" => ("Resource pack", "Resource Packs"),
        "datapack" => ("Data pack", "Data Packs"),
        "shader" => ("Shader", "Shaders"),
        "plugin" => ("Plugin", "Plugins"),
        _ => ("Project", "Projects"),
    };
    (a.to_string(), b.to_string())
}
fn side_label(s: &str) -> String {
    match s {
        "required" => "Required",
        "optional" => "Optional",
        "unsupported" => "Unsupported",
        _ => "Unknown",
    }
    .to_string()
}
fn render_markdown(src: &str) -> String {
    let src: String = src.chars().take(200_000).collect();
    let opts = pulldown_cmark::Options::ENABLE_TABLES | pulldown_cmark::Options::ENABLE_STRIKETHROUGH;
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, pulldown_cmark::Parser::new_ext(&src, opts));
    ammonia::clean(&html)
}

fn cache_get(s: &AppState, key: &str) -> Option<String> {
    let g = s.cache.lock().ok()?;
    g.get(key).filter(|(t, _)| t.elapsed() < CACHE_TTL).map(|(_, b)| b.clone())
}
fn cache_put(s: &AppState, key: &str, body: &str) {
    if let Ok(mut g) = s.cache.lock() {
        if g.len() > 300 {
            g.retain(|_, (t, _)| t.elapsed() < CACHE_TTL);
            if g.len() > 300 {
                g.clear();
            }
        }
        g.insert(key.to_string(), (Instant::now(), body.to_string()));
    }
}
async fn get_json<T: serde::de::DeserializeOwned>(s: &AppState, url: &str) -> Result<T, AppError> {
    let body = match cache_get(s, url) {
        Some(b) => b,
        None => {
            let resp = s.http.get(url).send().await?;
            if resp.status() == reqwest::StatusCode::NOT_FOUND {
                return Err(AppError::NotFound);
            }
            let body = resp.error_for_status()?.text().await?;
            cache_put(s, url, &body);
            body
        }
    };
    serde_json::from_str(&body).map_err(|e| AppError::Upstream(e.to_string()))
}

async fn pack_options(s: &AppState) -> Result<Vec<PackOption>, AppError> {
    Ok(sqlx::query_as::<_, PackOption>("SELECT id, name FROM modpacks ORDER BY created_at DESC")
        .fetch_all(&s.db)
        .await?)
}

async fn load_project(s: &AppState, slug: &str, with_body: bool) -> Result<ProjectView, AppError> {
    if !valid_slug(slug) {
        return Err(AppError::NotFound);
    }
    let api: ApiProject = get_json(s, &format!("{}/project/{slug}", s.api)).await?;
    let members: Vec<ApiMember> = get_json(s, &format!("{}/project/{}/members", s.api, api.id)).await.unwrap_or_default();

    let mut links = Vec::new();
    for (label, icon, url) in [
        ("Report issues", "bug", api.issues_url.clone()),
        ("Source code", "code", api.source_url.clone()),
        ("Wiki", "book-open", api.wiki_url.clone()),
        ("Discord", "link", api.discord_url.clone()),
    ] {
        if let Some(url) = https_url(url) {
            links.push(Link { label, icon, url });
        }
    }
    links.push(Link {
        label: "View on Modrinth",
        icon: "arrow-up-right",
        url: format!("https://modrinth.com/{}/{}", api.project_type, api.slug),
    });

    let mut gv = api.game_versions.clone();
    gv.reverse();
    let gv_tail = if gv.len() > 12 { gv.split_off(12) } else { Vec::new() };

    let mut categories: Vec<String> = api
        .categories
        .iter()
        .chain(api.additional_categories.iter())
        .filter(|c| !api.loaders.contains(c))
        .map(|c| capitalize(c))
        .collect();
    categories.dedup();

    let mut gallery: Vec<(bool, GalleryItem)> = api
        .gallery
        .into_iter()
        .filter_map(|g| {
            https_url(Some(g.url)).map(|url| {
                (g.featured, GalleryItem { url, title: g.title.unwrap_or_default(), description: g.description.unwrap_or_default() })
            })
        })
        .collect();
    gallery.sort_by_key(|(f, _)| !*f);

    let (type_label, type_plural) = type_names(&api.project_type);
    let body_html = if !with_body {
        String::new()
    } else if api.body.trim().is_empty() {
        format!("<p>{}</p>", ammonia::clean_text(&api.description))
    } else {
        render_markdown(&api.body)
    };
    let (license, license_url) = match api.license {
        Some(l) => (if l.name.is_empty() { "Unknown".to_string() } else { l.name }, https_url(l.url)),
        None => ("Unknown".to_string(), None),
    };

    Ok(ProjectView {
        slug: api.slug,
        title: api.title,
        description: api.description,
        type_label,
        type_plural,
        icon_url: https_url(api.icon_url),
        downloads: compact(api.downloads),
        downloads_full: commas(api.downloads),
        followers: compact(api.followers),
        updated: fmt_date(&api.updated),
        published: fmt_date(&api.published),
        categories,
        loaders: api.loaders.iter().map(|l| loader_tag(l)).collect(),
        gv_head: gv,
        gv_tail,
        client: side_label(&api.client_side),
        server: side_label(&api.server_side),
        license,
        license_url,
        links,
        members: members
            .into_iter()
            .map(|m| Member { name: m.user.username, role: m.role, avatar: https_url(m.user.avatar_url) })
            .collect(),
        gallery: gallery.into_iter().map(|(_, g)| g).collect(),
        body_html,
    })
}

fn version_view(v: ApiVersion, with_changelog: bool) -> VersionView {
    let mut gv_all = v.game_versions;
    gv_all.reverse();
    let gv_short: Vec<String> = gv_all.iter().take(4).cloned().collect();
    let gv_more = gv_all.len().saturating_sub(4);
    let mut files: Vec<FileView> = v
        .files
        .into_iter()
        .filter(|f| f.url.starts_with(CDN))
        .map(|f| FileView { url: f.url, filename: f.filename, size: bytes(f.size), primary: f.primary })
        .collect();
    files.sort_by_key(|f| !f.primary);
    VersionView {
        name: if v.name.trim().is_empty() { v.version_number.clone() } else { v.name },
        id: v.id,
        version_number: v.version_number,
        kind: match v.version_type.as_str() {
            "beta" => "beta",
            "alpha" => "alpha",
            _ => "release",
        }
        .to_string(),
        gv_short,
        gv_more,
        gv_all,
        loaders: v.loaders.iter().map(|l| loader_tag(l)).collect(),
        published: fmt_date(&v.date_published),
        downloads: compact(v.downloads),
        changelog_html: if with_changelog {
            match v.changelog.as_deref() {
                Some(c) if !c.trim().is_empty() => render_markdown(c),
                _ => "<p>No changelog was provided for this version.</p>".to_string(),
            }
        } else {
            String::new()
        },
        files,
        included_mods: Vec::new(),
    }
}

// ---------- handlers ----------
pub(crate) async fn project_page(State(s): State<AppState>, Path(slug): Path<String>) -> Result<Html<String>, AppError> {
    let p = load_project(&s, &slug, true).await?;
    Ok(Html(ProjectPage { p, packs: pack_options(&s).await?, tab: "description" }.render()?))
}

pub(crate) async fn gallery_page(State(s): State<AppState>, Path(slug): Path<String>) -> Result<Html<String>, AppError> {
    let p = load_project(&s, &slug, false).await?;
    Ok(Html(GalleryPage { p, packs: pack_options(&s).await?, tab: "gallery" }.render()?))
}

#[derive(Deserialize)]
pub(crate) struct VersionQuery {
    game_version: Option<String>,
    loader: Option<String>,
    version_type: Option<String>,
}

pub(crate) async fn versions_page(
    State(s): State<AppState>,
    Path(slug): Path<String>,
    Query(q): Query<VersionQuery>,
) -> Result<Html<String>, AppError> {
    let p = load_project(&s, &slug, false).await?;
    let all: Vec<ApiVersion> = get_json(&s, &format!("{}/project/{}/version", s.api, p.slug)).await?;
    let requested_gv = q.game_version.unwrap_or_default();
    let requested_loader = q.loader.unwrap_or_default();
    let requested_type = q.version_type.unwrap_or_default();

    let mut seen = HashSet::new();
    let mut game_versions = Vec::new();
    let mut loaders: Vec<String> = Vec::new();
    for v in &all {
        for g in v.game_versions.iter().rev() {
            if seen.insert(g.clone()) {
                game_versions.push(g.clone());
            }
        }
        for l in &v.loaders {
            if !loaders.contains(l) {
                loaders.push(l.clone());
            }
        }
    }
    loaders.sort();

    // Only accept filter values that actually occur in this project's version metadata.
    // This prevents stale or malformed query strings from silently producing misleading results.
    let sel_gv = if game_versions.contains(&requested_gv) { requested_gv } else { String::new() };
    let sel_loader = if loaders.contains(&requested_loader) { requested_loader } else { String::new() };
    let sel_type = if ["release", "beta", "alpha"].contains(&requested_type.as_str()) { requested_type } else { String::new() };
    let filtered: Vec<ApiVersion> = all
        .into_iter()
        .filter(|v| sel_gv.is_empty() || v.game_versions.iter().any(|g| g == &sel_gv))
        .filter(|v| sel_loader.is_empty() || v.loaders.iter().any(|l| l == &sel_loader))
        .filter(|v| sel_type.is_empty() || v.version_type == sel_type)
        .collect();
    let total = filtered.len();
    let versions = filtered.into_iter().take(200).map(|v| version_view(v, false)).collect();

    Ok(Html(
        VersionsPage { p, packs: pack_options(&s).await?, tab: "versions", versions, total, game_versions, loaders, sel_gv, sel_loader, sel_type }
            .render()?,
    ))
}

pub(crate) async fn version_page(
    State(s): State<AppState>,
    Path((slug, version)): Path<(String, String)>,
) -> Result<Html<String>, AppError> {
    if !valid_version_key(&version) {
        return Err(AppError::NotFound);
    }
    let p = load_project(&s, &slug, false).await?;
    let key = version.replace('+', "%2B");
    let v: ApiVersion = get_json(&s, &format!("{}/project/{}/version/{key}", s.api, p.slug)).await?;
    let mut dependency_types = HashMap::new();
    let mut dependency_ids: Vec<String> = v.dependencies.iter().filter_map(|d| {
        let id = d.project_id.clone()?;
        if id.is_empty() { return None; }
        dependency_types.insert(id.clone(), match d.dependency_type.as_str() {
            "required" => "Required",
            "optional" => "Optional",
            "incompatible" => "Incompatible",
            "embedded" => "Embedded",
            _ => "Included",
        }.to_string());
        Some(id)
    }).collect();
    dependency_ids.sort();
    dependency_ids.dedup();
    let mut view = version_view(v, true);
    // Modrinth's bulk project endpoint accepts batches; chunking keeps large packs reliable.
    for batch in dependency_ids.chunks(100) {
        let ids = serde_json::to_string(batch).map_err(|e| AppError::Upstream(e.to_string()))?;
        let projects: Vec<ApiProject> = s.http.get(format!("{}/projects", s.api))
            .query(&[("ids", ids.as_str())]).send().await?
            .error_for_status()?.json().await?;
        view.included_mods.extend(projects.into_iter().map(|project| {
            let dependency_type = dependency_types.get(&project.id).cloned().unwrap_or_else(|| "Included".to_string());
            IncludedMod {
                title: project.title,
                slug: project.slug,
                icon_url: https_url(project.icon_url),
                dependency_type,
            }
        }));
    }
    view.included_mods.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(Html(VersionPage { p, packs: pack_options(&s).await?, tab: "versions", v: view }.render()?))
}

#[derive(Deserialize)]
pub(crate) struct AddFromProject {
    pack_id: Uuid,
}

pub(crate) async fn add_from_project(
    State(s): State<AppState>,
    Path(slug): Path<String>,
    Form(f): Form<AddFromProject>,
) -> Result<Redirect, AppError> {
    if !valid_slug(&slug) {
        return Err(AppError::NotFound);
    }
    let api: ApiProject = get_json(&s, &format!("{}/project/{slug}", s.api)).await?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM modpacks WHERE id=$1)").bind(f.pack_id).fetch_one(&s.db).await?;
    if !exists {
        return Err(AppError::NotFound);
    }
    let title: String = api.title.chars().take(160).collect();
    sqlx::query(
        "INSERT INTO pack_projects (id, modpack_id, project_id, title, source, slug, icon_url) VALUES ($1,$2,$3,$4,'modrinth',$5,$6) ON CONFLICT DO NOTHING",
    )
    .bind(Uuid::new_v4())
    .bind(f.pack_id)
    .bind(&api.id)
    .bind(title)
    .bind(&api.slug)
    .bind(safe_icon(api.icon_url))
    .execute(&s.db)
    .await?;
    Ok(Redirect::to(&format!("/packs/{}", f.pack_id)))
}
