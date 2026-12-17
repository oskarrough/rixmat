//! GIF search and download, independent of Matrix.
//!
//! Without an API key, searches go through Raycast's keyless Giphy proxy;
//! with one, they go straight to Giphy's official search endpoint. Both
//! answer in Giphy's response shape.

use matrix_sdk::reqwest;
use serde::Deserialize;
use url::Url;

pub const RAYCAST_PROXY_URL: &str = "https://gif-search.raycast.com/api/giphy";
pub const GIPHY_SEARCH_URL: &str = "https://api.giphy.com/v1/gifs/search";
/// Largest GIF `fetch_bytes` will download.
pub const DEFAULT_MAX_BYTES: u64 = 15 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GifResult {
    pub id: String,
    pub title: String,
    pub alt_text: String,
    pub preview_url: String,
    pub original_url: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub size: Option<u64>,
}

#[derive(Clone)]
pub struct GifClient {
    http: reqwest::Client,
    api_key: Option<String>,
    base_url: String,
    max_bytes: u64,
}

/// Never prints the API key.
impl std::fmt::Debug for GifClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GifClient")
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("base_url", &self.base_url)
            .field("max_bytes", &self.max_bytes)
            .finish_non_exhaustive()
    }
}

/// A request error without its URL, whose query can carry the API key.
fn failed(what: &str, e: reqwest::Error) -> String {
    format!("{what}: {}", e.without_url())
}

impl GifClient {
    /// `None` uses the keyless Raycast proxy; `Some(key)` the official Giphy API.
    pub fn new(api_key: Option<String>) -> Self {
        let api_key = api_key.filter(|k| !k.trim().is_empty());
        let base_url = if api_key.is_some() { GIPHY_SEARCH_URL } else { RAYCAST_PROXY_URL };
        Self {
            http: reqwest::Client::new(),
            api_key,
            base_url: base_url.to_owned(),
            max_bytes: DEFAULT_MAX_BYTES,
        }
    }

    /// Reads `GIPHY_API_KEY` from the environment.
    pub fn from_env() -> Self {
        Self::new(std::env::var("GIPHY_API_KEY").ok())
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Whether searches go through the keyless proxy because no API key is set.
    pub fn keyless(&self) -> bool {
        self.api_key.is_none()
    }

    fn search_url(&self, query: &str, limit: usize, offset: usize) -> Result<Url, String> {
        let mut url = Url::parse(&self.base_url).map_err(|e| format!("bad GIF base url: {e}"))?;
        {
            let mut q = url.query_pairs_mut();
            if let Some(key) = &self.api_key {
                q.append_pair("api_key", key);
            }
            q.append_pair("q", query)
                .append_pair("limit", &limit.to_string())
                .append_pair("offset", &offset.to_string());
        }
        Ok(url)
    }

    pub async fn search(&self, query: &str, limit: usize, offset: usize) -> Result<Vec<GifResult>, String> {
        let url = self.search_url(query, limit, offset)?;
        check_url(url.as_str())?;
        let resp = self.http.get(url).send().await.map_err(|e| failed("GIF search failed", e))?;
        let status = resp.status();
        if !status.is_success() {
            return Err(format!("GIF search failed: HTTP {status}"));
        }
        let body = resp.bytes().await.map_err(|e| failed("GIF search failed", e))?;
        parse_search_response(&body)
    }

    /// Downloads a GIF, refusing non-https URLs (http is allowed on loopback)
    /// and anything over the size cap.
    pub async fn fetch_bytes(&self, url: &str) -> Result<Vec<u8>, String> {
        check_url(url)?;
        let mut resp = self.http.get(url).send().await.map_err(|e| failed("GIF download failed", e))?;
        let status = resp.status();
        if !status.is_success() {
            return Err(format!("GIF download failed: HTTP {status}"));
        }
        if let Some(len) = resp.content_length()
            && len > self.max_bytes
        {
            return Err(too_large(self.max_bytes));
        }
        let mut out = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| failed("GIF download failed", e))? {
            if (out.len() + chunk.len()) as u64 > self.max_bytes {
                return Err(too_large(self.max_bytes));
            }
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }
}

fn too_large(max: u64) -> String {
    format!("GIF is larger than {} MB", max / (1024 * 1024))
}

fn check_url(raw: &str) -> Result<(), String> {
    let url = Url::parse(raw).map_err(|e| format!("bad GIF url: {e}"))?;
    match url.scheme() {
        "https" => Ok(()),
        "http" if is_loopback(&url) => Ok(()),
        s => Err(format!("refusing {s} GIF url; https only")),
    }
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

#[derive(Deserialize)]
struct SearchResponse {
    #[serde(default)]
    data: Vec<RawGif>,
}

#[derive(Deserialize)]
struct RawGif {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    alt_text: Option<String>,
    #[serde(default, deserialize_with = "lenient_bool")]
    is_sticker: bool,
    images: RawImages,
}

#[derive(Deserialize)]
struct RawImages {
    original: RawImage,
    #[serde(default)]
    preview_gif: Option<RawImage>,
    #[serde(default)]
    fixed_width: Option<RawImage>,
}

#[derive(Deserialize)]
struct RawImage {
    url: String,
    #[serde(default)]
    width: Option<NumOrStr>,
    #[serde(default)]
    height: Option<NumOrStr>,
    #[serde(default)]
    size: Option<NumOrStr>,
}

/// Giphy sends dimensions and sizes as strings; accept numbers too.
#[derive(Deserialize)]
#[serde(untagged)]
enum NumOrStr {
    Num(u64),
    Str(String),
}

impl NumOrStr {
    fn as_u64(&self) -> Option<u64> {
        match self {
            NumOrStr::Num(n) => Some(*n),
            NumOrStr::Str(s) => s.trim().parse().ok(),
        }
    }
}

fn lenient_bool<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum B {
        Bool(bool),
        Num(u64),
        Str(String),
    }
    Ok(match Option::<B>::deserialize(d)? {
        Some(B::Bool(b)) => b,
        Some(B::Num(n)) => n != 0,
        Some(B::Str(s)) => s == "1" || s.eq_ignore_ascii_case("true"),
        None => false,
    })
}

fn parse_search_response(body: &[u8]) -> Result<Vec<GifResult>, String> {
    let resp: SearchResponse =
        serde_json::from_slice(body).map_err(|e| format!("bad GIF search response: {e}"))?;
    Ok(resp
        .data
        .into_iter()
        .filter(|g| !g.is_sticker)
        .map(|g| {
            let alt_text = g.alt_text.filter(|a| !a.trim().is_empty()).unwrap_or_else(|| g.title.clone());
            let o = &g.images.original;
            let preview_url = g
                .images
                .preview_gif
                .as_ref()
                .or(g.images.fixed_width.as_ref())
                .map_or_else(|| o.url.clone(), |p| p.url.clone());
            GifResult {
                width: o.width.as_ref().and_then(NumOrStr::as_u64).map(|n| n as u32),
                height: o.height.as_ref().and_then(NumOrStr::as_u64).map(|n| n as u32),
                size: o.size.as_ref().and_then(NumOrStr::as_u64),
                original_url: o.url.clone(),
                preview_url,
                alt_text,
                title: g.title,
                id: g.id,
            }
        })
        .collect())
}

/// Runs `work` on its own thread, for callers without an async runtime, and
/// hands the result to `done` there.
pub fn in_background<T: Send + 'static>(
    work: impl Future<Output = Result<T, String>> + Send + 'static,
    done: impl FnOnce(Result<T, String>) + Send + 'static,
) {
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("GIF worker failed: {e}"))
            .and_then(|rt| rt.block_on(work));
        done(result);
    });
}

/// Downloads every `(key, url)` at once on one background thread and hands
/// each answer to `each` as it lands, for preview grids that fill in.
pub fn fetch_each(
    client: GifClient,
    items: Vec<(String, String)>,
    each: impl Fn(String, Result<Vec<u8>, String>) + Send + 'static,
) {
    in_background(
        async move {
            let mut set = tokio::task::JoinSet::new();
            for (key, url) in items {
                let client = client.clone();
                set.spawn(async move { (key, client.fetch_bytes(&url).await) });
            }
            while let Some(done) = set.join_next().await {
                if let Ok((key, bytes)) = done {
                    each(key, bytes);
                }
            }
            Ok(())
        },
        |_: Result<(), String>| {},
    );
}

/// `"/gif cats"` → `Some("cats")`, and a bare `"/gif"` → `Some("")`, so the
/// command never goes out as text; `/giffy` doesn't count.
pub fn parse_gif_command(input: &str) -> Option<&str> {
    let rest = input.trim_start().strip_prefix("/gif")?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Serves `body` to every request and records each request line.
    async fn mock(body: Vec<u8>, content_type: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 1024];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
                let req = String::from_utf8_lossy(&buf);
                log.lock().unwrap().push(req.lines().next().unwrap_or_default().to_owned());
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&body).await;
                let _ = sock.shutdown().await;
            }
        });
        (format!("http://{addr}"), seen)
    }

    const SAMPLE: &str = r#"{"data":[
        {"id":"a","title":"Cat GIF","alt_text":"a cat waves","is_sticker":0,
         "images":{"original":{"url":"https://x/a.gif","width":"480","height":"270","size":"12345"},
                   "preview_gif":{"url":"https://x/a-prev.gif"}}},
        {"id":"s","title":"Sticker","is_sticker":1,
         "images":{"original":{"url":"https://x/s.gif"}}},
        {"id":"b","title":"Dog GIF","alt_text":"","is_sticker":false,
         "images":{"original":{"url":"https://x/b.gif","width":200,"height":100}}}
    ]}"#;

    #[tokio::test]
    async fn raycast_proxy_query_has_no_key() {
        let (base, seen) = mock(SAMPLE.into(), "application/json").await;
        let client = GifClient::new(None).with_base_url(format!("{base}/api/giphy"));
        client.search("happy cat", 10, 20).await.unwrap();
        assert_eq!(seen.lock().unwrap()[0], "GET /api/giphy?q=happy+cat&limit=10&offset=20 HTTP/1.1");
        assert_eq!(GifClient::new(None).base_url(), RAYCAST_PROXY_URL);
    }

    #[tokio::test]
    async fn official_api_query_carries_key() {
        let (base, seen) = mock(SAMPLE.into(), "application/json").await;
        let client = GifClient::new(Some("KEY".into())).with_base_url(format!("{base}/v1/gifs/search"));
        client.search("dog", 5, 0).await.unwrap();
        assert_eq!(
            seen.lock().unwrap()[0],
            "GET /v1/gifs/search?api_key=KEY&q=dog&limit=5&offset=0 HTTP/1.1"
        );
        assert_eq!(GifClient::new(Some("K".into())).base_url(), GIPHY_SEARCH_URL);
        assert_eq!(GifClient::new(Some(" ".into())).base_url(), RAYCAST_PROXY_URL);
    }

    #[tokio::test]
    async fn filters_stickers_and_falls_back_to_title() {
        let (base, _) = mock(SAMPLE.into(), "application/json").await;
        let got = GifClient::new(None).with_base_url(base).search("x", 10, 0).await.unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(
            got[0],
            GifResult {
                id: "a".into(),
                title: "Cat GIF".into(),
                alt_text: "a cat waves".into(),
                preview_url: "https://x/a-prev.gif".into(),
                original_url: "https://x/a.gif".into(),
                width: Some(480),
                height: Some(270),
                size: Some(12345),
            }
        );
        assert_eq!(got[1].id, "b");
        assert_eq!(got[1].alt_text, "Dog GIF");
        assert_eq!(got[1].preview_url, "https://x/b.gif");
        assert_eq!((got[1].width, got[1].height, got[1].size), (Some(200), Some(100), None));
    }

    #[tokio::test]
    async fn fetch_bytes_downloads_and_caps() {
        let gif = b"GIF89a-not-really".to_vec();
        let (base, _) = mock(gif.clone(), "image/gif").await;
        let url = format!("{base}/a.gif");
        assert_eq!(GifClient::new(None).fetch_bytes(&url).await.unwrap(), gif);
        let err = GifClient::new(None).with_max_bytes(4).fetch_bytes(&url).await.unwrap_err();
        assert!(err.contains("larger"), "{err}");
    }

    #[tokio::test]
    async fn fetch_bytes_refuses_plain_http_off_loopback() {
        let err = GifClient::new(None).fetch_bytes("http://example.com/a.gif").await.unwrap_err();
        assert!(err.contains("https only"), "{err}");
        assert!(GifClient::new(None).fetch_bytes("ftp://x/a.gif").await.is_err());
    }

    #[tokio::test]
    async fn fetch_each_reports_every_download() {
        let (base, _) = mock(b"GIF89a".to_vec(), "image/gif").await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let items = vec![("a".into(), format!("{base}/a.gif")), ("b".into(), "ftp://x/b.gif".into())];
        fetch_each(GifClient::new(None), items, move |key, bytes| {
            let _ = tx.send((key, bytes.is_ok()));
        });
        let mut got = vec![rx.recv().await.unwrap(), rx.recv().await.unwrap()];
        got.sort();
        assert_eq!(got, [("a".to_owned(), true), ("b".to_owned(), false)]);
    }

    #[test]
    fn debug_hides_the_api_key() {
        let shown = format!("{:?}", GifClient::new(Some("SECRET-KEY".into())));
        assert!(!shown.contains("SECRET-KEY") && shown.contains("<redacted>"), "{shown}");
    }

    #[tokio::test]
    async fn errors_never_carry_the_api_key() {
        // Nothing listens on port 9, so the request fails with a connect error.
        let client = GifClient::new(Some("SECRET-KEY".into())).with_base_url("http://127.0.0.1:9/search");
        let err = client.search("cats", 1, 0).await.unwrap_err();
        assert!(err.starts_with("GIF search failed") && !err.contains("SECRET-KEY"), "{err}");
    }

    #[test]
    fn gif_command() {
        assert_eq!(parse_gif_command("/gif cats"), Some("cats"));
        assert_eq!(parse_gif_command("  /gif   happy dance  "), Some("happy dance"));
        assert_eq!(parse_gif_command("/gif"), Some(""));
        assert_eq!(parse_gif_command("/gif   "), Some(""));
        assert_eq!(parse_gif_command("/giffy cats"), None);
        assert_eq!(parse_gif_command("hello /gif cats"), None);
    }
}
