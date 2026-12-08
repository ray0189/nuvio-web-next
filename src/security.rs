use crate::*;
use aes_gcm::{
    Aes256Gcm, KeyInit,
    aead::{Aead, OsRng, rand_core::RngCore},
};
use argon2::{
    Argon2, PasswordHasher, PasswordVerifier,
    password_hash::{PasswordHash, SaltString},
};
use axum::http::HeaderMap;
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use sqlx::Row;
use subtle::ConstantTimeEq;
pub fn token() -> String {
    let mut b = [0u8; 32];
    OsRng.fill_bytes(&mut b);
    hex::encode(b)
}
pub fn digest(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}
pub fn equal(a: &str, b: &str) -> bool {
    bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}
pub fn encrypt(key: &[u8; 32], plain: &[u8]) -> Result<String> {
    let mut n = [0u8; 12];
    OsRng.fill_bytes(&mut n);
    let cipher = Aes256Gcm::new_from_slice(key).unwrap();
    let mut blob = n.to_vec();
    blob.extend(
        cipher
            .encrypt((&n).into(), plain)
            .map_err(|_| bad("Encryption failed"))?,
    );
    Ok(STANDARD.encode(blob))
}
pub fn decrypt(key: &[u8; 32], blob: &str) -> Result<Vec<u8>> {
    let b = STANDARD
        .decode(blob)
        .map_err(|_| bad("Invalid encrypted data"))?;
    if b.len() < 28 {
        return Err(bad("Invalid encrypted data"));
    }
    Aes256Gcm::new_from_slice(key)
        .unwrap()
        .decrypt((&b[..12]).into(), &b[12..])
        .map_err(|_| bad("Cannot decrypt data"))
}
pub async fn password(app: &App, pw: String, stored: Option<String>) -> Result<String> {
    if !(12..=200).contains(&pw.len()) {
        return Err(bad("Password must be 12–200 bytes"));
    }
    let _p = app
        .hashing
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| bad("Unavailable"))?;
    tokio::task::spawn_blocking(move || {
        if let Some(s) = stored {
            let h = PasswordHash::new(&s).map_err(|_| bad("Invalid credentials"))?;
            Argon2::default()
                .verify_password(pw.as_bytes(), &h)
                .map_err(|_| Error(StatusCode::UNAUTHORIZED, "Invalid credentials"))?;
            Ok(s)
        } else {
            Ok(Argon2::default()
                .hash_password(pw.as_bytes(), &SaltString::generate(&mut OsRng))
                .map_err(|_| bad("Password hashing failed"))?
                .to_string())
        }
    })
    .await
    .map_err(|_| bad("Password operation failed"))?
}
#[derive(Clone)]
pub struct User {
    pub id: i64,
    pub profile: i64,
    pub admin: bool,
    pub hash: String,
    pub csrf: String,
}
pub fn header<'a>(h: &'a HeaderMap, k: &str) -> &'a str {
    h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("")
}
pub fn cookie(h: &HeaderMap) -> String {
    header(h, "cookie")
        .split(';')
        .find_map(|c| {
            c.trim()
                .strip_prefix("nuvio_admin=")
                .or_else(|| c.trim().strip_prefix("nuvio_session="))
        })
        .unwrap_or("")
        .to_owned()
}
pub async fn user(app: &App, h: &HeaderMap) -> Result<User> {
    let scope = if site(app, h)? { "admin" } else { "viewer" };
    let hash = digest(&cookie(h));
    let row=sqlx::query("SELECT s.*,u.admin FROM sessions s JOIN users u ON u.id=s.user_id WHERE s.hash=? AND s.scope=? AND s.expires>? AND s.seen>? AND u.suspended=0").bind(&hash).bind(scope).bind(now()).bind(now()-7*86400).fetch_optional(&app.db).await?.ok_or(Error(StatusCode::UNAUTHORIZED,"Sign in required"))?;
    sqlx::query("UPDATE sessions SET seen=? WHERE hash=? AND seen<?")
        .bind(now())
        .bind(&hash)
        .bind(now() - 60)
        .execute(&app.db)
        .await?;
    Ok(User {
        id: row.get("user_id"),
        profile: row.get("profile_id"),
        admin: row.get::<i64, _>("admin") == 1,
        hash,
        csrf: row.get("csrf"),
    })
}
pub fn origin(app: &App, h: &HeaderMap) -> Result<()> {
    let expected = if site(app, h)? {
        &app.admin_origin
    } else {
        &app.origin
    };
    if header(h, "origin") != expected {
        return Err(Error(StatusCode::FORBIDDEN, "Origin rejected"));
    }
    Ok(())
}
pub fn csrf(u: &User, h: &HeaderMap) -> Result<()> {
    if !equal(&u.csrf, header(h, "x-csrf-token")) {
        return Err(Error(StatusCode::FORBIDDEN, "CSRF token required"));
    }
    Ok(())
}
pub async fn limit(app: &App, key: String, max: u32) -> Result<()> {
    let lock = app
        .limits
        .get_with(key, async { Arc::new(std::sync::Mutex::new((0, 0))) })
        .await;
    let mut n = lock.lock().unwrap();
    let minute = now() as u64 / 60;
    if n.0 != minute {
        *n = (minute, 0);
    }
    n.1 += 1;
    if n.1 > max {
        Err(Error(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many attempts; try again later",
        ))
    } else {
        Ok(())
    }
}
pub async fn session(app: &App, id: i64, h: &HeaderMap) -> Result<Response> {
    let admin_site = site(app, h)?;
    let role: i64 = sqlx::query_scalar("SELECT admin FROM users WHERE id=?")
        .bind(id)
        .fetch_one(&app.db)
        .await?;
    if admin_site && role != 1 {
        return Err(Error(
            StatusCode::FORBIDDEN,
            "Administrator account required",
        ));
    }
    let profile: i64 =
        sqlx::query_scalar("SELECT id FROM profiles WHERE user_id=? ORDER BY id LIMIT 1")
            .bind(id)
            .fetch_one(&app.db)
            .await?;
    let csrf = token();
    let token = token();
    let mut tx = app.db.begin().await?;
    sqlx::query("DELETE FROM sessions WHERE expires<? OR seen<?")
        .bind(now())
        .bind(now() - 7 * 86400)
        .execute(&mut *tx)
        .await?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sessions WHERE user_id=?")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    if count >= 10 {
        return Err(bad("Device limit reached (10); revoke a session"));
    }
    sqlx::query("INSERT INTO sessions(hash,user_id,profile_id,csrf,device,created,seen,expires,scope) VALUES(?,?,?,?,?,?,?,?,?)")
        .bind(digest(&token))
        .bind(id)
        .bind(profile)
        .bind(&csrf)
        .bind(
            header(h, "user-agent")
                .chars()
                .take(200)
                .collect::<String>(),
        )
        .bind(now())
        .bind(now())
        .bind(now() + 30 * 86400)
        .bind(if admin_site{"admin"}else{"viewer"})
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let cookie = format!(
        "{}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age=2592000{}",
        if admin_site {
            "nuvio_admin"
        } else {
            "nuvio_session"
        },
        if (if admin_site {
            &app.admin_origin
        } else {
            &app.origin
        })
        .starts_with("https://")
        {
            "; Secure"
        } else {
            ""
        }
    );
    Ok((
        [("set-cookie", cookie)],
        axum::Json(json!({"ok":true,"csrf":csrf})),
    )
        .into_response())
}

pub fn validate_origin(value: &str) -> Result<()> {
    let u = url::Url::parse(value).map_err(|_| bad("Invalid origin"))?;
    if u.path() != "/"
        || u.query().is_some()
        || u.fragment().is_some()
        || !u.username().is_empty()
        || u.password().is_some()
        || !(u.scheme() == "https"
            || (u.scheme() == "http"
                && matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
    {
        return Err(bad(
            "An HTTPS origin without path is required; HTTP is localhost-only",
        ));
    }
    Ok(())
}
pub fn site(app: &App, h: &HeaderMap) -> Result<bool> {
    let host = header(h, "host").to_ascii_lowercase();
    let admin = url::Url::parse(&app.admin_origin).map_err(|_| bad("Invalid admin origin"))?;
    let viewer = url::Url::parse(&app.origin).map_err(|_| bad("Invalid viewer origin"))?;
    if host == admin.authority() {
        Ok(true)
    } else if host == viewer.authority() {
        Ok(false)
    } else {
        Err(Error(
            StatusCode::MISDIRECTED_REQUEST,
            "Unknown application hostname",
        ))
    }
}
