mod directory;
mod keyring_store;
mod loopback;
mod media;
mod previews;
mod session;
mod sync_views;
mod verify;

use crate::pending::{self, Pending};
use crate::{Action, AuthState, Backend, Directory, DirectoryQuery, Media, Preview, Snapshot};
use anyhow::{Context, Result, ensure};
use keyring_store::Secrets;
use matrix_sdk::{
    Client, ThreadingSupport,
    authentication::oauth::{
        ClientRegistrationData,
        registration::{ApplicationType, ClientMetadata, Localized, OAuthGrantType},
    },
    encryption::{BackupDownloadStrategy, EncryptionSettings},
    ruma::{ServerName, api::client::session::get_login_types::v3::LoginType, serde::Raw},
    utils::UrlOrQuery,
};
use matrix_sdk_ui::sync_service::SyncService;
use session::Session;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    net::TcpListener,
    process::Command,
    sync::{mpsc, watch},
    time::timeout,
};
use url::Url;

/// An action and the ticket of the intent it carries, if the UI already shows its result.
type Sent = (Action, Option<u64>);

pub struct MatrixBackend {
    actions: mpsc::Sender<Sent>,
    pending: Arc<Mutex<Pending>>,
    snapshots: watch::Receiver<Arc<Snapshot>>,
    media: Arc<media::MediaStore>,
    previews: Arc<previews::PreviewStore>,
    directory: Arc<directory::DirectoryStore>,
}

impl MatrixBackend {
    /// `on_change` runs on the backend thread after publication. Schedule a UI
    /// update there; don't block it or capture the backend itself.
    pub fn new(on_change: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        Self::spawn(None, Box::new(on_change))
    }

    /// Like [`Self::new`], keeping the session and encrypted store in `dir`
    /// instead of `$XDG_DATA_HOME/rixmat`, e.g. to run two accounts at once.
    pub fn with_data_dir(dir: PathBuf, on_change: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        Self::spawn(Some(dir), Box::new(on_change))
    }

    fn spawn(dir: Option<PathBuf>, on_change: Box<dyn Fn() + Send>) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let (actions, rx) = mpsc::channel(64);
        let (tx, snapshots) =
            watch::channel(Arc::new(Snapshot { auth: AuthState::Restoring, ..Default::default() }));
        let (media, media_rx) = media::MediaStore::new();
        let store = media.clone();
        let (previews, preview_rx) = previews::PreviewStore::new();
        let preview_store = previews.clone();
        let (directory, directory_rx) = directory::DirectoryStore::new();
        let directory_store = directory.clone();
        let pending = Arc::new(Mutex::new(Pending::default()));
        let actor_pending = pending.clone();
        std::thread::Builder::new().name("rixmat-matrix".into()).stack_size(8 * 1024 * 1024).spawn(
            move || {
                let mut actor = Actor {
                    rx,
                    tx,
                    on_change,
                    dir,
                    media: store,
                    media_rx,
                    previews: preview_store,
                    preview_rx,
                    directory: directory_store,
                    directory_rx,
                    pending: actor_pending,
                };
                runtime.block_on(actor.run());
            },
        )?;
        Ok(Self { actions, pending, snapshots, media, previews, directory })
    }
    pub fn subscribe(&self) -> watch::Receiver<Arc<Snapshot>> {
        self.snapshots.clone()
    }
}

impl Backend for MatrixBackend {
    fn snapshot(&self) -> Snapshot {
        let mut snap = self.snapshots.borrow().as_ref().clone();
        let mut pending = pending::lock(&self.pending);
        pending.prune(&snap);
        pending.overlay(&mut snap);
        snap
    }
    fn dispatch(&mut self, action: Action) {
        let shown = self.snapshot();
        let ticket = pending::lock(&self.pending).begin(&action, &shown);
        if self.actions.try_send((action, ticket)).is_err() {
            tracing::warn!("Matrix action queue full or closed");
            if let Some(ticket) = ticket {
                pending::lock(&self.pending).failed(ticket);
            }
        }
    }
    fn can_dispatch(&self, count: usize) -> bool {
        !self.actions.is_closed() && self.actions.capacity() >= count
    }
    fn media(&self, mxc_url: &str) -> Media {
        self.media.get(mxc_url)
    }
    fn link_preview(&self, url: &str) -> Preview {
        self.previews.get(url)
    }
    fn public_rooms(&self, query: &DirectoryQuery) -> Directory {
        self.directory.get(query)
    }
}

struct Actor {
    rx: mpsc::Receiver<Sent>,
    pending: Arc<Mutex<Pending>>,
    tx: watch::Sender<Arc<Snapshot>>,
    on_change: Box<dyn Fn() + Send>,
    dir: Option<PathBuf>,
    media: Arc<media::MediaStore>,
    media_rx: mpsc::UnboundedReceiver<media::Request>,
    previews: Arc<previews::PreviewStore>,
    preview_rx: mpsc::UnboundedReceiver<previews::Request>,
    directory: Arc<directory::DirectoryStore>,
    directory_rx: mpsc::UnboundedReceiver<directory::Request>,
}

impl Actor {
    /// An action that arrived while it couldn't run; its change rolls back.
    fn unsent(&self, ticket: Option<u64>) {
        if let Some(ticket) = ticket {
            pending::lock(&self.pending).failed(ticket);
        }
    }

    fn publish(&self, state: Snapshot) {
        self.tx.send_replace(Arc::new(state));
        (self.on_change)();
    }
    fn auth(&self, auth: AuthState) {
        if matches!(auth, AuthState::Failed(_)) {
            tracing::error!(cat = "matrix", op = "session", msg = "session failed");
        }
        self.publish(Snapshot { auth, ..Default::default() })
    }

    async fn run(&mut self) {
        let dir = match session::data_dir(self.dir.take()) {
            Ok(path) => path,
            Err(_) => {
                return self.auth(AuthState::Failed("Cannot open private data directory".into()));
            }
        };
        let Ok(lock) = std::fs::File::open(&dir) else {
            return self.auth(AuthState::Failed("Cannot open data directory".into()));
        };
        if lock.try_lock().is_err() {
            return self.auth(AuthState::Failed("Data directory already in use".into()));
        }
        let secrets = match keyring_store::open(&dir) {
            Ok(secrets) => secrets,
            Err(e) => return self.auth(auth_failure(&e, true)),
        };
        let mut next = restore(&dir, &secrets).await;
        let mut starting = true;
        'session: loop {
            let result = match next {
                Ok(Some(client)) => self.signed_in(&dir, &secrets, client).await,
                Ok(None) => Ok(()),
                Err(e) => Err(e),
            };
            self.auth(match result {
                Ok(()) => AuthState::SignedOut,
                Err(e) => auth_failure(&e, starting),
            });
            starting = false;
            let (homeserver, password) = loop {
                match self.rx.recv().await {
                    None => return,
                    Some((Action::SignIn { homeserver }, _)) => break (homeserver, None),
                    Some((Action::SignInPassword { homeserver, username, password }, _)) => {
                        break (homeserver, Some((username, password)));
                    }
                    Some((Action::SignOut, _)) => {
                        next = session::clear(&dir, &*secrets).map(|_| None);
                        continue 'session;
                    }
                    Some((_, ticket)) => self.unsent(ticket),
                }
            };
            let start = std::time::Instant::now();
            next = self.login(&dir, &secrets, &homeserver, password).await;
            rixmat_obs::record("sign_in", start.elapsed(), next.is_err());
        }
    }

    async fn login(
        &mut self,
        dir: &Path,
        secrets: &Secrets,
        homeserver: &str,
        password: Option<(String, String)>,
    ) -> Result<Option<Client>> {
        // Only reachable while signed out, so any saved session failed to restore:
        // replace it rather than leave the user unable to sign in again.
        session::clear(dir, &**secrets)?;
        let passphrase = format!("{:032x}{:032x}", rand::random::<u128>(), rand::random::<u128>());
        let builder = configure_server(builder(dir, &passphrase), homeserver.trim())?;
        let mut pending = None;
        let login = async {
            let client = builder.build().await.context("Can't reach that server")?;
            if let Some((username, password)) = password {
                client
                    .matrix_auth()
                    .login_username(username, &password)
                    .initial_device_display_name("Rixmat")
                    .request_refresh_token()
                    .send()
                    .await
                    .context("Password sign-in failed")?;
            } else {
                match browser_flow(&client).await? {
                    Flow::OAuth => {
                        let listener = TcpListener::bind("127.0.0.1:0").await?;
                        let uri: Url = format!("http://{}/callback", listener.local_addr()?).parse()?;
                        let mut metadata = ClientMetadata::new(
                            ApplicationType::Native,
                            vec![OAuthGrantType::AuthorizationCode { redirect_uris: vec![uri.clone()] }],
                            Localized::new("https://github.com/oskarrough/rixmat".parse()?, []),
                        );
                        metadata.client_name = Some(Localized::new("Rixmat".to_owned(), []));
                        let registration = ClientRegistrationData::new(Raw::new(&metadata)?);
                        let oauth = client.oauth();
                        let data = oauth
                            .login(uri, None, Some(registration), None)
                            .build()
                            .await
                            .context("Can't start browser sign-in")?;
                        pending = Some((oauth.clone(), data.state.clone()));
                        open_browser(&self.tx, &*self.on_change, data.url.to_string());
                        let query = loopback::receive(listener, data.state.secret(), &["code", "error"]).await?;
                        oauth.finish_login(UrlOrQuery::Query(query)).await.context("Browser sign-in failed")?;
                    }
                    Flow::Sso { idp } => {
                        let listener = TcpListener::bind("127.0.0.1:0").await?;
                        // Legacy SSO has no state parameter; the server appends
                        // loginToken to this URL, keeping ours.
                        let state = format!("{:032x}", rand::random::<u128>());
                        let redirect = format!("http://{}/callback?state={state}", listener.local_addr()?);
                        let auth = client.matrix_auth();
                        let url = auth
                            .get_sso_login_url(&redirect, idp.as_deref())
                            .await
                            .context("Can't start browser sign-in")?;
                        open_browser(&self.tx, &*self.on_change, url);
                        let query = loopback::receive(listener, &state, &["loginToken"]).await?;
                        let token = url::form_urlencoded::parse(query.as_bytes())
                            .find_map(|(k, v)| (k == "loginToken").then(|| v.into_owned()))
                            .context("Browser sign-in failed")?;
                        auth.login_token(&token)
                            .initial_device_display_name("Rixmat")
                            .request_refresh_token()
                            .send()
                            .await
                            .context("Browser sign-in failed")?;
                    }
                }
            }
            Session::save(&**secrets, &client, &passphrase).context("Can't save session")?;
            Session::callbacks(secrets, &client, passphrase)?;
            Ok(client)
        };
        let result = interruptible(&mut self.rx, login).await;
        if !matches!(result, Ok(Some(_)))
            && let Some((oauth, state)) = pending
        {
            oauth.abort_login(&state).await;
        }
        result
    }

    async fn signed_in(&mut self, dir: &Path, secrets: &Secrets, client: Client) -> Result<()> {
        let sync = SyncService::builder(client.clone()).build().await.context("Cannot start sync")?;
        sync.start().await;
        let mut verifier = verify::Verifier::new(&client);
        let me = client.user_id().context("Session has no user")?;
        let mut state = Snapshot {
            auth: AuthState::SignedIn,
            user_id: me.to_string(),
            user_name: me.localpart().to_owned(),
            ..Default::default()
        };
        let mut views =
            sync_views::Views::start(
                client.clone(),
                sync.room_list_service(),
                self.media.clone(),
                self.pending.clone(),
                &state,
            )
            .await;
        let signed_out = loop {
            state.verify = verifier.state();
            self.publish(state.clone());
            tokio::select! {
                wake = verifier.wake() => verifier.apply(wake).await,
                update = views.next() => views.apply(update, &mut state).await,
                Some(request) = self.media_rx.recv() => match request {
                    media::Request::Fetch(mxc_url) => self.media.fetch(&client, mxc_url),
                    media::Request::Landed => (),
                },
                Some(request) = self.preview_rx.recv() => match request {
                    previews::Request::Fetch(url) => self.previews.fetch(&client, url),
                    previews::Request::Landed => (),
                },
                Some(request) = self.directory_rx.recv() => match request {
                    directory::Request::Fetch { key, since } => self.directory.fetch(&client, key, since),
                    directory::Request::Landed => (),
                },
                action = self.rx.recv() => match action {
                    Some((Action::SignOut, _)) => break true,
                    None => break false,
                    Some((Action::DismissError, _)) => state.last_error = None,
                    Some((action, _)) if action.is_verification() => verifier.dispatch(action).await,
                    Some((action, ticket)) => views.dispatch(action, ticket, &mut state).await,
                }
            }
        };
        drop(views);
        drop(verifier);
        pending::lock(&self.pending).clear();
        self.media.clear();
        self.previews.clear();
        self.directory.clear();
        // An idle sync can sit in a 30 s long-poll; dropping the service ends it anyway.
        let _ = timeout(Duration::from_secs(3), sync.stop()).await;
        drop(sync);
        if !signed_out {
            return Ok(());
        }
        let _ = timeout(Duration::from_secs(5), client.logout()).await;
        drop(client);
        session::clear(dir, &**secrets)
    }
}

/// Shows the waiting screen with `url` and opens it in the default browser.
fn open_browser(tx: &watch::Sender<Arc<Snapshot>>, on_change: &dyn Fn(), url: String) {
    tx.send_replace(Arc::new(Snapshot {
        auth: AuthState::SigningIn { auth_url: url.clone() },
        ..Default::default()
    }));
    on_change();
    tokio::spawn(async move {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        if !Command::new(opener).arg(&url).status().await.is_ok_and(|s| s.success()) {
            tracing::warn!("Open the sign-in link manually");
        }
    });
}

enum Flow {
    OAuth,
    /// Legacy `m.login.sso`; with one provider we skip the server's picker.
    Sso { idp: Option<String> },
}

/// The server offers password sign-in but no browser flow.
#[derive(Debug)]
struct PasswordOnly;

impl std::fmt::Display for PasswordOnly {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("This server doesn't offer browser sign-in. Sign in with your password.")
    }
}

impl std::error::Error for PasswordOnly {}

/// OAuth (the server or its auth service publishes metadata), else legacy SSO.
async fn browser_flow(client: &Client) -> Result<Flow> {
    match client.oauth().server_metadata().await {
        Ok(_) => return Ok(Flow::OAuth),
        Err(e) if e.is_not_supported() => (),
        Err(e) => return Err(e).context("Can't check how this server signs in"),
    }
    let types = client.matrix_auth().get_login_types().await.context("Can't check how this server signs in")?;
    pick_flow(&types.flows)
}

fn pick_flow(flows: &[LoginType]) -> Result<Flow> {
    if let Some(sso) = flows.iter().find_map(|f| match f {
        LoginType::Sso(sso) => Some(sso),
        _ => None,
    }) {
        let idp = match sso.identity_providers.as_slice() {
            [one] => Some(one.id.clone()),
            _ => None,
        };
        return Ok(Flow::Sso { idp });
    }
    if flows.iter().any(|f| matches!(f, LoginType::Password(_))) {
        return Err(PasswordOnly.into());
    }
    anyhow::bail!("This server offers no sign-in Rixmat supports")
}

async fn interruptible<T>(
    rx: &mut mpsc::Receiver<Sent>,
    login: impl Future<Output = Result<T>>,
) -> Result<Option<T>> {
    let login = timeout(Duration::from_secs(600), login);
    tokio::pin!(login);
    loop {
        tokio::select! {
            biased;
            action=rx.recv()=>if matches!(action,None|Some((Action::CancelSignIn|Action::SignOut,_))){return Ok(None)},
            result=&mut login=>return result.map_err(|_| anyhow::anyhow!("Sign-in expired"))?.map(Some),
        }
    }
}

fn configure_server(builder: matrix_sdk::ClientBuilder, server: &str) -> Result<matrix_sdk::ClientBuilder> {
    if server.contains("://") {
        let url = Url::parse(server).context("Invalid homeserver URL")?;
        let local = match url.host() {
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            Some(url::Host::Domain("localhost")) => true,
            _ => false,
        };
        ensure!(url.scheme() == "https" || (url.scheme() == "http" && local), "Use HTTPS outside localhost");
        Ok(builder.homeserver_url(url))
    } else {
        let name = ServerName::parse(if server.is_empty() { "matrix.org" } else { server })
            .context("Enter a Matrix server name")?;
        Ok(builder.server_name(&name))
    }
}

fn builder(dir: &Path, key: &str) -> matrix_sdk::ClientBuilder {
    Client::builder()
        .sqlite_store(dir.join("store"), Some(key))
        .handle_refresh_tokens()
        .with_encryption_settings(EncryptionSettings {
            backup_download_strategy: BackupDownloadStrategy::OneShot,
            ..Default::default()
        })
        .with_threading_support(ThreadingSupport::Enabled { with_subscriptions: false })
}

/// A missing keyring daemon on startup is a calm state, not a failed action;
/// after the user acts, or when a keyring is locked or failing, it stays an error.
fn auth_failure(error: &anyhow::Error, starting: bool) -> AuthState {
    let keyring = error.chain().find_map(|cause| cause.downcast_ref::<keyring_store::KeyringUnavailable>());
    match keyring {
        Some(k) if starting && k.problem() == keyring_store::KeyringProblem::NoDaemon => {
            AuthState::Notice(k.to_string())
        }
        Some(k) => AuthState::Failed(k.to_string()),
        None if error.downcast_ref::<PasswordOnly>().is_some() => AuthState::PasswordOnly(PasswordOnly.to_string()),
        None => AuthState::Failed(short_error(error)),
    }
}

/// The outermost context plus the one detail that explains it: the server's own
/// message when it sent one, else the innermost cause. Skips the restatements
/// in between, and the detail when it only repeats the headline.
fn short_error(error: &anyhow::Error) -> String {
    let head = error.to_string();
    let server = error.chain().find_map(|cause| {
        let api = cause
            .downcast_ref::<matrix_sdk::Error>()
            .and_then(|e| e.as_client_api_error())
            .or_else(|| cause.downcast_ref::<matrix_sdk::HttpError>().and_then(|e| e.as_client_api_error()))?;
        match &api.body {
            matrix_sdk::ruma::api::error::ErrorBody::Standard(body) => Some(body.message.clone()),
            _ => None,
        }
    });
    let detail = server.or_else(|| error.chain().nth(1).map(|_| error.root_cause().to_string()));
    match detail {
        Some(d) if !d.is_empty() && !head.contains(&d) && !d.contains(&head) => format!("{head}: {d}"),
        Some(d) if d.contains(&head) => d,
        _ => head,
    }
}

async fn restore(dir: &Path, secrets: &Secrets) -> Result<Option<Client>> {
    let Some(saved) = Session::load(&**secrets).context("Cannot read saved session")? else {
        return Ok(None);
    };
    let client = builder(dir, &saved.passphrase)
        .homeserver_url(saved.homeserver)
        .build()
        .await
        .context("Cannot open saved store")?;
    Session::callbacks(secrets, &client, saved.passphrase)?;
    client.restore_session(saved.auth).await.context("Cannot restore session")?;
    Ok(Some(client))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_local_servers_can_use_http() {
        for server in ["", "matrix.org", "http://127.0.0.1:8008", "https://example.org"] {
            assert!(configure_server(Client::builder(), server).is_ok());
        }
        assert!(configure_server(Client::builder(), "http://example.org").is_err());
    }
    #[test]
    fn keyring_failures_map_to_short_text() {
        let make = |problem| {
            anyhow::Error::new(keyring_store::KeyringUnavailable::new(
                problem,
                Box::new(std::io::Error::other("zbus error: ServiceUnknown")),
            ))
            .context("Cannot read saved session")
        };
        let missing = make(keyring_store::KeyringProblem::NoDaemon);
        match auth_failure(&missing, true) {
            AuthState::Notice(text) => {
                assert!(!text.to_ascii_lowercase().contains("zbus"));
                assert!(!text.to_ascii_lowercase().contains("dbus"));
                assert!(text.contains("no system keyring is running"));
            }
            other => panic!("expected notice, got {other:?}"),
        }
        assert!(matches!(auth_failure(&missing, false), AuthState::Failed(text) if !text.contains("zbus")));
        let locked = make(keyring_store::KeyringProblem::LockedOrFailed);
        assert!(
            matches!(auth_failure(&locked, true), AuthState::Failed(text) if text.contains("System keyring unavailable"))
        );
    }

    fn flows(json: &str) -> Vec<LoginType> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn legacy_sso_servers_get_browser_sign_in() {
        // synapse.hwww.org's GET /login, which has no OAuth metadata.
        let hwww = flows(
            r#"[{"type":"m.login.sso","identity_providers":[{"id":"oidc-sso","name":"SSO"}]},
            {"type":"m.login.token"},{"type":"m.login.password"},{"type":"m.login.application_service"}]"#,
        );
        assert!(matches!(pick_flow(&hwww), Ok(Flow::Sso { idp: Some(id) }) if id == "oidc-sso"));
        let many = flows(
            r#"[{"type":"m.login.sso","identity_providers":[{"id":"a","name":"A"},{"id":"b","name":"B"}]}]"#,
        );
        assert!(matches!(pick_flow(&many), Ok(Flow::Sso { idp: None })));
        let password = pick_flow(&flows(r#"[{"type":"m.login.password"}]"#)).err().unwrap();
        assert!(matches!(auth_failure(&password, false), AuthState::PasswordOnly(_)));
        assert!(pick_flow(&flows(r#"[{"type":"m.login.token"}]"#)).is_err());
    }

    #[test]
    fn sign_in_errors_do_not_repeat_themselves() {
        let error = anyhow::anyhow!("OAuth 2.0 is not supported by the homeserver")
            .context("authorization server discovery failed")
            .context("Can't start browser sign-in");
        assert_eq!(short_error(&error), "Can't start browser sign-in: OAuth 2.0 is not supported by the homeserver");
        let same = anyhow::anyhow!("Sign-in expired").context("Sign-in expired");
        assert_eq!(short_error(&same), "Sign-in expired");
    }

    #[tokio::test]
    async fn cancellation_releases_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, mut rx) = mpsc::channel(1);
        let cancel = async {
            tokio::task::yield_now().await;
            tx.send((Action::CancelSignIn, None)).await.unwrap()
        };
        let (result, ()) = tokio::join!(interruptible(&mut rx, loopback::receive(listener, "state", &["code"])), cancel);
        assert!(result.unwrap().is_none());
        assert!(TcpListener::bind(addr).await.is_ok());
    }
}
