use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use tempfile::TempDir;
use tower::ServiceExt;
struct Harness {
    a: App,
    _dir: TempDir,
}
impl Harness {
    async fn new() -> Self {
        let d = tempfile::tempdir().unwrap();
        let a = App::open(
            d.path().to_owned(),
            [7; 32],
            "https://nuvio.test".into(),
            "setup-token-012345678901234567890123".into(),
        )
        .await
        .unwrap();
        Self { a, _dir: d }
    }
    async fn call(
        &self,
        method: &str,
        path: &str,
        body: Value,
        cookie: &str,
        csrf: &str,
    ) -> (StatusCode, Value, String) {
        let login_admin = path == "/api/auth/login"
            && sqlx::query_scalar::<_, i64>("SELECT admin FROM users WHERE name=?")
                .bind(body["name"].as_str().unwrap_or(""))
                .fetch_optional(&self.a.db)
                .await
                .unwrap()
                .unwrap_or(0)
                == 1;
        let admin_site =
            cookie.starts_with("nuvio_admin=") || path == "/api/auth/setup" || login_admin;
        let origin = if admin_site {
            &self.a.admin_origin
        } else {
            &self.a.origin
        };
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("host", url::Url::parse(origin).unwrap().authority())
            .header("origin", origin)
            .header("content-type", "application/json")
            .header("user-agent", "Integration browser")
            .header("cookie", cookie)
            .header("x-csrf-token", csrf)
            .header("x-setup-token", &self.a.setup);
        if method == "GET" {
            b = b.header("accept", "application/json");
        }
        let r = router(self.a.clone())
            .oneshot(b.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = r.status();
        let cookie = r
            .headers()
            .get("set-cookie")
            .map(|h| h.to_str().unwrap().split(';').next().unwrap().to_owned())
            .unwrap_or_default();
        let bytes = to_bytes(r.into_body(), 4 * 1024 * 1024).await.unwrap();
        let value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({"text":String::from_utf8_lossy(&bytes)}));
        (status, value, cookie)
    }
    async fn setup(&self) -> (String, String) {
        let (s, v, c) = self
            .call(
                "POST",
                "/api/auth/setup",
                json!({"name":"Admin","password":"admin-password-123"}),
                "",
                "",
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        (c, v["csrf"].as_str().unwrap().into())
    }
    async fn user(&self, c: &str, csrf: &str, name: &str) -> (i64, String, String) {
        let (s, v, _) = self
            .call(
                "POST",
                "/api/admin/users",
                json!({"name":name,"password":"viewer-password-123"}),
                c,
                csrf,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let id = v["id"].as_i64().unwrap();
        let (s, v, c) = self
            .call(
                "POST",
                "/api/auth/login",
                json!({"name":name,"password":"viewer-password-123"}),
                "",
                "",
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        (id, c, v["csrf"].as_str().unwrap().into())
    }
}
#[tokio::test]
async fn setup_once_cookie_flags_and_csrf() {
    let h = Harness::new().await;
    let (c, csrf) = h.setup().await;
    assert!(c.starts_with("nuvio_admin="));
    let (s, _, _) = h
        .call(
            "POST",
            "/api/auth/setup",
            json!({"name":"Other","password":"admin-password-123"}),
            "",
            "",
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _, _) = h
        .call("POST", "/api/profiles", json!({"name":"New"}), &c, "")
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _, _) = h
        .call("POST", "/api/profiles", json!({"name":"New"}), &c, &csrf)
        .await;
    assert_eq!(s, StatusCode::OK);
    let r = router(h.a.clone())
        .oneshot(
            Request::builder()
                .header("host", "admin.nuvio.test")
                .uri("/api/me")
                .header("cookie", c)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(r.headers().get("content-security-policy").is_some());
}
#[tokio::test]
async fn origin_checks_and_secure_cookie() {
    let h = Harness::new().await;
    let r = router(h.a.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/setup")
                .header("host", "admin.nuvio.test")
                .header("origin", "https://evil.test")
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
    let r = router(h.a.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/setup")
                .header("host", "admin.nuvio.test")
                .header("origin", &h.a.admin_origin)
                .header("content-type", "application/json")
                .header("x-setup-token", &h.a.setup)
                .body(Body::from(
                    json!({"name":"Admin","password":"admin-password-123"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let cookie = r.headers()["set-cookie"].to_str().unwrap();
    for flag in ["HttpOnly", "Secure", "SameSite=Strict"] {
        assert!(cookie.contains(flag));
    }
}
#[tokio::test]
async fn multiuser_and_profile_isolation_persistence() {
    let h = Harness::new().await;
    let (c, csrf) = h.setup().await;
    let (_, v, vc) = h.user(&c, &csrf, "Viewer").await;
    assert_eq!(h.call("PATCH","/api/state",json!({"library":[{"id":"tt1","name":"Saved"}],"preferences":{"language":"fr"},"progress":{"id":"movie:tt1","title":"Saved","position":65,"duration":300,"complete":false}}),&c,&csrf).await.0,StatusCode::OK);
    let (_, state, _) = h.call("GET", "/api/state", json!({}), &v, "").await;
    assert!(state["library"].is_null());
    assert_eq!(
        h.call("GET", "/api/admin/users", json!({}), &v, "").await.0,
        StatusCode::NOT_FOUND
    );
    let (_, me, _) = h.call("GET", "/api/me", json!({}), &c, "").await;
    let foreign = me["profile"].as_i64().unwrap();
    assert_eq!(
        h.call("PUT", "/api/profile", json!({"id":foreign}), &v, &vc)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let reopened = App::open(
        h._dir.path().into(),
        [7; 32],
        h.a.origin.clone(),
        h.a.setup.clone(),
    )
    .await
    .unwrap();
    let h2 = Harness {
        a: reopened,
        _dir: tempfile::tempdir().unwrap(),
    };
    let (_, state, _) = h2.call("GET", "/api/state", json!({}), &c, "").await;
    assert_eq!(state["library"][0]["id"], "tt1");
    assert_eq!(state["preferences"]["language"], "fr");
    assert_eq!(state["progress"]["movie:tt1"]["position"], 65.0);
    h.call("POST", "/api/profiles", json!({"name":"Second"}), &c, &csrf)
        .await;
    let (_, me, _) = h.call("GET", "/api/me", json!({}), &c, "").await;
    let id = me["profiles"][1]["id"].as_i64().unwrap();
    assert_eq!(
        h.call("PUT", "/api/profile", json!({"id":id}), &c, &csrf)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        h.call("GET", "/api/state", json!({}), &c, "").await.1,
        json!({})
    );
}
#[tokio::test]
async fn invitations_one_use_revocation_and_suspension() {
    let h = Harness::new().await;
    let (c, csrf) = h.setup().await;
    let (id, v, _) = h.user(&c, &csrf, "Viewer").await;
    let (_, inv, _) = h
        .call("POST", "/api/admin/invites", json!({"id":id}), &c, &csrf)
        .await;
    let token = inv["url"].as_str().unwrap().split("#join=").nth(1).unwrap();
    let body = json!({"name":"Joined","password":"new-password-123","token":token});
    assert_eq!(
        h.call("POST", "/api/auth/join", body.clone(), "", "")
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        h.call("POST", "/api/auth/join", body, "", "").await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        h.call(
            "PATCH",
            "/api/admin/users",
            json!({"id":id,"suspended":true}),
            &c,
            &csrf
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        h.call("GET", "/api/me", json!({}), &v, "").await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        h.call("DELETE", "/api/admin/users", json!({"id":1}), &c, &csrf)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
}
#[tokio::test]
async fn session_expiry_revocation_password_change() {
    let h = Harness::new().await;
    let (c, csrf) = h.setup().await;
    let (_, v, vc) = h.user(&c, &csrf, "Viewer").await;
    let (_, _, v2) = h
        .call(
            "POST",
            "/api/auth/login",
            json!({"name":"Viewer","password":"viewer-password-123"}),
            "",
            "",
        )
        .await;
    assert_eq!(
        h.call(
            "POST",
            "/api/password",
            json!({"current":"viewer-password-123","password":"updated-password-123"}),
            &v,
            &vc
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        h.call("GET", "/api/me", json!({}), &v2, "").await.0,
        StatusCode::UNAUTHORIZED
    );
    sqlx::query("UPDATE sessions SET expires=0 WHERE hash=?")
        .bind(security::digest(v.split('=').nth(1).unwrap()))
        .execute(&h.a.db)
        .await
        .unwrap();
    assert_eq!(
        h.call("GET", "/api/me", json!({}), &v, "").await.0,
        StatusCode::UNAUTHORIZED
    );
}
#[tokio::test]
async fn auth_rate_limit() {
    let h = Harness::new().await;
    for _ in 0..15 {
        h.call("POST", "/api/auth/login", json!({}), "", "").await;
    }
    assert_eq!(
        h.call("POST", "/api/auth/login", json!({}), "", "").await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
}
#[test]
fn ssrf_and_crypto() {
    for ip in [
        "127.0.0.1",
        "10.0.0.1",
        "169.254.169.254",
        "192.168.1.1",
        "100.100.100.200",
        "0.0.0.0",
        "224.0.0.1",
        "::1",
        "::ffff:127.0.0.1",
        "fc00::1",
        "2001:db8::1",
        "2002:7f00:1::",
    ] {
        assert!(!upstream::public_ip(ip.parse().unwrap()), "{ip}");
    }
    for ip in ["1.1.1.1", "8.8.8.8", "2606:4700:4700::1111"] {
        assert!(upstream::public_ip(ip.parse().unwrap()));
    }
    for url in [
        "http://example.com/manifest.json",
        "https://localhost:8443/manifest.json",
        "file:///etc/passwd",
        "https://x:y@example.com/manifest.json",
        "https://127.0.0.1/manifest.json",
        "https://example.com/#x",
    ] {
        assert!(upstream::url(url).is_err(), "{url}");
    }
    let key = [4; 32];
    let blob = security::encrypt(&key, b"private manifest").unwrap();
    assert!(!blob.contains("private"));
    assert_eq!(security::decrypt(&key, &blob).unwrap(), b"private manifest");
    assert!(security::decrypt(&[5; 32], &blob).is_err());
    assert!(security::decrypt(&key, "AAAA").is_err());
}
#[tokio::test]
async fn backup_restore_atomic_and_portable() {
    let h = Harness::new().await;
    let (c, csrf) = h.setup().await;
    h.user(&c, &csrf, "Viewer").await;
    h.call(
        "PATCH",
        "/api/state",
        json!({"preferences":{"language":"es"}}),
        &c,
        &csrf,
    )
    .await;
    let (s, backup, _) = h
        .call(
            "POST",
            "/api/admin/backup",
            json!({"password":"admin-password-123","passphrase":"backup-passphrase-123"}),
            &c,
            &csrf,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{backup}");
    assert!(!backup.to_string().contains("Viewer"));
    let h2 = Harness::new().await;
    let (c2, csrf2) = h2.setup().await;
    let mut b = backup.clone();
    b["password"] = json!("admin-password-123");
    b["passphrase"] = json!("wrong-passphrase-123");
    assert_eq!(
        h2.call("POST", "/api/admin/restore", b.clone(), &c2, &csrf2)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    b["passphrase"] = json!("backup-passphrase-123");
    let (s, v, _) = h2.call("POST", "/api/admin/restore", b, &c2, &csrf2).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        h2.call("GET", "/api/me", json!({}), &c2, "").await.0,
        StatusCode::UNAUTHORIZED
    );
    let (s, v, c3) = h2
        .call(
            "POST",
            "/api/auth/login",
            json!({"name":"Admin","password":"admin-password-123"}),
            "",
            "",
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        h2.call("GET", "/api/state", json!({}), &c3, "").await.1["preferences"]["language"],
        "es"
    );
}
#[tokio::test]
async fn manifest_privacy_tickets_and_live_changes() {
    let h = Harness::new().await;
    let (c, csrf) = h.setup().await;
    let (_, viewer, _) = h.user(&c, &csrf, "Viewer").await;
    let config = upstream::Config {
        url: "https://example.com/private-secret/manifest.json".into(),
        manifest: json!({"id":"x","name":"Global","version":"1","types":["movie"],"resources":["catalog","stream"],"catalogs":[{"id":"popular","type":"movie"}]}),
        direct_origins: vec![],
        revision: "one".into(),
    };
    *h.a.config.write().await = Some(config.clone());
    let headers = {
        let mut h = axum::http::HeaderMap::new();
        h.insert("host", "admin.nuvio.test".parse().unwrap());
        h.insert("cookie", c.parse().unwrap());
        h
    };
    let user = security::user(&h.a, &headers).await.unwrap();
    let data=upstream::sanitize(&h.a,&user,&config,json!({"streams":[{"name":"Private https://example.com/private-secret","url":"https://example.com/private-secret/video.mp4","behaviorHints":{"proxyHeaders":{"Authorization":"secret"}},"externalUrl":"https://example.com/secret"}]})).await.unwrap();
    let serialized = data.to_string();
    assert!(!serialized.contains("private-secret"));
    assert!(!serialized.contains("behaviorHints"));
    let ticket = data["streams"][0]["url"].as_str().unwrap();
    assert!(ticket.starts_with("/api/media/"));
    assert_eq!(
        h.call("GET", ticket, json!({}), &viewer, "").await.0,
        StatusCode::FORBIDDEN
    );
    let mut changed = config.clone();
    changed.revision = "two".into();
    *h.a.config.write().await = Some(changed);
    assert_eq!(
        h.call("GET", ticket, json!({}), &c, "").await.0,
        StatusCode::FORBIDDEN
    );
    let (s, m, _) = h
        .call("GET", "/api/addon/manifest.json", json!({}), &viewer, "")
        .await;
    assert_eq!(s, StatusCode::OK);
    assert!(!m.to_string().contains("private-secret"));
    assert_eq!(m["id"], "global");
}
#[tokio::test]
async fn playback_monitoring_and_validation() {
    let h = Harness::new().await;
    let (c, csrf) = h.setup().await;
    assert_eq!(
        h.call(
            "POST",
            "/api/playback",
            json!({"active":true,"title":"Movie"}),
            &c,
            &csrf
        )
        .await
        .0,
        StatusCode::OK
    );
    let (s, v, _) = h.call("GET", "/api/admin/health", json!({}), &c, "").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["playback"][0]["title"], "Movie");
    assert_eq!(
        h.call(
            "PATCH",
            "/api/state",
            json!({"library":"invalid"}),
            &c,
            &csrf
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        h.call(
            "GET",
            "/api/resource?resource=stream&type=movie&id=x",
            json!({}),
            &c,
            ""
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}
static MOCK_REQUESTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub async fn mock_upstream(
    u: &url::Url,
    h: Option<&axum::http::HeaderMap>,
) -> Result<reqwest::Response> {
    if u.path().contains("/catalog/") && u.path().contains("search=Test%20Film") {
        MOCK_REQUESTS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    tokio::time::sleep(Duration::from_millis(10)).await;
    let path = u.path();
    let mut status = 200;
    let mut headers = vec![];
    let (ct, body) = if path.ends_with("manifest.json") {
        if path.contains("invalid") {
            ("application/json", b"{}".to_vec())
        } else {
            ("application/json",json!({"id":"mock","name":if path.contains("second"){ "Second manifest"}else{"Mock provider"},"version":"1.0","types":["movie","series"],"resources":["catalog","meta","stream","subtitles"],"catalogs":[{"type":"movie","id":"popular","extra":[{"name":"search"}]}]}).to_string().into_bytes())
        }
    } else if path.contains("/catalog/") {
        ("application/json",json!({"metas":[{"id":"tt1","type":"movie","name":"Fixture film","poster":"https://mock.nuvio.test/image.png"}]}).to_string().into_bytes())
    } else if path.contains("/meta/") {
        (
            "application/json",
            json!({"meta":{"id":"tt1","type":"movie","name":"Fixture film"}})
                .to_string()
                .into_bytes(),
        )
    } else if path.contains("/stream/") {
        ("application/json",json!({"streams":[{"name":"Original","url":"https://mock.nuvio.test/private-account/movie.mp4"},{"name":"Native HLS","url":"https://mock.nuvio.test/private-account/playlist.m3u8"}]}).to_string().into_bytes())
    } else if path.contains("/subtitles/") {
        ("application/json",json!({"subtitles":[{"lang":"en","url":"https://mock.nuvio.test/private-account/sub.srt"}]}).to_string().into_bytes())
    } else if path.ends_with(".png") {
        ("application/octet-stream",base64::Engine::decode(&base64::engine::general_purpose::STANDARD,"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/lT8AAAAASUVORK5CYII=").unwrap())
    } else if path.ends_with(".m3u8") {
        ("application/vnd.apple.mpegurl",b"#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n#EXTINF:10,\nsegment.ts\n#EXT-X-ENDLIST\n".to_vec())
    } else if path.ends_with(".srt") {
        (
            "text/plain",
            b"1\n00:00:01,000 --> 00:00:02,000\nHello\n".to_vec(),
        )
    } else {
        let mut b = b"fixture-video-bytes".to_vec();
        if h.is_some_and(|h| security::header(h, "range") == "bytes=0-3") {
            b = b[..4].to_vec();
            status = 206;
            headers.push(("content-range", "bytes 0-3/19"));
        }
        ("video/mp4", b)
    };
    let mut b = axum::http::Response::builder()
        .status(status)
        .header("content-type", ct)
        .header("content-length", body.len());
    for (k, v) in headers {
        b = b.header(k, v);
    }
    Ok(reqwest::Response::from(b.body(body).unwrap()))
}
#[tokio::test]
async fn complete_mock_provider_flow_cache_dedup_hot_swap_and_relay() {
    let h = Harness::new().await;
    let (c, csrf) = h.setup().await;
    let (_, v, _) = h.user(&c, &csrf, "Viewer").await;
    let (s, r, _) = h
        .call(
            "POST",
            "/api/admin/manifest/test",
            json!({"url":"https://mock.nuvio.test/invalid/manifest.json"}),
            &c,
            &csrf,
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{r}");
    let (s, r, _) = h
        .call(
            "PUT",
            "/api/admin/manifest",
            json!({"url":"https://mock.nuvio.test/private-account/manifest.json"}),
            &c,
            &csrf,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let stored: String = sqlx::query_scalar("SELECT value FROM settings WHERE key='manifest'")
        .fetch_one(&h.a.db)
        .await
        .unwrap();
    assert!(!stored.contains("private-account"));
    let start = MOCK_REQUESTS.load(std::sync::atomic::Ordering::SeqCst);
    let tasks = (0..12).map(|_| {
        h.call(
            "GET",
            "/api/resource?resource=catalog&type=movie&id=popular&search=Test%20Film",
            json!({}),
            &v,
            "",
        )
    });
    let results = futures_util::future::join_all(tasks).await;
    for (s, r, _) in results {
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!(r["metas"][0]["name"], "Fixture film");
    }
    assert_eq!(
        MOCK_REQUESTS.load(std::sync::atomic::Ordering::SeqCst) - start,
        1
    );
    let (s, r, _) = h
        .call(
            "GET",
            "/api/resource?resource=stream&type=movie&id=tt1",
            json!({}),
            &v,
            "",
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert!(!r.to_string().contains("private-account"));
    let media = r["streams"][0]["url"].as_str().unwrap();
    let hls = r["streams"][1]["url"].as_str().unwrap();
    let request = Request::builder()
        .uri(media)
        .header("host", "nuvio.test")
        .header("cookie", &v)
        .header("range", "bytes=0-3")
        .body(Body::empty())
        .unwrap();
    let response = router(h.a.clone()).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(response.headers()["content-range"], "bytes 0-3/19");
    assert_eq!(
        &to_bytes(response.into_body(), 100).await.unwrap()[..],
        b"fixt"
    );
    let (s, r, _) = h.call("GET", hls, json!({}), &v, "").await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let playlist = r["text"].as_str().unwrap();
    assert!(playlist.contains("URI=\"/api/media/"));
    assert!(!playlist.contains("private-account"));
    assert!(!playlist.contains("segment.ts"));
    let (_, sub, _) = h
        .call(
            "GET",
            "/api/resource?resource=subtitles&type=movie&id=tt1",
            json!({}),
            &v,
            "",
        )
        .await;
    let sub_url = sub["subtitles"][0]["url"].as_str().unwrap();
    let (s, r, _) = h.call("GET", sub_url, json!({}), &v, "").await;
    assert_eq!(s, StatusCode::OK);
    assert!(r["text"].as_str().unwrap().starts_with("WEBVTT"));
    assert!(r["text"].as_str().unwrap().contains("00:00:01.000"));
    let (s, r, _) = h
        .call(
            "PUT",
            "/api/admin/manifest",
            json!({"url":"https://mock.nuvio.test/second/manifest.json"}),
            &c,
            &csrf,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        h.call("GET", "/api/addon/manifest.json", json!({}), &v, "")
            .await
            .1["name"],
        "Second manifest"
    );
    assert_ne!(
        h.call("GET", media, json!({}), &v, "").await.0,
        StatusCode::OK
    );
    let reopened = App::open(
        h._dir.path().into(),
        [7; 32],
        h.a.origin.clone(),
        h.a.setup.clone(),
    )
    .await
    .unwrap();
    assert_eq!(
        reopened.config.read().await.as_ref().unwrap().manifest["name"],
        "Second manifest"
    );
}
#[tokio::test]
async fn direct_playback_allowlist_and_server_only_headers() {
    let h = Harness::new().await;
    let (c, _) = h.setup().await;
    let mut headers = axum::http::HeaderMap::new();
    headers.insert("host", "admin.nuvio.test".parse().unwrap());
    headers.insert("cookie", c.parse().unwrap());
    let u = security::user(&h.a, &headers).await.unwrap();
    let config = upstream::Config {
        url: "https://mock.nuvio.test/manifest.json".into(),
        manifest: json!({}),
        direct_origins: vec!["https://cdn.example.com".into()],
        revision: "r".into(),
    };
    let data=upstream::sanitize(&h.a,&u,&config,json!({"streams":[{"url":"https://cdn.example.com/film.mp4"},{"url":"https://other.example.com/private/video.mp4"},{"url":"https://cdn.example.com/private/video.mp4","behaviorHints":{"proxyHeaders":{"request":{"Authorization":"Bearer account-secret","Cookie":"disallowed","User-Agent":"Addon"}}}}]})).await.unwrap();
    assert_eq!(
        data["streams"][0]["url"],
        "https://cdn.example.com/film.mp4"
    );
    assert!(
        data["streams"][1]["url"]
            .as_str()
            .unwrap()
            .starts_with("/api/media/")
    );
    let p = data["streams"][2]["url"].as_str().unwrap();
    assert!(p.starts_with("/api/media/"));
    assert!(!data.to_string().contains("account-secret"));
    let t =
        h.a.tickets
            .get(p.trim_start_matches("/api/media/"))
            .await
            .unwrap();
    assert_eq!(t.headers["authorization"], "Bearer account-secret");
    assert!(!t.headers.contains_key("cookie"));
}
#[tokio::test]
async fn bounded_upstream_response_and_manifest_validation() {
    let response = reqwest::Response::from(
        axum::http::Response::builder()
            .header("content-length", 1000)
            .body(vec![0u8; 1000])
            .unwrap(),
    );
    assert!(upstream::bounded(response, 20).await.is_err());
    for m in [
        json!({}),
        json!({"id":"x","name":"x","version":"1","resources":[],"types":["../invalid"],"catalogs":[]}),
        json!({"id":"x","name":"x","version":"1","resources":[],"types":["movie"],"catalogs":[{"id":"x","type":"movie","extra":"invalid"}]}),
    ] {
        assert!(upstream::validate(&m).is_err());
    }
}
#[tokio::test]
async fn simultaneous_setup_has_one_administrator() {
    let h = Harness::new().await;
    let body = json!({"name":"Admin","password":"admin-password-123"});
    let (a, b) = tokio::join!(
        h.call("POST", "/api/auth/setup", body.clone(), "", ""),
        h.call("POST", "/api/auth/setup", body, "", "")
    );
    let statuses = [a.0, b.0];
    assert_eq!(statuses.iter().filter(|s| **s == StatusCode::OK).count(), 1);
    assert_eq!(
        statuses
            .iter()
            .filter(|s| **s == StatusCode::CONFLICT)
            .count(),
        1
    );
}
#[tokio::test]
async fn backup_reencrypts_manifest_for_new_master_key() {
    let h = Harness::new().await;
    let (c, csrf) = h.setup().await;
    assert_eq!(
        h.call(
            "PUT",
            "/api/admin/manifest",
            json!({"url":"https://mock.nuvio.test/portable/manifest.json"}),
            &c,
            &csrf
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, mut backup, _) = h
        .call(
            "POST",
            "/api/admin/backup",
            json!({"password":"admin-password-123","passphrase":"portable-backup-12345"}),
            &c,
            &csrf,
        )
        .await;
    let dir = tempfile::tempdir().unwrap();
    let a = App::open(
        dir.path().into(),
        [99; 32],
        "https://nuvio.test".into(),
        h.a.setup.clone(),
    )
    .await
    .unwrap();
    let target = Harness { a, _dir: dir };
    let (tc, ts) = target.setup().await;
    backup["password"] = json!("admin-password-123");
    backup["passphrase"] = json!("portable-backup-12345");
    let (s, v, _) = target
        .call("POST", "/api/admin/restore", backup, &tc, &ts)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        target.a.config.read().await.as_ref().unwrap().url,
        "https://mock.nuvio.test/portable/manifest.json"
    );
    let blob: String = sqlx::query_scalar("SELECT value FROM settings WHERE key='manifest'")
        .fetch_one(&target.a.db)
        .await
        .unwrap();
    assert!(security::decrypt(&[99; 32], &blob).is_ok());
    assert!(security::decrypt(&[7; 32], &blob).is_err());
}
#[tokio::test]
async fn concurrent_administrator_changes_preserve_an_active_administrator() {
    let h = Harness::new().await;
    let (c, csrf) = h.setup().await;
    let (id, _, _) = h.user(&c, &csrf, "SecondAdmin").await;
    assert_eq!(
        h.call(
            "PATCH",
            "/api/admin/users",
            json!({"id":id,"admin":true}),
            &c,
            &csrf
        )
        .await
        .0,
        StatusCode::OK
    );
    let (s, auth, c2) = h
        .call(
            "POST",
            "/api/auth/login",
            json!({"name":"SecondAdmin","password":"viewer-password-123"}),
            "",
            "",
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let csrf2 = auth["csrf"].as_str().unwrap();
    let (_a, _b) = tokio::join!(
        h.call(
            "PATCH",
            "/api/admin/users",
            json!({"id":id,"admin":false}),
            &c,
            &csrf
        ),
        h.call(
            "PATCH",
            "/api/admin/users",
            json!({"id":1,"admin":false}),
            &c2,
            csrf2
        )
    );
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE admin=1 AND suspended=0")
        .fetch_one(&h.a.db)
        .await
        .unwrap();
    assert!(n >= 1);
}
#[allow(clippy::too_many_arguments)]
async fn raw(
    h: &Harness,
    host: &str,
    origin: &str,
    method: &str,
    path: &str,
    b: Value,
    cookie: &str,
    csrf: &str,
) -> (StatusCode, Value, String) {
    let r = router(h.a.clone())
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("host", host)
                .header("origin", origin)
                .header("content-type", "application/json")
                .header("cookie", cookie)
                .header("x-csrf-token", csrf)
                .header("x-setup-token", &h.a.setup)
                .body(Body::from(b.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = r.status();
    let cookie = r
        .headers()
        .get("set-cookie")
        .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_owned())
        .unwrap_or_default();
    let bytes = to_bytes(r.into_body(), 8 * 1024 * 1024).await.unwrap();
    let data = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| json!({"text":String::from_utf8_lossy(&bytes)}));
    (status, data, cookie)
}
#[tokio::test]
async fn separate_host_entries_cookie_scope_and_csrf() {
    let h = Harness::new().await;
    let (c, csrf) = h.setup().await;
    assert!(
        raw(
            &h,
            "admin.nuvio.test",
            &h.a.admin_origin,
            "GET",
            "/",
            json!({}),
            "",
            ""
        )
        .await
        .1["text"]
            .as_str()
            .unwrap()
            .contains("admin.js")
    );
    assert!(
        !raw(&h, "nuvio.test", &h.a.origin, "GET", "/", json!({}), "", "")
            .await
            .1["text"]
            .as_str()
            .unwrap()
            .contains("admin.js")
    );
    assert_eq!(
        raw(
            &h,
            "nuvio.test",
            &h.a.origin,
            "GET",
            "/api/admin/users",
            json!({}),
            &c,
            ""
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        raw(
            &h,
            "nuvio.test",
            &h.a.origin,
            "GET",
            "/api/me",
            json!({}),
            &c,
            ""
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        raw(
            &h,
            "unknown.test",
            &h.a.origin,
            "GET",
            "/",
            json!({}),
            "",
            ""
        )
        .await
        .0,
        StatusCode::MISDIRECTED_REQUEST
    );
    assert_eq!(
        raw(
            &h,
            "admin.nuvio.test",
            &h.a.origin,
            "POST",
            "/api/admin/users",
            json!({"name":"x"}),
            &c,
            &csrf
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        raw(
            &h,
            "nuvio.test",
            &h.a.origin,
            "GET",
            "/admin.js",
            json!({}),
            "",
            ""
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        raw(
            &h,
            "admin.nuvio.test",
            &h.a.admin_origin,
            "GET",
            "/main.js",
            json!({}),
            "",
            ""
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (id, vc, vcsrf) = h.user(&c, &csrf, "Viewer").await;
    assert_eq!(
        raw(
            &h,
            "admin.nuvio.test",
            &h.a.admin_origin,
            "POST",
            "/api/auth/login",
            json!({"name":"Viewer","password":"viewer-password-123"}),
            "",
            ""
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.call(
            "POST",
            "/api/profiles",
            json!({"name":"Forbidden"}),
            &vc,
            &vcsrf
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert!(id > 0);
}
#[tokio::test]
async fn invitation_status_edit_reset_and_profile_lifecycle() {
    let h = Harness::new().await;
    let (c, csrf) = h.setup().await;
    let (id, viewer, _) = h.user(&c, &csrf, "Managed").await;
    let (_, invite, _) = h
        .call(
            "POST",
            "/api/admin/invites",
            json!({"id":id,"hours":2}),
            &c,
            &csrf,
        )
        .await;
    assert!((7198..=7200).contains(&(invite["expires"].as_i64().unwrap() - now())));
    let (_, list, _) = h.call("GET", "/api/admin/invites", json!({}), &c, "").await;
    assert_eq!(list[0]["status"], "unused");
    assert!(list[0]["url"].as_str().unwrap().starts_with(&h.a.origin));
    let token = invite["url"]
        .as_str()
        .unwrap()
        .split("#join=")
        .nth(1)
        .unwrap();
    assert_eq!(
        h.call(
            "POST",
            "/api/auth/join",
            json!({"token":token,"name":"Renamed","password":"new-password-123"}),
            "",
            ""
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        h.call("GET", "/api/admin/invites", json!({}), &c, "")
            .await
            .1[0]["status"],
        "redeemed"
    );
    assert_eq!(
        h.call("GET", "/api/me", json!({}), &viewer, "").await.0,
        StatusCode::UNAUTHORIZED
    );
    let (_, p, _) = h
        .call(
            "POST",
            "/api/admin/profiles",
            json!({"user_id":id,"name":"Second"}),
            &c,
            &csrf,
        )
        .await;
    let pid = p["id"].as_i64().unwrap();
    assert_eq!(
        h.call(
            "PATCH",
            "/api/admin/profiles",
            json!({"id":pid,"name":"Family"}),
            &c,
            &csrf
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        h.call(
            "DELETE",
            "/api/admin/profiles",
            json!({"id":pid}),
            &c,
            &csrf
        )
        .await
        .0,
        StatusCode::OK
    );
    let profiles: Vec<i64> = sqlx::query_scalar("SELECT id FROM profiles WHERE user_id=?")
        .bind(id)
        .fetch_all(&h.a.db)
        .await
        .unwrap();
    assert_eq!(
        h.call(
            "DELETE",
            "/api/admin/profiles",
            json!({"id":profiles[0]}),
            &c,
            &csrf
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        h.call(
            "POST",
            "/api/admin/reset-password",
            json!({"id":id,"password":"reset-password-123"}),
            &c,
            &csrf
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        h.call(
            "POST",
            "/api/auth/login",
            json!({"name":"Renamed","password":"reset-password-123"}),
            "",
            ""
        )
        .await
        .0,
        StatusCode::OK
    );
}
#[tokio::test]
async fn legacy_migration_preserves_configuration_profiles_and_sessions() {
    let d = tempfile::tempdir().unwrap();
    let db = SqlitePoolOptions::new()
        .connect_with(
            SqliteConnectOptions::new()
                .filename(d.path().join("nuvio.db"))
                .create_if_missing(true),
        )
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("schema.sql"))
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO users VALUES(1,'Legacy','$argon2id$placeholder',1,0,1)")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO profiles VALUES(1,1,'Saved',?)")
        .bind(
            json!({"library":[{"id":"tt1"}],"progress":{"movie:tt1":{"position":60}}}).to_string(),
        )
        .execute(&db)
        .await
        .unwrap();
    let key = [8; 32];
    let config = upstream::Config {
        url: "https://example.com/private/manifest.json".into(),
        manifest: json!({"id":"x","name":"x","version":"1","types":["movie"],"resources":[],"catalogs":[]}),
        revision: "legacy".into(),
        direct_origins: vec![],
    };
    let encrypted = security::encrypt(&key, &serde_json::to_vec(&config).unwrap()).unwrap();
    sqlx::query("INSERT INTO settings VALUES('manifest',?)")
        .bind(&encrypted)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO sessions VALUES('old',1,1,'csrf','device',1,1,9999999999)")
        .execute(&db)
        .await
        .unwrap();
    db.close().await;
    let a = App::open(
        d.path().into(),
        key,
        "https://nuvio.test".into(),
        "setup-token-012345678901234567890123".into(),
    )
    .await
    .unwrap();
    assert_eq!(a.config.read().await.as_ref().unwrap().url, config.url);
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key='manifest'")
            .fetch_one(&a.db)
            .await
            .unwrap(),
        encrypted
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT scope FROM sessions WHERE hash='old'")
            .fetch_one(&a.db)
            .await
            .unwrap(),
        "viewer"
    );
    let state: String = sqlx::query_scalar("SELECT data FROM profiles WHERE id=1")
        .fetch_one(&a.db)
        .await
        .unwrap();
    assert!(state.contains("tt1"));
    migrations::run(&a.db).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("PRAGMA user_version")
            .fetch_one(&a.db)
            .await
            .unwrap(),
        2
    );
}
#[test]
fn artwork_resolution_and_policy() {
    assert_eq!(
        upstream::resolve_media(
            "https://example.com/addon/meta/movie/tt1.json",
            "../../../poster/a b.jpg",
            true
        )
        .unwrap()
        .as_str(),
        "https://example.com/poster/a%20b.jpg"
    );
    assert_eq!(
        upstream::resolve_media(
            "https://example.com/manifest.json",
            "http://images.example.com:80/x.jpg",
            true
        )
        .unwrap()
        .scheme(),
        "https"
    );
    for s in [
        "http://127.0.0.1/a.png",
        "https://169.254.169.254/x",
        "javascript:alert(1)",
        "file:///etc/passwd",
    ] {
        assert!(upstream::resolve_media("https://example.com/manifest.json", s, true).is_err());
    }
}

#[tokio::test]
async fn artwork_cache_raster_validation_and_burst_loading() {
    let h = Harness::new().await;
    let (c, csrf) = h.setup().await;
    h.call(
        "PUT",
        "/api/admin/manifest",
        json!({"url":"https://mock.nuvio.test/manifest.json"}),
        &c,
        &csrf,
    )
    .await;
    let (_, data, _) = h
        .call(
            "GET",
            "/api/resource?resource=catalog&type=movie&id=popular",
            json!({}),
            &c,
            "",
        )
        .await;
    let poster = data["metas"][0]["poster"].as_str().unwrap();
    let jobs = (0..32).map(|_| h.call("GET", poster, json!({}), &c, ""));
    for (status, _, _) in futures_util::future::join_all(jobs).await {
        assert_eq!(status, StatusCode::OK);
    }
    h.a.images.run_pending_tasks().await;
    assert!(h.a.images.entry_count() >= 1);
    assert!(h.a.images.weighted_size() < 8 * 1024 * 1024);
}
#[tokio::test]
async fn promotion_revokes_unredeemed_invites() {
    let h = Harness::new().await;
    let (c, csrf) = h.setup().await;
    let (id, _, _) = h.user(&c, &csrf, "Promoted").await;
    let (_, invite, _) = h
        .call("POST", "/api/admin/invites", json!({"id":id}), &c, &csrf)
        .await;
    let token = invite["url"]
        .as_str()
        .unwrap()
        .split("#join=")
        .nth(1)
        .unwrap();
    assert_eq!(
        h.call(
            "PATCH",
            "/api/admin/users",
            json!({"id":id,"admin":true}),
            &c,
            &csrf
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        h.call(
            "POST",
            "/api/auth/join",
            json!({"name":"Promoted","password":"attacker-password-123","token":token}),
            "",
            ""
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
}
