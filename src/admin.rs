use crate::security::{self as sec, User};
use crate::*;
use sqlx::Row;
fn text(b: &Value, k: &str, max: usize) -> Result<String> {
    let s = b[k].as_str().unwrap_or("").trim();
    if s.is_empty() || s.len() > max {
        return Err(bad("Required text is empty or too long"));
    }
    Ok(s.into())
}
fn id(b: &Value, k: &str) -> Result<i64> {
    b[k].as_i64().ok_or(bad("Account/profile ID required"))
}
fn reply(v: Value) -> Response {
    axum::Json(v).into_response()
}
pub async fn handle(
    a: &App,
    u: &User,
    method: &str,
    path: &str,
    b: &Value,
) -> Option<Result<Response>> {
    if !matches!(
        (method, path),
        ("GET", "/api/admin/users")
            | ("PATCH", "/api/admin/users")
            | ("POST", "/api/admin/reset-password")
            | ("GET", "/api/admin/invites")
            | ("POST", "/api/admin/invites")
            | ("DELETE", "/api/admin/invites")
            | ("GET", "/api/admin/profiles")
            | ("POST", "/api/admin/profiles")
            | ("PATCH", "/api/admin/profiles")
            | ("DELETE", "/api/admin/profiles")
            | ("GET", "/api/admin/settings")
    ) {
        return None;
    }
    Some(run(a, u, method, path, b).await)
}
async fn run(a: &App, u: &User, method: &str, path: &str, b: &Value) -> Result<Response> {
    match (method, path) {
        ("GET", "/api/admin/users") => {
            let rows=sqlx::query("SELECT u.*, (SELECT COUNT(*) FROM profiles p WHERE p.user_id=u.id) AS profiles,(SELECT COUNT(*) FROM sessions s WHERE s.user_id=u.id AND s.expires>unixepoch() AND s.seen>unixepoch()-604800) AS devices,(SELECT MAX(seen) FROM sessions s WHERE s.user_id=u.id) AS last_seen FROM users u ORDER BY u.id").fetch_all(&a.db).await?;
            Ok(reply(json!(rows.iter().map(|r|json!({"id":r.get::<i64,_>("id"),"name":r.get::<String,_>("name"),"admin":r.get::<i64,_>("admin")==1,"suspended":r.get::<i64,_>("suspended")==1,"created":r.get::<i64,_>("created"),"profiles":r.get::<i64,_>("profiles"),"devices":r.get::<i64,_>("devices"),"last_seen":r.get::<Option<i64>,_>("last_seen")})).collect::<Vec<_>>())))
        }
        ("PATCH", "/api/admin/users") => {
            let target = id(b, "id")?;
            let mut tx = a.db.begin().await?;
            sqlx::query("UPDATE users SET name=name WHERE id=?")
                .bind(target)
                .execute(&mut *tx)
                .await?;
            let row = sqlx::query("SELECT * FROM users WHERE id=?")
                .bind(target)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(bad("Account not found"))?;
            let role = b["admin"]
                .as_bool()
                .unwrap_or(row.get::<i64, _>("admin") == 1);
            let suspended = b["suspended"]
                .as_bool()
                .unwrap_or(row.get::<i64, _>("suspended") == 1);
            if target == u.id && (!role || suspended) {
                return Err(bad("Cannot remove your own administrator access"));
            }
            let name = if b.get("name").is_some() {
                text(b, "name", 80)?
            } else {
                row.get("name")
            };
            sqlx::query("UPDATE users SET name=?,admin=?,suspended=? WHERE id=?")
                .bind(name)
                .bind(role)
                .bind(suspended)
                .bind(target)
                .execute(&mut *tx)
                .await?;
            let n: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE admin=1 AND suspended=0")
                    .fetch_one(&mut *tx)
                    .await?;
            if n == 0 {
                return Err(bad("At least one active administrator must remain"));
            }
            if role || suspended {
                sqlx::query("UPDATE invites SET revoked=?,token_enc=NULL WHERE user_id=? AND redeemed IS NULL").bind(now()).bind(target).execute(&mut *tx).await?;
            }
            if role != (row.get::<i64, _>("admin") == 1) || suspended {
                sqlx::query("DELETE FROM sessions WHERE user_id=?")
                    .bind(target)
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await?;
            a.audit(u.id, "user_updated", target).await?;
            Ok(reply(json!({"ok":true})))
        }
        ("POST", "/api/admin/reset-password") => {
            let target = id(b, "id")?;
            if target == u.id {
                return Err(bad(
                    "Use the personal change-password form for your own password",
                ));
            }
            let hash = sec::password(a, text(b, "password", 200)?, None).await?;
            let mut tx = a.db.begin().await?;
            let n = sqlx::query("UPDATE users SET password=? WHERE id=?")
                .bind(hash)
                .bind(target)
                .execute(&mut *tx)
                .await?;
            if n.rows_affected() != 1 {
                return Err(bad("Account not found"));
            }
            sqlx::query("DELETE FROM sessions WHERE user_id=?")
                .bind(target)
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "UPDATE invites SET revoked=?,token_enc=NULL WHERE user_id=? AND redeemed IS NULL",
            )
            .bind(now())
            .bind(target)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            a.audit(u.id, "password_reset", target).await?;
            Ok(reply(json!({"ok":true})))
        }
        ("GET", "/api/admin/invites") => {
            let rows=sqlx::query("SELECT i.*,u.name FROM invites i JOIN users u ON u.id=i.user_id ORDER BY i.created DESC LIMIT 500").fetch_all(&a.db).await?;
            let mut out = vec![];
            for r in rows {
                let redeemed: Option<i64> = r.get("redeemed");
                let revoked: Option<i64> = r.get("revoked");
                let expires: i64 = r.get("expires");
                let status = if redeemed.is_some() {
                    "redeemed"
                } else if revoked.is_some() {
                    "revoked"
                } else if expires <= now() {
                    "expired"
                } else {
                    "unused"
                };
                let link = if status == "unused" {
                    r.get::<Option<String>, _>("token_enc")
                        .map(|s| {
                            sec::decrypt(&a.key, &s).and_then(|v| {
                                String::from_utf8(v).map_err(|_| bad("Invalid invitation"))
                            })
                        })
                        .transpose()?
                        .map(|t| format!("{}/#join={t}", a.origin))
                } else {
                    None
                };
                out.push(json!({"id":r.get::<String,_>("hash"),"user_id":r.get::<i64,_>("user_id"),"user":r.get::<String,_>("name"),"created":r.get::<i64,_>("created"),"expires":expires,"redeemed":redeemed,"status":status,"url":link}));
            }
            Ok(reply(json!(out)))
        }
        ("POST", "/api/admin/invites") => {
            let target = id(b, "id")?;
            let hours = b["hours"].as_i64().unwrap_or(24);
            if !(1..=720).contains(&hours) {
                return Err(bad("Invitation lifetime must be 1–720 hours"));
            }
            let token = sec::token();
            let hash = sec::digest(&token);
            let mut tx = a.db.begin().await?;
            let n: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM users WHERE id=? AND admin=0 AND suspended=0",
            )
            .bind(target)
            .fetch_one(&mut *tx)
            .await?;
            if n != 1 {
                return Err(bad("Invites require an active viewer account"));
            }
            sqlx::query("UPDATE invites SET revoked=?,token_enc=NULL WHERE user_id=? AND redeemed IS NULL AND revoked IS NULL").bind(now()).bind(target).execute(&mut *tx).await?;
            sqlx::query(
                "INSERT INTO invites(hash,user_id,expires,created,token_enc) VALUES(?,?,?,?,?)",
            )
            .bind(&hash)
            .bind(target)
            .bind(now() + hours * 3600)
            .bind(now())
            .bind(sec::encrypt(&a.key, token.as_bytes())?)
            .execute(&mut *tx)
            .await?;
            sqlx::query("DELETE FROM invites WHERE created>0 AND created<? AND expires<?")
                .bind(now() - 180 * 86400)
                .bind(now())
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            a.audit(u.id, "invite_created", target).await?;
            Ok(reply(
                json!({"id":hash,"url":format!("{}/#join={token}",a.origin),"expires":now()+hours*3600}),
            ))
        }
        ("DELETE", "/api/admin/invites") => {
            if let Some(hash) = b["invite"].as_str() {
                sqlx::query(
                    "UPDATE invites SET revoked=?,token_enc=NULL WHERE hash=? AND redeemed IS NULL",
                )
                .bind(now())
                .bind(hash)
                .execute(&a.db)
                .await?;
            } else {
                sqlx::query("UPDATE invites SET revoked=?,token_enc=NULL WHERE user_id=? AND redeemed IS NULL").bind(now()).bind(id(b,"id")?).execute(&a.db).await?;
            }
            a.audit(u.id, "invite_revoked", b["id"].as_i64().unwrap_or(0))
                .await?;
            Ok(reply(json!({"ok":true})))
        }
        ("GET", "/api/admin/profiles") => {
            let rows=sqlx::query("SELECT p.id,p.user_id,p.name,u.name AS owner FROM profiles p JOIN users u ON u.id=p.user_id ORDER BY p.user_id,p.id").fetch_all(&a.db).await?;
            Ok(reply(json!(rows.iter().map(|r|json!({"id":r.get::<i64,_>("id"),"user_id":r.get::<i64,_>("user_id"),"name":r.get::<String,_>("name"),"owner":r.get::<String,_>("owner")})).collect::<Vec<_>>())))
        }
        ("POST", "/api/admin/profiles") => {
            let owner = id(b, "user_id")?;
            let name = text(b, "name", 80)?;
            let mut tx = a.db.begin().await?;
            sqlx::query("UPDATE users SET name=name WHERE id=?")
                .bind(owner)
                .execute(&mut *tx)
                .await?;
            let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM profiles WHERE user_id=?")
                .bind(owner)
                .fetch_one(&mut *tx)
                .await?;
            if n >= 8 {
                return Err(bad("Maximum eight profiles per account"));
            }
            let id = sqlx::query("INSERT INTO profiles(user_id,name) VALUES(?,?)")
                .bind(owner)
                .bind(name)
                .execute(&mut *tx)
                .await?
                .last_insert_rowid();
            tx.commit().await?;
            a.audit(u.id, "profile_created", owner).await?;
            Ok(reply(json!({"id":id})))
        }
        ("PATCH", "/api/admin/profiles") => {
            let target = id(b, "id")?;
            sqlx::query("UPDATE profiles SET name=? WHERE id=?")
                .bind(text(b, "name", 80)?)
                .bind(target)
                .execute(&a.db)
                .await?;
            a.audit(u.id, "profile_renamed", target).await?;
            Ok(reply(json!({"ok":true})))
        }
        ("DELETE", "/api/admin/profiles") => {
            let target = id(b, "id")?;
            let mut tx = a.db.begin().await?;
            sqlx::query("UPDATE profiles SET name=name WHERE id=?")
                .bind(target)
                .execute(&mut *tx)
                .await?;
            let owner: i64 = sqlx::query_scalar("SELECT user_id FROM profiles WHERE id=?")
                .bind(target)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(bad("Profile not found"))?;
            let replacement: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM profiles WHERE user_id=? AND id<>? ORDER BY id LIMIT 1",
            )
            .bind(owner)
            .bind(target)
            .fetch_optional(&mut *tx)
            .await?;
            let replacement = replacement.ok_or(bad("Keep at least one profile per account"))?;
            sqlx::query("UPDATE sessions SET profile_id=? WHERE profile_id=?")
                .bind(replacement)
                .bind(target)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM profiles WHERE id=?")
                .bind(target)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            a.audit(u.id, "profile_deleted", owner).await?;
            Ok(reply(json!({"ok":true})))
        }
        ("GET", "/api/admin/settings") => Ok(reply(
            json!({"public_origin":a.origin,"admin_origin":a.admin_origin,"schema_version":2,"database":"SQLite WAL","session_days":30,"idle_days":7,"upstream_concurrency":8,"cache_mib":16,"image_cache_mib":8}),
        )),
        _ => Err(bad("Unsupported administration operation")),
    }
}
