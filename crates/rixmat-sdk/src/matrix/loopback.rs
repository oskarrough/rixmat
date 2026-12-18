use anyhow::{Result, bail};
use std::time::Duration;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use url::form_urlencoded;

/// The callback's query once it carries `state` and one of `keys`
/// (OAuth sends `code` or `error`, legacy SSO `loginToken`).
fn query(line: &str, state: &str, keys: &[&str]) -> Option<String> {
    let query = line.strip_prefix("GET /callback?")?.split_once(" HTTP/1.")?.0;
    let mut params = form_urlencoded::parse(query.as_bytes());
    let valid = params.clone().any(|(k, v)| k == "state" && v == state)
        && params.any(|(k, _)| keys.contains(&&*k));
    valid.then(|| query.to_owned())
}

async fn read(mut socket: TcpStream, state: &str, keys: &[&str]) -> Option<String> {
    let mut line = String::new();
    BufReader::new((&mut socket).take(16384)).read_line(&mut line).await.ok()?;
    let result = query(&line, state, keys);
    let response = if result.is_some() {
        "200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nReturn to Rixmat to check sign-in."
    } else {
        "400 Bad Request\r\nConnection: close\r\n\r\n"
    };
    let _ = socket.write_all(format!("HTTP/1.1 {response}").as_bytes()).await;
    result
}

pub(super) async fn receive(listener: TcpListener, state: &str, keys: &[&str]) -> Result<String> {
    loop {
        let (socket, peer) = listener.accept().await?;
        if !peer.ip().is_loopback() {
            bail!("Unexpected callback address")
        }
        if let Ok(Some(query)) = timeout(Duration::from_secs(3), read(socket, state, keys)).await {
            return Ok(query);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn callback_requires_path_and_state_and_preserves_escapes() {
        const OAUTH: &[&str] = &["code", "error"];
        let line = "GET /callback?code=a%2Bb&state=ab%2F HTTP/1.1\r\n";
        assert_eq!(query(line, "ab/", OAUTH).as_deref(), Some("code=a%2Bb&state=ab%2F"));
        assert!(query(line, "other", OAUTH).is_none());
        assert!(query("GET /?code=a&state=x HTTP/1.1", "x", OAUTH).is_none());
        assert!(query("GET /callback?error=denied&state=x HTTP/1.1", "x", OAUTH).is_some());
        let sso = "GET /callback?state=x&loginToken=t HTTP/1.1";
        assert!(query(sso, "x", &["loginToken"]).is_some());
        assert!(query(sso, "x", OAUTH).is_none());
    }
}
