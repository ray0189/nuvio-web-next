use crate::*;
use crate::{security as sec, upstream as up};
use axum::{
    body::to_bytes,
    extract::{ConnectInfo, Request},
};
use sqlx::Row;
use std::net::SocketAddr;
fn response(v: Value) -> Response {
    axum::Json(v).into_response()
}
fn string(b: &Value, k: &str, max: usize) -> Result<String> {
    let s = b[k]
        .as_str()
        .ok_or(bad("Required text field missing"))?
        .trim();
    if s.is_empty() || s.len() > max {
        return Err(bad("Text field length invalid"));
    }
    Ok(s.into())
}
fn integer(v: &Value, k: &str) -> Result<i64> {
    v[k].as_i64().ok_or(bad("Integer field required"))
}
fn admin(u: &sec::User) -> Result<()> {
    if u.admin {
        Ok(())
    } else {
        Err(Error(
            StatusCode::FORBIDDEN,
            "Administrator access required",
        ))
    }
}
pub async fn handle(a: App, r: Request) -> Result<Response> {
    let method = r.method().to_string();
    let path = r.uri().path().to_owned();
    let query = r.uri().query().unwrap_or("").to_owned();
    let h = r.headers().clone();
    let admin_site = sec::site(&a, &h)?;
    if (!admin_site
        && (path.starts_with("/api/admin/")
            || path == "/api/auth/setup"
            || path == "/api/profiles"))
        || (admin_site && path == "/api/auth/join")
    {
        return Err(Error(
            StatusCode::NOT_FOUND,
            "Route not available on this website",
        ));
    }

    let peer = r
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|v| v.0.ip().to_string())
        .unwrap_or("local".into());
    let write = !matches!(method.as_str(), "GET" | "HEAD");
    if write {
        sec::origin(&a, &h)?;
        if !sec::header(&h, "content-type").starts_with("application/json") {
            return Err(bad("JSON content type required"));
        }
    }
    if path == "/api/health" && method == "GET" {
        return Ok(response(json!({"ok":true})));
    }
    if path == "/api/auth/state" && method == "GET" {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&a.db)
            .await?;
        return Ok(response(
            json!({"setup":admin_site&&count==0,"site":if admin_site{"admin"}else{"viewer"}}),
        ));
    }
    let public = ["/api/auth/setup", "/api/auth/login", "/api/auth/join"].contains(&path.as_str());
    if public {
        if method != "POST" {
            return Err(Error(StatusCode::METHOD_NOT_ALLOWED, "POST required"));
        }
        sec::limit(&a, format!("auth-ip:{peer}"), 15).await?;
        sec::limit(&a, "auth-global".into(), 60).await?;
    }
    let user = if public {
        None
    } else {
        Some(sec::user(&a, &h).await?)
    };
    if let Some(u) = &user {
        if write {
            sec::csrf(u, &h)?;
        }
        sec::limit(&a, format!("api:{}", u.hash), 600).await?;
    }
    if let Some(id) = path.strip_prefix("/api/media/") {
        if method != "GET" {
            return Err(Error(StatusCode::METHOD_NOT_ALLOWED, "GET required"));
        }
        return up::relay(
            &a,
            user.as_ref().unwrap(),
            id.strip_suffix(".vtt").unwrap_or(id),
            &h,
        )
        .await;
    }
    if path.starts_with("/api/admin/") {
        admin(user.as_ref().unwrap())?;
    }
    let max = if path == "/api/admin/restore" {
        12 * 1024 * 1024
    } else {
        1024 * 1024 + 8192
    };
    let bytes = tokio::time::timeout(Duration::from_secs(30), to_bytes(r.into_body(), max))
        .await
        .map_err(|_| bad("Request body timeout"))?
        .map_err(|_| bad("Request body too large"))?;
    let b: Value = if bytes.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&bytes).map_err(|_| bad("Invalid JSON"))?
    };
    if public {
        let name = string(&b, "name", 80)?;
        let pw = string(&b, "password", 200)?;
        sec::limit(
            &a,
            format!("account:{}", sec::digest(&name.to_lowercase())),
            10,
        )
        .await?;
        let id = if path.ends_with("setup") {
            if !sec::equal(&a.setup, sec::header(&h, "x-setup-token")) {
                return Err(Error(StatusCode::FORBIDDEN, "Setup token required"));
            }
            let hash = sec::password(&a, pw, None).await?;
            let mut tx = a.db.begin().await?;
            // First SQL write takes SQLite's writer lock before testing setup state.
            sqlx::query("INSERT INTO settings VALUES('setup_lock','1') ON CONFLICT DO NOTHING")
                .execute(&mut *tx)
                .await?;
            let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
                .fetch_one(&mut *tx)
                .await?;
            if n > 0 {
                return Err(Error(StatusCode::CONFLICT, "Setup already completed"));
            }
            let id = sqlx::query("INSERT INTO users(name,password,admin,created) VALUES(?,?,1,?)")
                .bind(&name)
                .bind(hash)
                .bind(now())
                .execute(&mut *tx)
                .await?
                .last_insert_rowid();
            sqlx::query("INSERT INTO profiles(user_id,name) VALUES(?,?)")
                .bind(id)
                .bind(&name)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            a.audit(id, "setup_completed", id).await?;
            id
        } else if path.ends_with("join") {
            let token = string(&b, "token", 100)?;
            let hash = sec::password(&a, pw, None).await?;
            let mut tx = a.db.begin().await?;
            let id: Option<i64> = sqlx::query_scalar(
                "UPDATE invites SET redeemed=?,token_enc=NULL WHERE hash=? AND expires>? AND redeemed IS NULL AND revoked IS NULL RETURNING user_id",
            )
            .bind(now())
            .bind(sec::digest(&token))
            .bind(now())
            .fetch_optional(&mut *tx)
            .await?;
            let id = id.ok_or(Error(
                StatusCode::UNAUTHORIZED,
                "Invite invalid, expired or already used",
            ))?;
            let changed = sqlx::query(
                "UPDATE users SET name=?,password=? WHERE id=? AND suspended=0 AND admin=0",
            )
            .bind(&name)
            .bind(hash)
            .bind(id)
            .execute(&mut *tx)
            .await?;
            if changed.rows_affected() != 1 {
                return Err(bad("Account unavailable"));
            }
            sqlx::query("DELETE FROM sessions WHERE user_id=?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            a.audit(id, "invite_redeemed", id).await?;
            id
        } else {
            let row = sqlx::query("SELECT id,password,suspended FROM users WHERE name=?")
                .bind(&name)
                .fetch_optional(&a.db)
                .await?;
            // Always perform Argon2 work for unknown accounts as well.
            let stored = row.as_ref().map(|r| r.get::<String, _>("password"));
            if let Some(stored) = stored {
                sec::password(&a, pw, Some(stored)).await?;
            } else {
                sec::password(&a, pw, None).await?;
                return Err(Error(StatusCode::UNAUTHORIZED, "Invalid credentials"));
            }
            let row = row.unwrap();
            if row.get::<i64, _>("suspended") != 0 {
                return Err(Error(StatusCode::UNAUTHORIZED, "Invalid credentials"));
            }
            row.get("id")
        };
        return sec::session(&a, id, &h).await;
    }
    let u = user.unwrap();
    match (method.as_str(), path.as_str()) {
        ("GET", "/api/me") => {
            let name: String = sqlx::query_scalar("SELECT name FROM users WHERE id=?")
                .bind(u.id)
                .fetch_one(&a.db)
                .await?;
            let profiles = sqlx::query("SELECT id,name FROM profiles WHERE user_id=? ORDER BY id")
                .bind(u.id)
                .fetch_all(&a.db)
                .await?
                .iter()
                .map(|r| json!({"id":r.get::<i64,_>("id"),"name":r.get::<String,_>("name")}))
                .collect::<Vec<_>>();
            Ok(response(
                json!({"id":u.id,"name":name,"admin":u.admin,"csrf":u.csrf,"profile":u.profile,"profiles":profiles}),
            ))
        }
        ("POST", "/api/logout") => {
            sqlx::query("DELETE FROM sessions WHERE hash=?")
                .bind(&u.hash)
                .execute(&a.db)
                .await?;
            Ok((
                [(
                    "set-cookie",
                    if admin_site {
                        "nuvio_admin=; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age=0"
                    } else {
                        "nuvio_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0"
                    },
                )],
                axum::Json(json!({"ok":true})),
            )
                .into_response())
        }
        ("POST", "/api/password") => {
            let stored: String = sqlx::query_scalar("SELECT password FROM users WHERE id=?")
                .bind(u.id)
                .fetch_one(&a.db)
                .await?;
            sec::password(&a, string(&b, "current", 200)?, Some(stored)).await?;
            let hash = sec::password(&a, string(&b, "password", 200)?, None).await?;
            let mut tx = a.db.begin().await?;
            sqlx::query("UPDATE users SET password=? WHERE id=?")
                .bind(hash)
                .bind(u.id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM sessions WHERE user_id=? AND hash<>?")
                .bind(u.id)
                .bind(&u.hash)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            a.audit(u.id, "password_changed", u.id).await?;
            Ok(response(json!({"ok":true})))
        }
        ("GET", "/api/state") => {
            let data: String =
                sqlx::query_scalar("SELECT data FROM profiles WHERE id=? AND user_id=?")
                    .bind(u.profile)
                    .bind(u.id)
                    .fetch_one(&a.db)
                    .await?;
            Ok(response(serde_json::from_str(&data).unwrap_or(json!({}))))
        }
        ("PATCH", "/api/state") => {
            let mut tx = a.db.begin().await?; // Serialize profile updates with a write lock to prevent lost progress/library updates.
            sqlx::query("UPDATE profiles SET data=data WHERE id=? AND user_id=?")
                .bind(u.profile)
                .bind(u.id)
                .execute(&mut *tx)
                .await?;
            let old: String =
                sqlx::query_scalar("SELECT data FROM profiles WHERE id=? AND user_id=?")
                    .bind(u.profile)
                    .bind(u.id)
                    .fetch_one(&mut *tx)
                    .await?;
            let mut data: Value = serde_json::from_str(&old).unwrap_or(json!({}));
            if data.as_object().is_none() {
                data = json!({});
            }
            if let Some(items) = b.get("library") {
                if !items.is_array() || items.as_array().unwrap().len() > 2000 {
                    return Err(bad("Library must be an array of up to 2000 titles"));
                }
                data["library"] = items.clone();
            }
            if let Some(v) = b.get("preferences") {
                if !v.is_object() || v.to_string().len() > 8192 {
                    return Err(bad("Invalid preferences"));
                }
                data["preferences"] = v.clone();
            }
            if let Some(p) = b.get("progress") {
                let id = string(p, "id", 300)?;
                let pos = p["position"].as_f64().ok_or(bad("Position required"))?;
                let duration = p["duration"].as_f64().ok_or(bad("Duration required"))?;
                if !pos.is_finite() || !duration.is_finite() || pos < 0.0 || duration < 0.0 {
                    return Err(bad("Invalid progress"));
                }
                if !data["progress"].is_object() {
                    data["progress"] = json!({});
                }
                data["progress"][&id] = json!({"position":pos,"duration":duration,"complete":p["complete"].as_bool().unwrap_or(false),"title":up::clean(p["title"].as_str().unwrap_or("Title")),"parentId":p["parentId"].as_str().map(up::clean),"updated":now()});
                let map = data["progress"].as_object_mut().unwrap();
                if map.len() > 2000 {
                    let oldest = map
                        .iter()
                        .min_by_key(|(_, v)| v["updated"].as_i64().unwrap_or(0))
                        .map(|(k, _)| k.clone())
                        .unwrap();
                    map.remove(&oldest);
                }
            }
            let serialized = data.to_string();
            if serialized.len() > 1024 * 1024 {
                return Err(bad("Profile data limit exceeded"));
            }
            sqlx::query("UPDATE profiles SET data=? WHERE id=? AND user_id=?")
                .bind(serialized)
                .bind(u.profile)
                .bind(u.id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            Ok(response(json!({"ok":true})))
        }
        ("POST", "/api/profiles") => {
            let name = string(&b, "name", 80)?;
            let mut tx = a.db.begin().await?;
            sqlx::query("UPDATE users SET name=name WHERE id=?")
                .bind(u.id)
                .execute(&mut *tx)
                .await?;
            let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM profiles WHERE user_id=?")
                .bind(u.id)
                .fetch_one(&mut *tx)
                .await?;
            if n >= 8 {
                return Err(bad("Maximum eight profiles"));
            }
            sqlx::query("INSERT INTO profiles(user_id,name) VALUES(?,?)")
                .bind(u.id)
                .bind(name)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            Ok(response(json!({"ok":true})))
        }
        ("PUT", "/api/profile") => {
            let id = integer(&b, "id")?;
            let n: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM profiles WHERE id=? AND user_id=?")
                    .bind(id)
                    .bind(u.id)
                    .fetch_one(&a.db)
                    .await?;
            if n != 1 {
                return Err(Error(StatusCode::FORBIDDEN, "Profile not owned by account"));
            }
            sqlx::query("UPDATE sessions SET profile_id=? WHERE hash=?")
                .bind(id)
                .bind(&u.hash)
                .execute(&a.db)
                .await?;
            sqlx::query("DELETE FROM playback WHERE session=?")
                .bind(&u.hash)
                .execute(&a.db)
                .await?;
            Ok(response(json!({"ok":true})))
        }
        ("POST", "/api/playback") => {
            if b["active"] == false {
                sqlx::query("DELETE FROM playback WHERE session=?")
                    .bind(&u.hash)
                    .execute(&a.db)
                    .await?;
            } else {
                sqlx::query("INSERT INTO playback VALUES(?,?,?,?) ON CONFLICT(session) DO UPDATE SET profile=excluded.profile,title=excluded.title,updated=excluded.updated").bind(&u.hash).bind(u.profile).bind(up::clean(&string(&b,"title",300)?)).bind(now()).execute(&a.db).await?;
            }
            Ok(response(json!({"ok":true})))
        }
        ("GET", "/api/sessions") => sessions(&a, &u, false).await,
        ("DELETE", "/api/sessions") => {
            let hash = string(&b, "id", 100)?;
            sqlx::query("DELETE FROM sessions WHERE hash=? AND user_id=?")
                .bind(hash)
                .bind(u.id)
                .execute(&a.db)
                .await?;
            Ok(response(json!({"ok":true})))
        }
        ("GET", "/api/addon/manifest.json") => {
            let c = a.config.read().await;
            Ok(response(
                c.as_ref()
                    .map(|c| up::manifest(&c.manifest))
                    .unwrap_or(Value::Null),
            ))
        }
        ("GET", "/api/artwork") => {
            let q: std::collections::HashMap<String, String> =
                url::form_urlencoded::parse(query.as_bytes())
                    .into_owned()
                    .collect();
            let kind = q.get("type").map(String::as_str).unwrap_or("");
            let id = q.get("id").map(String::as_str).unwrap_or("");
            if id.len() > 300 {
                return Err(bad("Invalid artwork id"));
            }
            let m = up::resource(&a, &u, "meta", kind, id, "").await?;
            let poster = m["meta"]["poster"]
                .as_str()
                .ok_or(Error(StatusCode::NOT_FOUND, "Artwork unavailable"))?;
            if !poster.starts_with("/api/media/") {
                return Err(bad("Invalid artwork link"));
            }
            Ok(axum::response::Redirect::temporary(poster).into_response())
        }
        ("GET", "/api/resource") => {
            let q: std::collections::HashMap<String, String> =
                url::form_urlencoded::parse(query.as_bytes())
                    .into_owned()
                    .collect();
            let get = |k| q.get(k).map(String::as_str).unwrap_or("");
            if get("id").len() > 300 || get("search").len() > 300 {
                return Err(bad("Resource argument too long"));
            }
            let mut extras = vec![];
            for k in ["search", "genre", "skip"] {
                if let Some(v) = q.get(k) {
                    if v.len() > 300 {
                        return Err(bad("Resource argument too long"));
                    }
                    extras.push(format!(
                        "{k}={}",
                        url::form_urlencoded::byte_serialize(v.as_bytes())
                            .collect::<String>()
                            .replace('+', "%20")
                    ));
                }
            }
            let v = up::resource(
                &a,
                &u,
                get("resource"),
                get("type"),
                get("id"),
                &extras.join("&"),
            )
            .await?;
            Ok(response(v))
        }
        _ if path.starts_with("/api/admin/") => {
            admin(&u)?;
            if let Some(result) = crate::admin::handle(&a, &u, &method, &path, &b).await {
                return result;
            }
            admin_api(&a, &u, &method, &path, b).await
        }
        _ => Err(Error(StatusCode::NOT_FOUND, "API route not found")),
    }
}
async fn sessions(a: &App, u: &sec::User, all: bool) -> Result<Response> {
    let rows=sqlx::query("SELECT s.*,u.name FROM sessions s JOIN users u ON s.user_id=u.id WHERE (? OR user_id=?) AND expires>? AND seen>? ORDER BY seen DESC").bind(all).bind(u.id).bind(now()).bind(now()-7*86400).fetch_all(&a.db).await?;
    Ok(response(json!(rows.iter().map(|r|json!({"id":r.get::<String,_>("hash"),"user":r.get::<String,_>("name"),"user_id":r.get::<i64,_>("user_id"),"device":r.get::<String,_>("device"),"seen":r.get::<i64,_>("seen"),"created":r.get::<i64,_>("created"),"expires":r.get::<i64,_>("expires"),"current":r.get::<String,_>("hash")==u.hash})).collect::<Vec<_>>())))
}
async fn admin_api(a: &App, u: &sec::User, method: &str, path: &str, b: Value) -> Result<Response> {
    match (method, path) {
        ("GET", "/api/admin/users") => {
            let rows = sqlx::query("SELECT id,name,admin,suspended,created FROM users ORDER BY id")
                .fetch_all(&a.db)
                .await?;
            Ok(response(json!(rows.iter().map(|r|json!({"id":r.get::<i64,_>("id"),"name":r.get::<String,_>("name"),"admin":r.get::<i64,_>("admin")==1,"suspended":r.get::<i64,_>("suspended")==1,"created":r.get::<i64,_>("created")})).collect::<Vec<_>>())))
        }
        ("POST", "/api/admin/users") => {
            let name = string(&b, "name", 80)?;
            let pw = if let Some(v) = b["password"].as_str() {
                v.into()
            } else {
                sec::token()
            };
            let hash = sec::password(a, pw, None).await?;
            let mut tx = a.db.begin().await?;
            let id = sqlx::query("INSERT INTO users(name,password,created) VALUES(?,?,?)")
                .bind(&name)
                .bind(hash)
                .bind(now())
                .execute(&mut *tx)
                .await?
                .last_insert_rowid();
            sqlx::query("INSERT INTO profiles(user_id,name) VALUES(?,?)")
                .bind(id)
                .bind(name)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            a.audit(u.id, "user_created", id).await?;
            Ok(response(json!({"id":id})))
        }
        ("PATCH", "/api/admin/users") => {
            let id = integer(&b, "id")?;
            if id == u.id {
                return Err(bad("Cannot suspend or demote your current administrator"));
            }
            let mut tx = a.db.begin().await?;
            sqlx::query("UPDATE users SET suspended=?,admin=? WHERE id=?")
                .bind(b["suspended"].as_bool().unwrap_or(false))
                .bind(b["admin"].as_bool().unwrap_or(false))
                .bind(id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM sessions WHERE user_id=?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            require_active_admin(&mut tx).await?;
            tx.commit().await?;
            a.audit(u.id, "user_access_changed", id).await?;
            Ok(response(json!({"ok":true})))
        }
        ("DELETE", "/api/admin/users") => {
            let id = integer(&b, "id")?;
            if id == u.id {
                return Err(bad("Cannot delete your current administrator"));
            }
            let mut tx = a.db.begin().await?;
            sqlx::query("DELETE FROM users WHERE id=?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            require_active_admin(&mut tx).await?;
            tx.commit().await?;
            a.audit(u.id, "user_deleted", id).await?;
            Ok(response(json!({"ok":true})))
        }
        ("POST", "/api/admin/invites") => {
            let id = integer(&b, "id")?;
            let token = sec::token();
            let mut tx = a.db.begin().await?;
            let exists: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM users WHERE id=? AND suspended=0 AND admin=0",
            )
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
            if exists != 1 {
                return Err(bad("Invite requires an active non-administrator account"));
            }
            sqlx::query("DELETE FROM invites WHERE user_id=? OR expires<?")
                .bind(id)
                .bind(now())
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO invites(hash,user_id,expires) VALUES(?,?,?)")
                .bind(sec::digest(&token))
                .bind(id)
                .bind(now() + 86400)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            a.audit(u.id, "invite_created", id).await?;
            Ok(response(
                json!({"url":format!("{}/#join={token}",a.origin),"expires":now()+86400}),
            ))
        }
        ("DELETE", "/api/admin/invites") => {
            let id = integer(&b, "id")?;
            sqlx::query("DELETE FROM invites WHERE user_id=?")
                .bind(id)
                .execute(&a.db)
                .await?;
            a.audit(u.id, "invites_revoked", id).await?;
            Ok(response(json!({"ok":true})))
        }
        ("GET", "/api/admin/sessions") => sessions(a, u, true).await,
        ("DELETE", "/api/admin/sessions") => {
            let id = string(&b, "id", 100)?;
            sqlx::query("DELETE FROM sessions WHERE hash=?")
                .bind(id)
                .execute(&a.db)
                .await?;
            a.audit(u.id, "session_revoked", 0).await?;
            Ok(response(json!({"ok":true})))
        }
        ("GET", "/api/admin/manifest") => {
            let c = a.config.read().await;
            Ok(response(c.as_ref().map(|c|json!({"configured":true,"name":up::clean(c.manifest["name"].as_str().unwrap_or("Addon")),"direct_origins":c.direct_origins,"capabilities":up::manifest(&c.manifest)})).unwrap_or(json!({"configured":false}))))
        }
        ("POST", "/api/admin/manifest/test") | ("PUT", "/api/admin/manifest") => {
            sec::limit(a, "manifest-tests".into(), 10).await?;
            let save = method == "PUT";
            let result = up::configure(a, &b, save).await?;
            if save {
                a.audit(u.id, "manifest_changed", 0).await?;
            }
            Ok(response(result))
        }
        ("GET", "/api/admin/logs") => {
            let rows = sqlx::query("SELECT * FROM audit ORDER BY id DESC LIMIT 200")
                .fetch_all(&a.db)
                .await?;
            Ok(response(json!(rows.iter().map(|r|json!({"actor":r.get::<i64,_>("actor"),"event":r.get::<String,_>("event"),"target":r.get::<i64,_>("target"),"at":r.get::<i64,_>("at")})).collect::<Vec<_>>())))
        }
        ("GET", "/api/admin/health") => {
            let db: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
                .fetch_one(&a.db)
                .await?;
            let rows=sqlx::query("SELECT p.title,p.updated,u.name FROM playback p JOIN sessions s ON p.session=s.hash JOIN users u ON u.id=s.user_id WHERE p.updated>? AND u.suspended=0 AND s.expires>?").bind(now()-45).bind(now()).fetch_all(&a.db).await?;
            let plays=rows.iter().map(|r|json!({"title":r.get::<String,_>("title"),"updated":r.get::<i64,_>("updated"),"user":r.get::<String,_>("name")})).collect::<Vec<_>>();
            let metrics=tokio::task::spawn_blocking(||{let mut system=sysinfo::System::new();system.refresh_memory();json!({"memory_used_bytes":system.used_memory(),"memory_total_bytes":system.total_memory(),"cpu_count":std::thread::available_parallelism().map(|n|n.get()).unwrap_or(1),"load_average":sysinfo::System::load_average().one})}).await.map_err(|_|bad("Monitoring failed"))?;
            let size = tokio::fs::metadata(a.data.join("nuvio.db"))
                .await
                .map(|m| m.len())
                .unwrap_or(0);
            Ok(response(
                json!({"ok":true,"users":db,"uptime_seconds":a.started.elapsed().as_secs(),"database_bytes":size,"cache_entries":a.cache.entry_count(),"image_cache_entries":a.images.entry_count(),"image_cache_bytes":a.images.weighted_size(),"upstream_slots_available":a.upstream.available_permits(),"host":metrics,"playback":plays}),
            ))
        }
        ("POST", "/api/admin/backup") => backup(a, u, &b, false).await,
        ("POST", "/api/admin/restore") => backup(a, u, &b, true).await,
        _ => Err(Error(StatusCode::NOT_FOUND, "Admin route not found")),
    }
}
async fn backup(a: &App, u: &sec::User, b: &Value, restore: bool) -> Result<Response> {
    sec::limit(a, "backup-operations".into(), 3).await?;
    let pw = string(b, "password", 200)?;
    let stored: String = sqlx::query_scalar("SELECT password FROM users WHERE id=?")
        .bind(u.id)
        .fetch_one(&a.db)
        .await?;
    sec::password(a, pw, Some(stored)).await?;
    let pass = string(b, "passphrase", 200)?;
    if pass.len() < 16 {
        return Err(bad("Backup passphrase must be at least 16 bytes"));
    }
    let salt = if restore {
        string(b, "salt", 64)?
    } else {
        sec::token()[..32].to_owned()
    };
    let salt_bytes = hex::decode(&salt).map_err(|_| bad("Invalid backup salt"))?;
    if salt_bytes.len() != 16 {
        return Err(bad("Invalid backup salt"));
    }
    let _permit = a
        .hashing
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| bad("Unavailable"))?;
    let key = tokio::task::spawn_blocking(move || {
        let mut k = [0u8; 32];
        argon2::Argon2::default()
            .hash_password_into(pass.as_bytes(), &salt_bytes, &mut k)
            .map_err(|_| bad("Backup key derivation failed"))?;
        Ok::<_, Error>(k)
    })
    .await
    .map_err(|_| bad("Backup derivation failed"))??;
    let tables = ["users", "profiles", "settings"];
    if !restore {
        let mut tx = a.db.begin().await?;
        let users = sqlx::query("SELECT * FROM users ORDER BY id")
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .map(|r| {
                json!([
                    r.get::<i64, _>("id"),
                    r.get::<String, _>("name"),
                    r.get::<String, _>("password"),
                    r.get::<i64, _>("admin"),
                    r.get::<i64, _>("suspended"),
                    r.get::<i64, _>("created")
                ])
            })
            .collect::<Vec<_>>();
        let profiles = sqlx::query("SELECT * FROM profiles ORDER BY id")
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .map(|r| {
                json!([
                    r.get::<i64, _>("id"),
                    r.get::<i64, _>("user_id"),
                    r.get::<String, _>("name"),
                    r.get::<String, _>("data")
                ])
            })
            .collect::<Vec<_>>();
        let settings = sqlx::query("SELECT * FROM settings WHERE key='manifest'")
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .map(|r| {
                let value: String = r.get("value");
                let plain = sec::decrypt(&a.key, &value)?;
                Ok(json!([
                    "manifest",
                    String::from_utf8(plain).map_err(|_| bad("Invalid config"))?
                ]))
            })
            .collect::<Result<Vec<_>>>()?;
        tx.commit().await?;
        let data = json!({"version":1,"users":users,"profiles":profiles,"settings":settings});
        let plain = data.to_string();
        if plain.len() > 6 * 1024 * 1024 {
            return Err(bad("Backup exceeds 6 MiB portable backup limit"));
        }
        let blob = sec::encrypt(&key, plain.as_bytes())?;
        a.audit(u.id, "backup_created", 0).await?;
        return Ok(response(json!({"version":1,"salt":salt,"blob":blob})));
    }
    let blob = string(b, "blob", 10 * 1024 * 1024)?;
    let plain = sec::decrypt(&key, &blob)?;
    let data: Value = serde_json::from_slice(&plain).map_err(|_| bad("Invalid backup"))?;
    if data["version"] != 1 {
        return Err(bad("Unsupported backup version"));
    }
    for t in tables {
        if !data[t].is_array() {
            return Err(bad("Invalid backup tables"));
        }
    }
    if !data["users"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r[3] == 1 && r[4] == 0)
    {
        return Err(bad("Backup must have an active administrator"));
    }
    let mut new_config = None;
    for row in data["settings"].as_array().unwrap() {
        if row[0] == "manifest" {
            let config: up::Config =
                serde_json::from_str(row[1].as_str().ok_or(bad("Invalid backup configuration"))?)
                    .map_err(|_| bad("Invalid backup configuration"))?;
            up::url(&config.url)?;
            up::validate(&config.manifest)?;
            new_config = Some(config);
        }
    }
    let mut config_lock = a.config.write().await;
    let mut tx = a.db.begin().await?;
    for statement in [
        "DELETE FROM playback",
        "DELETE FROM sessions",
        "DELETE FROM invites",
        "DELETE FROM profiles",
        "DELETE FROM users",
        "DELETE FROM settings",
    ] {
        sqlx::query(statement).execute(&mut *tx).await?;
    }
    for r in data["users"].as_array().unwrap() {
        let name = r[1].as_str().ok_or(bad("Invalid user"))?;
        let hash = r[2].as_str().ok_or(bad("Invalid password hash"))?;
        if name.len() > 80 || !hash.starts_with("$argon2id$") {
            return Err(bad("Invalid backup user"));
        }
        sqlx::query("INSERT INTO users VALUES(?,?,?,?,?,?)")
            .bind(r[0].as_i64().ok_or(bad("Invalid id"))?)
            .bind(name)
            .bind(hash)
            .bind(r[3].as_i64().ok_or(bad("Invalid role"))?)
            .bind(r[4].as_i64().ok_or(bad("Invalid suspension"))?)
            .bind(r[5].as_i64().ok_or(bad("Invalid date"))?)
            .execute(&mut *tx)
            .await?;
    }
    for r in data["profiles"].as_array().unwrap() {
        let state = r[3].as_str().ok_or(bad("Invalid profile"))?;
        let _: Value = serde_json::from_str(state).map_err(|_| bad("Invalid profile state"))?;
        sqlx::query("INSERT INTO profiles VALUES(?,?,?,?)")
            .bind(r[0].as_i64().ok_or(bad("Invalid profile id"))?)
            .bind(r[1].as_i64().ok_or(bad("Invalid owner"))?)
            .bind(r[2].as_str().ok_or(bad("Invalid profile name"))?)
            .bind(state)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(c) = &mut new_config {
        c.revision = sec::token();
        let blob = sec::encrypt(&a.key, &serde_json::to_vec(c).unwrap())?;
        sqlx::query("INSERT INTO settings VALUES('manifest',?)")
            .bind(blob)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    *config_lock = new_config;
    a.cache.invalidate_all();
    a.tickets.invalidate_all();
    a.audit(u.id, "backup_restored_sessions_revoked", 0).await?;
    Ok(response(json!({"ok":true,"sign_in_required":true})))
}

async fn require_active_admin(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<()> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE admin=1 AND suspended=0")
        .fetch_one(&mut **tx)
        .await?;
    if count == 0 {
        return Err(Error(
            StatusCode::CONFLICT,
            "At least one active administrator must remain",
        ));
    }
    Ok(())
}
