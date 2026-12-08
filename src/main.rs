mod admin;
mod api;
mod migrations;
mod security;
mod upstream;
use axum::{
    Router,
    extract::{Request, State},
    http::{HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::any,
};
use moka::future::Cache;
use serde_json::{Value, json};
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::{RwLock, Semaphore};
#[derive(Clone)]
pub struct App {
    pub db: SqlitePool,
    pub key: [u8; 32],
    pub origin: String,
    pub admin_origin: String,
    pub images: Cache<String, (String, axum::body::Bytes)>,
    pub secure: bool,
    pub setup: String,
    pub data: PathBuf,
    pub upstream: Arc<Semaphore>,
    pub requests: Arc<Semaphore>,
    pub hashing: Arc<Semaphore>,
    pub config: Arc<RwLock<Option<upstream::Config>>>,
    pub cache: Cache<String, Value>,
    pub tickets: Cache<String, upstream::Ticket>,
    pub limits: Cache<String, Arc<std::sync::Mutex<(u64, u32)>>>,
    pub started: std::time::Instant,
}
#[derive(Debug)]
pub struct Error(pub StatusCode, pub &'static str);
pub type Result<T> = std::result::Result<T, Error>;
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, axum::Json(json!({"error":self.1}))).into_response()
    }
}
impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        if let sqlx::Error::Database(ref e) = error {
            if e.is_unique_violation() {
                return Self(
                    StatusCode::CONFLICT,
                    "That username or record already exists",
                );
            }
            if e.is_foreign_key_violation() {
                return Self(
                    StatusCode::BAD_REQUEST,
                    "Referenced account or profile no longer exists",
                );
            }
        }
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Database operation failed",
        )
    }
}
pub fn bad(s: &'static str) -> Error {
    Error(StatusCode::BAD_REQUEST, s)
}
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}
impl App {
    pub async fn open(data: PathBuf, key: [u8; 32], origin: String, setup: String) -> Result<Self> {
        tokio::fs::create_dir_all(&data)
            .await
            .map_err(|_| bad("Cannot create data directory"))?;
        let db = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(data.join("nuvio.db"))
                    .create_if_missing(true)
                    .journal_mode(SqliteJournalMode::Wal)
                    .foreign_keys(true)
                    .busy_timeout(Duration::from_secs(5)),
            )
            .await?;
        migrations::run(&db).await?;
        let a = Self {
            db,
            key,
            secure: origin.starts_with("https://"),
            admin_origin: origin.replacen("://", "://admin.", 1),
            images: Cache::builder()
                .max_capacity(8 * 1024 * 1024)
                .weigher(|_: &String, v: &(String, axum::body::Bytes)| v.1.len() as u32)
                .time_to_live(Duration::from_secs(600))
                .build(),
            origin,
            setup,
            data,
            upstream: Arc::new(Semaphore::new(8)),
            requests: Arc::new(Semaphore::new(64)),
            hashing: Arc::new(Semaphore::new(2)),
            config: Arc::new(RwLock::new(None)),
            cache: Cache::builder()
                .max_capacity(16 * 1024 * 1024)
                .weigher(|_: &String, v: &Value| v.to_string().len() as u32)
                .time_to_live(Duration::from_secs(300))
                .build(),
            tickets: Cache::builder()
                .max_capacity(20000)
                .time_to_live(Duration::from_secs(8 * 3600))
                .build(),
            limits: Cache::builder()
                .max_capacity(4096)
                .time_to_live(Duration::from_secs(900))
                .build(),
            started: std::time::Instant::now(),
        };
        if let Some(blob) =
            sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key='manifest'")
                .fetch_optional(&a.db)
                .await?
        {
            let plain = security::decrypt(&a.key, &blob)?;
            *a.config.write().await = Some(
                serde_json::from_slice(&plain)
                    .map_err(|_| bad("Invalid encrypted configuration"))?,
            );
        }
        Ok(a)
    }
    pub async fn audit(&self, actor: i64, event: &str, target: i64) -> Result<()> {
        sqlx::query("INSERT INTO audit(actor,event,target,at) VALUES(?,?,?,?)")
            .bind(actor)
            .bind(event)
            .bind(target)
            .bind(now())
            .execute(&self.db)
            .await?;
        sqlx::query("DELETE FROM audit WHERE id < (SELECT COALESCE(MAX(id),0)-10000 FROM audit)")
            .execute(&self.db)
            .await?;
        Ok(())
    }
}
pub fn router(app: App) -> Router {
    Router::new().fallback(any(entry)).with_state(app)
}
async fn entry(State(app): State<App>, req: Request) -> Response {
    let _permit = match app.requests.clone().try_acquire_owned() {
        Ok(p) => p,
        Err(_) => {
            return Error(StatusCode::TOO_MANY_REQUESTS, "Server busy; retry shortly")
                .into_response();
        }
    };
    let site = match security::site(&app, req.headers()) {
        Ok(s) => s,
        Err(e) => return e.into_response(),
    };
    let mut response = if req.uri().path().starts_with("/api/") {
        api::handle(app, req)
            .await
            .unwrap_or_else(IntoResponse::into_response)
    } else {
        asset(req.uri().path(), site).await
    };
    for (k, v) in [
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("x-frame-options", "DENY"),
        ("cache-control", "no-store"),
        (
            "content-security-policy",
            "default-src 'self'; script-src 'self' blob: 'wasm-unsafe-eval'; worker-src 'self' blob:; style-src 'self' 'unsafe-inline'; img-src 'self' https:; media-src 'self' https: blob:; connect-src 'self' https:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
        ),
    ] {
        if k != "cache-control" || !response.headers().contains_key(k) {
            response
                .headers_mut()
                .insert(k, HeaderValue::from_static(v));
        }
    }
    response
}
async fn asset(path: &str, admin: bool) -> Response {
    if admin {
        return match path {
            "/" | "/index.html" => (
                [("content-type", "text/html")],
                include_str!("../web/admin.html"),
            )
                .into_response(),
            "/admin.js" => (
                [("content-type", "text/javascript")],
                include_str!("../web/admin.js"),
            )
                .into_response(),
            "/admin.css" => (
                [("content-type", "text/css")],
                include_str!("../web/admin.css"),
            )
                .into_response(),
            _ => StatusCode::NOT_FOUND.into_response(),
        };
    }

    if let Some(relative) = path.strip_prefix("/libmedia/") {
        return vendor_asset(relative).await;
    }
    let (mime, body) = match path {
        "/" | "/index.html" => ("text/html", include_str!("../web/index.html")),
        "/main.js" => ("text/javascript", include_str!("../web/main.js")),
        "/engine.js" => ("text/javascript", include_str!("../web/engine.js")),
        "/player.js" => ("text/javascript", include_str!("../web/player.js")),
        "/mechanics.js" => ("text/javascript", include_str!("../web/mechanics.js")),
        "/account.js" => ("text/javascript", include_str!("../web/account.js")),
        "/style.css" => ("text/css", include_str!("../web/style.css")),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    ([("content-type", mime)], body).into_response()
}
#[tokio::main]
async fn main() {
    let data = PathBuf::from(std::env::var("DATA_DIR").unwrap_or("data".into()));
    let key: [u8; 32] = hex::decode(
        std::env::var("NUVIO_MASTER_KEY")
            .expect("Set NUVIO_MASTER_KEY to 64 random hex characters"),
    )
    .expect("Invalid master key")
    .try_into()
    .expect("Master key must be 32 bytes");
    let origin = std::env::var("PUBLIC_ORIGIN").unwrap_or("http://localhost:3000".into());
    let u = url::Url::parse(&origin).expect("Invalid PUBLIC_ORIGIN");
    assert!(
        u.path() == "/"
            && u.query().is_none()
            && u.fragment().is_none()
            && u.username().is_empty()
            && u.password().is_none(),
        "PUBLIC_ORIGIN must be an origin only"
    );
    assert!(
        u.scheme() == "https"
            || (u.scheme() == "http"
                && matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))),
        "Use HTTPS outside localhost"
    );
    let setup =
        std::env::var("NUVIO_SETUP_TOKEN").expect("Set NUVIO_SETUP_TOKEN (at least 32 characters)");
    assert!(setup.len() >= 32);
    let admin_origin = std::env::var("ADMIN_ORIGIN")
        .expect("Set ADMIN_ORIGIN to the separate administrator origin");
    security::validate_origin(&admin_origin).expect("Invalid ADMIN_ORIGIN");
    assert_ne!(
        url::Url::parse(&origin).unwrap().authority(),
        url::Url::parse(&admin_origin).unwrap().authority(),
        "Administrator and viewer hosts must differ"
    );
    let mut app = App::open(data, key, origin.trim_end_matches('/').into(), setup)
        .await
        .expect("Cannot initialize Nuvio");
    app.admin_origin = admin_origin.trim_end_matches('/').into();
    let addr = std::env::var("LISTEN_ADDR").unwrap_or("0.0.0.0:3000".into());
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("Cannot bind");
    println!("Nuvio ready on {addr}");
    axum::serve(
        listener,
        router(app).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await
    .unwrap();
}
#[cfg(test)]
mod tests;

async fn vendor_asset(relative: &str) -> Response {
    if relative.is_empty()
        || relative.split('/').any(|s| {
            s.is_empty()
                || s == "."
                || s == ".."
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
        })
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let root = std::env::var("VENDOR_DIR").unwrap_or_else(|_| "vendor/libmedia".into());
    let path = PathBuf::from(root).join(relative);
    let mime = if relative.ends_with(".js") {
        "text/javascript"
    } else if relative.ends_with(".wasm") {
        "application/wasm"
    } else if relative.ends_with(".json") {
        "application/json"
    } else {
        "text/plain"
    };
    match tokio::fs::File::open(path).await {
        Ok(file) => (
            [
                ("content-type", mime),
                ("cache-control", "public, max-age=86400"),
                ("cross-origin-resource-policy", "same-origin"),
            ],
            axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(file)),
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}
