use crate::security::{self, User};
use crate::*;
use axum::{body::Body, http::HeaderMap};
use futures_util::{StreamExt, TryStreamExt};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use url::Url;
#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    pub url: String,
    pub manifest: Value,
    pub direct_origins: Vec<String>,
    pub revision: String,
}
#[derive(Clone)]
pub struct Ticket {
    pub url: String,
    pub session: String,
    pub kind: String,
    pub revision: String,
    pub headers: HeaderMap,
}
pub fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let n = u32::from(v);
            let deny = [
                ("0.0.0.0", 8),
                ("10.0.0.0", 8),
                ("100.64.0.0", 10),
                ("127.0.0.0", 8),
                ("169.254.0.0", 16),
                ("172.16.0.0", 12),
                ("192.0.0.0", 24),
                ("192.0.2.0", 24),
                ("192.88.99.0", 24),
                ("192.168.0.0", 16),
                ("198.18.0.0", 15),
                ("198.51.100.0", 24),
                ("203.0.113.0", 24),
                ("224.0.0.0", 3),
            ];
            !deny.iter().any(|(s, b)| {
                n >> (32 - b) == u32::from(s.parse::<std::net::Ipv4Addr>().unwrap()) >> (32 - b)
            })
        }
        IpAddr::V6(v) => {
            let n = u128::from(v); // Only global unicast; exclude transition, documentation and special-purpose ranges.
            n >> 125 == 1
                && !["2001::/23", "2001:db8::/32", "2002::/16", "3fff::/20"]
                    .iter()
                    .any(|s| s.parse::<ipnet::Ipv6Net>().unwrap().contains(&v))
        }
    }
}
pub fn url(value: &str) -> Result<Url> {
    if value.len() > 16384 {
        return Err(bad("Upstream URL too long"));
    }
    let u = Url::parse(value).map_err(|_| bad("Invalid upstream URL"))?;
    if u.scheme() != "https"
        || u.port_or_known_default() != Some(443)
        || !u.username().is_empty()
        || u.password().is_some()
        || u.fragment().is_some()
    {
        return Err(bad(
            "Upstreams require HTTPS on port 443 without userinfo or fragments",
        ));
    }
    if let Some(host) = u.host_str() {
        if let Ok(ip) = host.trim_matches(['[', ']']).parse()
            && !public_ip(ip)
        {
            return Err(bad("Private upstream addresses are blocked"));
        }
    } else {
        return Err(bad("Missing upstream host"));
    }
    Ok(u)
}
pub async fn request(value: &str, headers: Option<&HeaderMap>) -> Result<reqwest::Response> {
    let mut u = url(value)?;
    #[cfg(test)]
    if u.host_str() == Some("mock.nuvio.test") {
        return crate::tests::mock_upstream(&u, headers).await;
    }
    if let Some(h) = headers {
        let range = security::header(h, "range");
        if !range.is_empty()
            && !regex::Regex::new(r"^bytes=([0-9]+-[0-9]*|-[0-9]+)$")
                .unwrap()
                .is_match(range)
        {
            return Err(bad("Only single byte ranges are supported"));
        }
    }
    let original_origin = u.origin();
    for _ in 0..5 {
        let host = u
            .host_str()
            .ok_or(bad("Missing host"))?
            .trim_matches(['[', ']'])
            .to_owned();
        let addresses: Vec<SocketAddr> = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::net::lookup_host((host.as_str(), 443)),
        )
        .await
        .map_err(|_| bad("Upstream DNS timeout"))?
        .map_err(|_| bad("Upstream DNS failed"))?
        .collect();
        if addresses.is_empty() || addresses.iter().any(|a| !public_ip(a.ip())) {
            return Err(bad("Upstream resolved to a prohibited address"));
        }
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(8))
            .read_timeout(Duration::from_secs(20))
            .resolve_to_addrs(&host, &addresses)
            .build()
            .map_err(|_| bad("Cannot build upstream connection"))?;
        let mut q = client.get(u.clone()).header("accept-encoding", "identity");
        if let Some(h) = headers {
            for name in [
                "range",
                "if-range",
                "authorization",
                "user-agent",
                "referer",
                "origin",
            ] {
                if u.origin() != original_origin && !["range", "if-range"].contains(&name) {
                    continue;
                }
                if let Some(v) = h.get(name) {
                    q = q.header(name, v);
                }
            }
        }
        let r = q
            .send()
            .await
            .map_err(|_| Error(StatusCode::BAD_GATEWAY, "Upstream unavailable"))?;
        if r.status().is_redirection() {
            let next = r
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or(bad("Invalid upstream redirect"))?;
            u = url(u.join(next).map_err(|_| bad("Invalid redirect"))?.as_str())?;
            continue;
        }
        if !r.status().is_success() {
            return Err(Error(StatusCode::BAD_GATEWAY, "Upstream rejected request"));
        }
        return Ok(r);
    }
    Err(bad("Too many upstream redirects"))
}
pub async fn bounded(r: reqwest::Response, max: usize) -> Result<Vec<u8>> {
    if r.content_length().unwrap_or(0) > max as u64 {
        return Err(bad("Upstream response too large"));
    }
    let mut s = r.bytes_stream();
    let mut b = Vec::new();
    while let Some(c) = s.next().await {
        let c = c.map_err(|_| bad("Upstream read failed"))?;
        if b.len() + c.len() > max {
            return Err(bad("Upstream response too large"));
        }
        b.extend_from_slice(&c);
    }
    Ok(b)
}
pub async fn json_request(a: &App, value: &str) -> Result<Value> {
    let _permit = a
        .upstream
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| bad("Unavailable"))?;
    tokio::time::timeout(Duration::from_secs(30), async {
        let b = bounded(request(value, None).await?, 2 * 1024 * 1024).await?;
        serde_json::from_slice(&b).map_err(|_| bad("Upstream did not return JSON"))
    })
    .await
    .map_err(|_| bad("Upstream request timed out"))?
}
pub fn validate(m: &Value) -> Result<()> {
    for k in ["id", "name", "version"] {
        if m[k].as_str().is_none_or(|s| s.is_empty() || s.len() > 200) {
            return Err(bad("Invalid manifest identity"));
        }
    }
    for k in ["resources", "types", "catalogs"] {
        if !m[k].is_array() {
            return Err(bad("Manifest requires resources, types and catalogs"));
        }
    }
    let types = m["types"].as_array().unwrap();
    if types.len() > 30
        || types.iter().any(|t| {
            t.as_str().is_none_or(|s| {
                s.is_empty()
                    || s.len() > 64
                    || !s
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
            })
        })
    {
        return Err(bad("Invalid manifest media types"));
    }
    if m["resources"].as_array().unwrap().len() > 30 {
        return Err(bad("Too many manifest resources"));
    }
    for r in m["resources"].as_array().unwrap() {
        if r.as_str()
            .or_else(|| r["name"].as_str())
            .is_none_or(|s| s.len() > 64)
        {
            return Err(bad("Invalid manifest resource"));
        }
        for k in ["types", "idPrefixes"] {
            if let Some(v) = r.get(k)
                && !v.as_array().is_some_and(|a| {
                    a.len() <= 100 && a.iter().all(|s| s.as_str().is_some_and(|s| s.len() <= 300))
                })
            {
                return Err(bad("Invalid manifest resource constraints"));
            }
        }
    }
    let catalogs = m["catalogs"].as_array().unwrap();
    if catalogs.len() > 100 {
        return Err(bad("Too many catalogues"));
    }
    for c in catalogs {
        if c["id"]
            .as_str()
            .is_none_or(|s| s.is_empty() || s.len() > 300)
            || !types.contains(&c["type"])
        {
            return Err(bad("Invalid catalogue identity"));
        }
        if let Some(extra) = c.get("extra") {
            let extra = extra.as_array().ok_or(bad("Invalid catalogue extras"))?;
            if extra.len() > 30
                || extra
                    .iter()
                    .any(|e| e["name"].as_str().is_none_or(|s| s.len() > 64))
            {
                return Err(bad("Invalid catalogue extras"));
            }
        }
    }
    Ok(())
}
pub async fn configure(a: &App, b: &Value, save: bool) -> Result<Value> {
    let raw = b["url"].as_str().ok_or(bad("Manifest URL required"))?;
    let raw = raw
        .strip_prefix("stremio://")
        .map(|s| format!("https://{s}"))
        .unwrap_or_else(|| raw.to_owned());
    let u = url(&raw)?;
    if !u.path().ends_with("/manifest.json") {
        return Err(bad("Manifest URL must end in /manifest.json"));
    }
    let m = json_request(a, u.as_str()).await?;
    validate(&m)?;
    let mut direct = vec![];
    if let Some(origins) = b["direct_origins"].as_array() {
        if origins.len() > 20 {
            return Err(bad("Too many direct origins"));
        }
        for o in origins {
            let s = o.as_str().ok_or(bad("Invalid direct origin"))?;
            let v = url(s)?;
            if v.path() != "/" || v.query().is_some() {
                return Err(bad("Direct playback allowlist must contain origins only"));
            }
            direct.push(v.origin().ascii_serialization());
        }
    }
    if save {
        let c = Config {
            url: u.to_string(),
            manifest: m.clone(),
            direct_origins: direct,
            revision: security::token(),
        };
        let blob = security::encrypt(&a.key, &serde_json::to_vec(&c).unwrap())?;
        let mut lock = a.config.write().await;
        sqlx::query("INSERT INTO settings VALUES('manifest',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value").bind(blob).execute(&a.db).await?;
        *lock = Some(c);
        a.cache.invalidate_all();
        a.images.invalidate_all();
        a.tickets.invalidate_all();
    }
    Ok(
        json!({"ok":true,"name":clean(m["name"].as_str().unwrap_or("Addon")),"catalogues":m["catalogs"].as_array().map_or(0,Vec::len)}),
    )
}
pub fn clean(s: &str) -> String {
    // Avoid reflecting URLs, authorization strings or opaque credentials supplied by addons.
    let re =
        regex::Regex::new(r"(?i)(https?://\S+|stremio://\S+|bearer\s+\S+|[A-Za-z0-9_+/=-]{48,})")
            .unwrap();
    re.replace_all(&s.chars().take(4000).collect::<String>(), "[redacted]")
        .into_owned()
}
pub fn manifest(m: &Value) -> Value {
    let mut out = json!({"id":"global","name":clean(m["name"].as_str().unwrap_or("Global addon")),"version":"1","resources":[],"types":m["types"],"catalogs":[]});
    out["resources"] = Value::Array(
        m["resources"]
            .as_array()
            .unwrap_or(&vec![])
            .iter()
            .map(|r| {
                if r.is_string() {
                    r.clone()
                } else {
                    json!({"name":r["name"],"types":r["types"],"idPrefixes":r["idPrefixes"]})
                }
            })
            .collect(),
    );
    out["catalogs"]=Value::Array(m["catalogs"].as_array().unwrap_or(&vec![]).iter().map(|c|json!({"id":c["id"],"type":c["type"],"name":clean(c["name"].as_str().unwrap_or("Catalogue")),"extra":c["extra"]})).collect());
    out
}
pub async fn ticket(a: &App, u: &User, c: &Config, value: &str, kind: &str) -> Result<String> {
    url(value)?;
    let id = security::digest(&format!(
        "{}:{}:{}:{}:{}",
        u.hash,
        c.revision,
        kind,
        value,
        now() / (4 * 3600)
    ));
    a.tickets
        .insert(
            id.clone(),
            Ticket {
                url: value.into(),
                session: u.hash.clone(),
                kind: kind.into(),
                revision: c.revision.clone(),
                headers: HeaderMap::new(),
            },
        )
        .await;
    Ok(format!(
        "/api/media/{id}{}",
        if kind == "subtitle" { ".vtt" } else { "" }
    ))
}
async fn media_url(a: &App, u: &User, c: &Config, value: &str, kind: &str) -> Result<String> {
    let value = resolve_media(&c.url, value, kind == "image")?;
    let value = value.as_str();
    let v = url(value)?;
    if kind == "video" && c.direct_origins.contains(&v.origin().ascii_serialization()) {
        return Ok(v.to_string());
    }
    ticket(a, u, c, value, kind).await
}
pub async fn sanitize(a: &App, u: &User, c: &Config, v: Value) -> Result<Value> {
    let mut out = json!({});
    for key in ["metas", "streams", "subtitles"] {
        if let Some(items) = v[key].as_array() {
            let mut result = vec![];
            for item in items.iter().take(200) {
                result.push(item_safe(a, u, c, item, key).await?);
            }
            out[key] = Value::Array(result);
        }
    }
    if v["meta"].is_object() {
        out["meta"] = item_safe(a, u, c, &v["meta"], "meta").await?;
    }
    Ok(out)
}
async fn item_safe(a: &App, u: &User, c: &Config, v: &Value, kind: &str) -> Result<Value> {
    let mut o = json!({});
    for key in [
        "id",
        "type",
        "name",
        "description",
        "title",
        "releaseInfo",
        "year",
        "lang",
        "season",
        "episode",
        "released",
        "runtime",
        "imdbRating",
    ] {
        if let Some(x) = v.get(key) {
            if let Some(s) = x.as_str() {
                o[key] = json!(clean(s));
            } else if x.is_number() {
                o[key] = x.clone();
            }
        }
    }
    for key in ["poster", "background"] {
        let raw = v[key]
            .as_str()
            .or_else(|| v[key]["url"].as_str())
            .or_else(|| {
                if key == "poster" {
                    v["thumbnail"].as_str()
                } else {
                    v["banner"].as_str()
                }
            });
        if let Some(s) = raw
            && let Ok(t) = media_url(a, u, c, s, "image").await
        {
            o[key] = json!(t);
        }
    }
    if let Some(s) = v["url"].as_str() {
        let mut headers = HeaderMap::new();
        if let Some(request) = v["behaviorHints"]["proxyHeaders"]["request"].as_object() {
            for (k, v) in request {
                let name = k.to_lowercase();
                if ["authorization", "user-agent", "referer", "origin"].contains(&name.as_str())
                    && let Some(value) = v.as_str()
                    && value.len() <= 4096
                    && let (Ok(k), Ok(v)) = (
                        axum::http::HeaderName::try_from(name),
                        HeaderValue::from_str(value),
                    )
                {
                    headers.insert(k, v);
                }
            }
        }
        let media_kind = if kind == "subtitles" {
            "subtitle"
        } else {
            "video"
        };
        let t = if headers.is_empty() {
            media_url(a, u, c, s, media_kind).await
        } else {
            ticket(a, u, c, s, media_kind).await
        };
        if let Ok(t) = t {
            if !headers.is_empty() {
                let id = t.trim_start_matches("/api/media/").trim_end_matches(".vtt");
                if let Some(mut info) = a.tickets.get(id).await {
                    info.headers = headers;
                    a.tickets.insert(id.into(), info).await;
                }
            }
            o["url"] = json!(t);
        }
    }
    if kind == "meta"
        && (v["type"]
            .as_str()
            .is_some_and(|s| s.to_ascii_lowercase().contains("collection"))
            || v["items"].is_array()
            || v["metas"].is_array())
    {
        let children = v["items"]
            .as_array()
            .or_else(|| v["metas"].as_array())
            .or_else(|| v["videos"].as_array());
        let mut items = vec![];
        if let Some(children) = children {
            for child in children.iter().take(200) {
                if child["id"].is_string() && child["type"].is_string() {
                    items.push(Box::pin(item_safe(a, u, c, child, "metas")).await?);
                }
            }
        }
        o["items"] = json!(items);
    }
    if let Some(videos) = v["videos"].as_array() {
        o["videos"] = Value::Array(
            videos
                .iter()
                .take(5000)
                .map(|v| {
                    let mut x = json!({});
                    for k in ["id", "title", "name", "season", "episode"] {
                        if let Some(s) = v[k].as_str() {
                            x[k] = json!(clean(s));
                        } else if v[k].is_number() {
                            x[k] = v[k].clone();
                        }
                    }
                    x
                })
                .collect(),
        );
    }
    if let Some(subs) = v["subtitles"].as_array() {
        let mut res = vec![];
        for s in subs.iter().take(30) {
            if let Some(value) = s["url"].as_str()
                && let Ok(t) = media_url(a, u, c, value, "subtitle").await
            {
                res.push(json!({"url":t,"lang":clean(s["lang"].as_str().unwrap_or("Subtitles"))}));
            }
        }
        o["subtitles"] = json!(res);
    }
    Ok(o)
}
pub async fn resource(
    a: &App,
    u: &User,
    resource: &str,
    kind: &str,
    id: &str,
    extra: &str,
) -> Result<Value> {
    let c = a
        .config
        .read()
        .await
        .clone()
        .ok_or(bad("Administrator has not configured a manifest"))?;
    if !["catalog", "meta", "stream", "subtitles"].contains(&resource)
        || !c.manifest["types"]
            .as_array()
            .is_some_and(|v| v.iter().any(|t| t == kind))
    {
        return Err(bad("Unsupported resource or media type"));
    }
    let supported = c.manifest["resources"].as_array().unwrap().iter().any(|r| {
        r.as_str() == Some(resource)
            || (r["name"] == resource
                && (r["types"].is_null()
                    || r["types"]
                        .as_array()
                        .is_some_and(|v| v.iter().any(|t| t == kind)))
                && (r["idPrefixes"].is_null()
                    || r["idPrefixes"].as_array().is_some_and(|v| {
                        v.iter()
                            .any(|p| p.as_str().is_some_and(|p| id.starts_with(p)))
                    })))
    });
    if !supported {
        return Ok(json!({}));
    }
    if resource == "catalog"
        && !c.manifest["catalogs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["id"] == id && x["type"] == kind)
    {
        return Err(bad("Unknown catalogue"));
    }
    let mut target = url(&c.url)?;
    let base = target.path().trim_end_matches("/manifest.json").to_owned();
    let encode = |s: &str| {
        url::form_urlencoded::byte_serialize(s.as_bytes())
            .collect::<String>()
            .replace('+', "%20")
    };
    target.set_path(&format!(
        "{base}/{}/{}/{}{}.json",
        encode(resource),
        encode(kind),
        encode(id),
        if extra.is_empty() {
            String::new()
        } else {
            format!("/{extra}")
        }
    ));
    let key = format!("{}:{}", c.revision, target);
    let mut value = a
        .cache
        .try_get_with(key, async { json_request(a, target.as_str()).await })
        .await
        .map_err(|e| Error(e.0, e.1))?;
    if value["meta"].is_object() && value["meta"]["type"].is_null() {
        value["meta"]["type"] = json!(kind);
    }
    let mut context = c.clone();
    context.url = target.to_string();
    sanitize(a, u, &context, value).await
}
pub async fn relay(a: &App, u: &User, id: &str, h: &HeaderMap) -> Result<Response> {
    let t = a.tickets.get(id).await.ok_or(Error(
        StatusCode::NOT_FOUND,
        "Media link expired; reload title",
    ))?;
    let c = a
        .config
        .read()
        .await
        .clone()
        .ok_or(bad("Manifest unavailable"))?;
    if t.session != u.hash || t.revision != c.revision {
        return Err(Error(StatusCode::FORBIDDEN, "Media link revoked"));
    }
    if t.kind == "image" {
        return image(a, &t).await;
    }
    let permit = a.upstream.clone().try_acquire_owned().map_err(|_| {
        Error(
            StatusCode::TOO_MANY_REQUESTS,
            "Upstream concurrency limit reached",
        )
    })?;
    let mut forwarded = HeaderMap::new();
    for name in ["range", "if-range"] {
        if let Some(v) = h.get(name) {
            forwarded.insert(name, v.clone());
        }
    }
    for (k, v) in &t.headers {
        forwarded.insert(k, v.clone());
    }
    let r = request(&t.url, Some(&forwarded)).await?;
    let status = r.status();
    let headers = r.headers().clone();
    let final_url = r.url().clone();
    #[cfg(test)]
    let final_url = if final_url.host_str() == Some("no.url.provided.local") {
        url(&t.url)?
    } else {
        final_url
    };
    let ct = headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_owned();
    let playlist =
        t.kind == "video" && (ct.contains("mpegurl") || final_url.path().ends_with(".m3u8"));
    if playlist {
        let b = bounded(r, 1024 * 1024).await?;
        let text = String::from_utf8(b).map_err(|_| bad("Invalid HLS playlist"))?;
        if !text.trim_start().starts_with("#EXTM3U") {
            return Err(bad("Invalid HLS playlist"));
        }
        let re = regex::Regex::new("URI=\"([^\"]+)\"").unwrap();
        let mut out = String::new();
        for line in text.lines() {
            if line.starts_with('#')
                && !line.starts_with("#EXTM3U")
                && ![
                    "#EXTINF:",
                    "#EXT-X-VERSION:",
                    "#EXT-X-TARGETDURATION:",
                    "#EXT-X-MEDIA-SEQUENCE:",
                    "#EXT-X-DISCONTINUITY",
                    "#EXT-X-ENDLIST",
                    "#EXT-X-PLAYLIST-TYPE:",
                    "#EXT-X-I-FRAMES-ONLY",
                    "#EXT-X-INDEPENDENT-SEGMENTS",
                    "#EXT-X-START:",
                    "#EXT-X-BYTERANGE:",
                    "#EXT-X-GAP",
                    "#EXT-X-MAP:",
                    "#EXT-X-KEY:",
                    "#EXT-X-SESSION-KEY:",
                    "#EXT-X-MEDIA:",
                    "#EXT-X-STREAM-INF:",
                    "#EXT-X-I-FRAME-STREAM-INF:",
                    "#EXT-X-PROGRAM-DATE-TIME:",
                    "#EXT-X-PART",
                    "#EXT-X-PRELOAD-HINT:",
                    "#EXT-X-SKIP:",
                    "#EXT-X-SERVER-CONTROL:",
                    "#EXT-X-RENDITION-REPORT:",
                ]
                .iter()
                .any(|tag| line.starts_with(tag))
            {
                continue;
            }
            if line.starts_with("#EXTINF:") {
                out.push_str(line.split(',').next().unwrap_or(line));
                out.push_str(",\n");
                continue;
            }
            if line.starts_with('#') {
                let mut rewritten = line.to_owned();
                for cap in re.captures_iter(line) {
                    let target = final_url
                        .join(&cap[1])
                        .map_err(|_| bad("Invalid HLS URI"))?;
                    let local = child_ticket(a, u, &c, target.as_str(), &t).await?;
                    rewritten = rewritten.replace(&cap[0], &format!("URI=\"{local}\""));
                }
                out.push_str(&rewritten);
            } else if !line.trim().is_empty() {
                let target = final_url
                    .join(line.trim())
                    .map_err(|_| bad("Invalid HLS URI"))?;
                out.push_str(&child_ticket(a, u, &c, target.as_str(), &t).await?);
            }
            out.push('\n');
        }
        drop(permit);
        return Ok(([("content-type", "application/vnd.apple.mpegurl")], out).into_response());
    }
    if t.kind == "subtitle" {
        let b = bounded(r, 2 * 1024 * 1024).await?;
        let mut s = String::from_utf8(b).map_err(|_| bad("Subtitle must be UTF-8 VTT or SRT"))?;
        s = s
            .trim_start_matches('\u{feff}')
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        if !s.trim_start().starts_with("WEBVTT") {
            let re = regex::Regex::new(r"(\d\d:\d\d:\d\d),(\d{3})").unwrap();
            s = format!("WEBVTT\n\n{}", re.replace_all(&s, "$1.$2"));
        }
        s = s
            .trim_start_matches('\u{feff}')
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        if !s.ends_with("\n\n") {
            s.push_str("\n\n");
        }
        return Ok(([("content-type", "text/vtt; charset=utf-8")], s).into_response());
    }
    if t.kind == "image"
        && ![
            "image/jpeg",
            "image/png",
            "image/webp",
            "image/avif",
            "image/gif",
        ]
        .iter()
        .any(|s| ct.split(';').next() == Some(s))
    {
        return Err(bad("Unsupported image type"));
    }
    let stream = r.bytes_stream().map_err(std::io::Error::other);
    let stream = async_stream_owned(stream, permit, a.clone(), u.hash.clone(), c.revision);
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = status;
    for name in [
        "content-type",
        "content-length",
        "content-range",
        "accept-ranges",
        "etag",
        "last-modified",
    ] {
        if let Some(v) = headers.get(name) {
            response.headers_mut().insert(name, v.clone());
        }
    }
    Ok(response)
}
fn async_stream_owned<S>(
    s: S,
    p: tokio::sync::OwnedSemaphorePermit,
    a: App,
    session: String,
    revision: String,
) -> impl futures_util::Stream<Item = std::result::Result<axum::body::Bytes, std::io::Error>>
where
    S: futures_util::Stream<Item = std::result::Result<axum::body::Bytes, std::io::Error>> + Unpin,
{
    futures_util::stream::unfold(
        (s, p, a, session, revision, std::time::Instant::now()),
        |(mut s, p, a, session, revision, mut checked)| async move {
            if checked.elapsed() > Duration::from_secs(15) {
                let active=sqlx::query_scalar::<_,i64>("SELECT COUNT(*) FROM sessions s JOIN users u ON u.id=s.user_id WHERE s.hash=? AND s.expires>? AND s.seen>? AND u.suspended=0").bind(&session).bind(now()).bind(now()-7*86400).fetch_one(&a.db).await.unwrap_or(0);
                if active != 1
                    || a.config
                        .read()
                        .await
                        .as_ref()
                        .is_none_or(|c| c.revision != revision)
                {
                    return None;
                }
                checked = std::time::Instant::now();
            }
            s.next()
                .await
                .map(|v| (v, (s, p, a, session, revision, checked)))
        },
    )
}
async fn child_ticket(
    a: &App,
    u: &User,
    c: &Config,
    value: &str,
    parent: &Ticket,
) -> Result<String> {
    let headers = if url(value)?.origin() == url(&parent.url)?.origin() {
        parent.headers.clone()
    } else {
        HeaderMap::new()
    };
    let path = ticket(a, u, c, value, "video").await?;
    if !headers.is_empty() {
        let id = path.trim_start_matches("/api/media/");
        if let Some(mut info) = a.tickets.get(id).await {
            info.headers = headers;
            a.tickets.insert(id.into(), info).await;
        }
    }
    Ok(path)
}

pub fn resolve_media(base: &str, value: &str, image: bool) -> Result<Url> {
    let base = url(base)?;
    let mut u = base
        .join(value.trim())
        .map_err(|_| bad("Invalid media URL"))?;
    if image && u.scheme() == "http" {
        if u.port() == Some(80) {
            u.set_port(None).map_err(|_| bad("Invalid image port"))?;
        }
        u.set_scheme("https")
            .map_err(|_| bad("Invalid image protocol"))?;
    }
    url(u.as_str())
}
fn raster(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.len() > 16
        && &bytes[4..8] == b"ftyp"
        && (bytes[8..].windows(4).any(|b| b == b"avif" || b == b"avis"))
    {
        Some("image/avif")
    } else {
        None
    }
}
async fn image(a: &App, t: &Ticket) -> Result<Response> {
    let key = format!("{}:{}", t.revision, t.url);
    let (mime, bytes) = a
        .images
        .try_get_with(key, async {
            let _permit =
                tokio::time::timeout(Duration::from_secs(10), a.upstream.clone().acquire_owned())
                    .await
                    .map_err(|_| bad("Artwork queue timed out"))?
                    .map_err(|_| bad("Unavailable"))?;
            let bytes = tokio::time::timeout(Duration::from_secs(25), async {
                bounded(request(&t.url, Some(&t.headers)).await?, 4 * 1024 * 1024).await
            })
            .await
            .map_err(|_| bad("Artwork fetch timed out"))??;
            let mime =
                raster(&bytes).ok_or(bad("Upstream did not return supported raster artwork"))?;
            Ok::<_, Error>((mime.to_owned(), axum::body::Bytes::from(bytes)))
        })
        .await
        .map_err(|e| Error(e.0, e.1))?;
    Ok((
        [
            ("content-type", mime),
            ("cache-control", "private, max-age=600".into()),
        ],
        bytes,
    )
        .into_response())
}
