//! The adapter: the contract's calls, and the settings app's.
//!
//! On disk, `account.json` names the account and the directory that holds everything else of it:
//! `session` and `store/`, both encrypted, and `key` when there is no keyring to keep it in.

use crate::{
    Events,
    interface::{contract::*, *},
    secrets::{self, Key, KeyIn},
    session::{Link, Session},
    verify::Verification,
};
use matrix_sdk::{
    Client, ThreadingSupport,
    authentication::{
        AuthSession, SessionTokens,
        matrix::MatrixSession,
        oauth::{
            DeviceCodeLoginError, OAuthSession,
            registration::{ApplicationType, ClientMetadata, Localized, OAuthGrantType},
        },
    },
    cross_process_lock::CrossProcessLockConfig,
    encryption::{
        BackupDownloadStrategy, EncryptionSettings,
        recovery::{RecoveryError, RecoveryState},
        secret_storage::SecretStorageError,
    },
    reqwest::Url,
    ruma::{
        UserId,
        api::{
            client::{room::create_room, session::get_login_types::v3::LoginType},
            error::ErrorKind,
        },
        events::{InitialStateEvent, room::encryption::RoomEncryptionEventContent},
        serde::Raw,
    },
    sliding_sync::{Version as SlidingSyncVersion, VersionBuilder},
    store::RoomLoadSettings,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{runtime::Runtime, sync::watch, time::timeout};

pub const SETTINGS_APP: &str = "hurdling_cats_matrix_ui";
const APP: &str = "Hurdling Cats";
const HOME_PAGE: &str = "https://github.com/marclawclaw/hurdling-cats";
const SERVER: Duration = Duration::from_secs(60);
/// The hub reads the list of a connected adapter at least twice in this time.
const HUB_READS: Duration = Duration::from_secs(75);

pub struct Adapter {
    inner: Arc<Inner>,
    // Last, so what runs on it goes first.
    rt: Option<Runtime>,
}

struct Inner {
    dir: PathBuf,
    events: Arc<dyn Events>,
    state: Mutex<State>,
    /// Bumped to stop the login that is under way.
    cancel: watch::Sender<()>,
}

struct State {
    phase: Phase,
    login: Login,
    /// One thing at a time: a login, a recovery, a logout, or a new room.
    busy: Option<Busy>,
    error: Option<String>,
    keyring: Option<bool>,
    /// When the hub last read the chats.
    hub_read: Option<Instant>,
}

enum Phase {
    /// Reading the account's files.
    Opening(Known),
    Empty,
    /// The account is there but can't be opened, and why.
    Shut(Known, String),
    In(Known, Arc<Session>),
}

/// `account.json`: what can be known without the key.
#[derive(Clone, Serialize, Deserialize)]
struct Known {
    user: String,
    /// Names the account's directory, and its key in the keyring.
    id: String,
    key_in: KeyIn,
    /// Whether others are told what we have read.
    #[serde(default = "yes")]
    receipts: bool,
}

fn yes() -> bool {
    true
}

/// The encrypted `session` file.
#[derive(Serialize, Deserialize)]
struct Saved {
    homeserver: String,
    stable_sync: bool,
    session: SavedSession,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedSession {
    Password(MatrixSession),
    Oauth(OAuthSession),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Busy {
    Looking,
    LoggingIn,
    Recovering,
    LoggingOut,
    CreatingRoom,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Login {
    /// A server has to be named.
    #[default]
    Server,
    /// The server is known and says how to log in.
    Ready { homeserver: String, method: Method, user: String },
    /// The person approves the login on the server's page.
    Approve { homeserver: String, url: String, code: String, expires_ms: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Oauth,
    Password,
}

/// Everything the settings app shows. Holds no secret.
#[derive(Debug, Serialize)]
pub struct Settings {
    pub account: Option<LoggedIn>,
    pub login: Login,
    pub busy: Option<Busy>,
    pub error: Option<String>,
    /// Where the account's key is, or would be. `None` until known.
    pub key_in: Option<KeyIn>,
    /// Whether Hurdling Cats shows this account.
    pub in_hub: bool,
}

#[derive(Debug, Serialize)]
pub struct LoggedIn {
    pub id: String,
    pub name: Option<String>,
    pub state: AccountState,
    /// Whether the account's files could be opened. The fields below are only known then.
    pub open: bool,
    pub homeserver: Option<String>,
    pub device: Option<String>,
    pub method: Option<Method>,
    pub verified: Option<bool>,
    /// Whether old message keys can be fetched with a recovery key.
    pub recovery: Option<Recovery>,
    /// The name others see this device under.
    pub device_name: Option<String>,
    pub verification: Option<Verification>,
    /// Whether others are told what we have read.
    pub receipts: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Recovery {
    Unknown,
    /// The account has no recovery key.
    None,
    /// The recovery key has to be entered.
    Needed,
    Done,
}

type Told<T> = std::result::Result<T, String>;

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn unavailable(why: impl Into<String>) -> Error {
    Error::new(Code::Unavailable, why)
}

impl Adapter {
    /// Answers at once; an account left here earlier opens in the background.
    pub fn open(dir: &Path, events: Arc<dyn Events>) -> Told<Self> {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().map_err(text)?;
        let known: Option<Known> = match fs::read(dir.join("account.json")) {
            Ok(json) => Some(serde_json::from_slice(&json).map_err(|e| format!("account.json is damaged: {e}"))?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            // Taking this for "no account" would remove its files as leftovers.
            Err(e) => return Err(format!("account.json can't be read: {e}")),
        };
        let inner = Arc::new(Inner {
            dir: dir.to_owned(),
            events,
            state: Mutex::new(State {
                phase: known.clone().map_or(Phase::Empty, Phase::Opening),
                login: Login::Server,
                busy: None,
                error: None,
                keyring: None,
                hub_read: None,
            }),
            cancel: watch::Sender::new(()),
        });
        inner.remove_leftovers(known.as_ref());
        let task = inner.clone();
        rt.spawn(async move {
            match known {
                Some(account) => task.reopen(account).await,
                None => {
                    let keyring = secrets::keyring_present().await;
                    task.state.lock().unwrap().keyring = Some(keyring);
                    task.events.settings_changed();
                }
            }
        });
        Ok(Self { inner, rt: Some(rt) })
    }

    fn start(&self, busy: Busy, work: impl Future<Output = Told<()>> + Send + 'static) -> Result<()> {
        {
            let mut state = self.inner.state.lock().unwrap();
            if state.busy.is_some() {
                return Err(Error::new(Code::NotPossible, "Something else is still being done."));
            }
            state.busy = Some(busy);
            state.error = None;
        }
        self.inner.events.settings_changed();
        let inner = self.inner.clone();
        self.rt.as_ref().expect("taken only by drop").spawn(async move {
            let done = work.await;
            {
                let mut state = inner.state.lock().unwrap();
                state.busy = None;
                state.error = done.err();
            }
            inner.events.settings_changed();
        });
        Ok(())
    }

    fn logged_out(&self) -> Result<()> {
        match self.inner.state.lock().unwrap().phase {
            Phase::Empty => Ok(()),
            _ => Err(Error::new(Code::NotPossible, "Log out of the present account first.")),
        }
    }

    fn session(&self, account: &str) -> Result<Arc<Session>> {
        match &self.inner.state.lock().unwrap().phase {
            Phase::In(a, s) if a.user == account => Ok(s.clone()),
            Phase::Opening(a) if a.user == account => Err(unavailable("The account is still being opened.")),
            Phase::Shut(a, why) if a.user == account => Err(unavailable(why)),
            _ => Err(Error::new(Code::NotFound, "no such account")),
        }
    }

    /// What an account that is open holds. One that isn't has nothing to list yet, and its state says why: an error
    /// here would mean that the adapter isn't running.
    fn list<T>(&self, account: &str, read: impl FnOnce(&Session) -> Vec<T>) -> Result<Vec<T>> {
        let closed = matches!(&self.inner.state.lock().unwrap().phase, Phase::Opening(a) | Phase::Shut(a, _) if a.user == account);
        if closed { Ok(vec![]) } else { Ok(read(&*self.session(account)?)) }
    }

    // The settings app's calls. They answer at once; `settings` shows how far the work is.

    pub fn settings(&self) -> Settings {
        let state = self.inner.state.lock().unwrap();
        let shut = |a: &Known, account_state| LoggedIn {
            id: a.user.clone(),
            name: None,
            state: account_state,
            open: false,
            homeserver: None,
            device: None,
            method: None,
            verified: None,
            recovery: None,
            device_name: None,
            verification: None,
            receipts: a.receipts,
        };
        let (account, key_in) = match &state.phase {
            Phase::Empty => (None, state.keyring.map(|k| if k { KeyIn::Keyring } else { KeyIn::File })),
            Phase::Opening(a) => (Some(shut(a, AccountState::Connecting)), Some(a.key_in)),
            Phase::Shut(a, why) => (Some(shut(a, AccountState::Attention(why.clone()))), Some(a.key_in)),
            Phase::In(a, s) => {
                let account = s.account();
                (
                    Some(LoggedIn {
                        id: account.id,
                        name: account.name,
                        state: account.state,
                        open: true,
                        homeserver: Some(s.client.homeserver().to_string()),
                        device: s.client.device_id().map(|d| d.to_string()),
                        method: Some(if s.client.oauth().client_id().is_some() { Method::Oauth } else { Method::Password }),
                        verified: s.verified(),
                        recovery: Some(match s.client.encryption().recovery().state() {
                            RecoveryState::Unknown => Recovery::Unknown,
                            RecoveryState::Disabled => Recovery::None,
                            RecoveryState::Incomplete => Recovery::Needed,
                            RecoveryState::Enabled => Recovery::Done,
                        }),
                        device_name: s.device_name(),
                        verification: s.verification(),
                        receipts: s.receipts(),
                    }),
                    Some(a.key_in),
                )
            }
        };
        let in_hub = state.hub_read.is_some_and(|at| at.elapsed() < HUB_READS);
        Settings { account, login: state.login.clone(), busy: state.busy, error: state.error.clone(), key_in, in_hub }
    }

    /// Finds the server of a Matrix id, or one named by itself, and how it lets people log in.
    pub fn discover(&self, address: &str) -> Result<()> {
        self.logged_out()?;
        let (server, user) = server_of(address.trim())?;
        let inner = self.inner.clone();
        self.start(Busy::Looking, async move {
            inner.state.lock().unwrap().login = Login::Server;
            let found = inner
                .cancellable(async {
                    let keyring = secrets::keyring_present().await;
                    Ok((find_server(&server).await?, keyring))
                })
                .await?;
            let mut state = inner.state.lock().unwrap();
            state.keyring = Some(found.1);
            state.login = Login::Ready { homeserver: found.0.0, method: found.0.1, user };
            Ok(())
        })
    }

    pub fn login_password(&self, user: String, password: String) -> Result<()> {
        let homeserver = self.ready(Method::Password)?;
        if user.trim().is_empty() || password.is_empty() {
            return Err(Error::new(Code::Invalid, "A user name and a password are needed."));
        }
        let inner = self.inner.clone();
        self.start(Busy::LoggingIn, async move {
            inner
                .log_in(&homeserver, async |client| {
                    let login = client.matrix_auth().login_username(user.trim(), &password).initial_device_display_name(APP);
                    // The SDK waits as long as a server that has seen too many logins tells it to.
                    let done = timeout(SERVER, async { login.send().await })
                        .await
                        .map_err(|_| "The server didn't answer. It may want you to wait before trying again.")?;
                    done.map(drop).map_err(|e| match e.client_api_error_kind() {
                        Some(ErrorKind::Forbidden) => "The server refused this user name and password.".into(),
                        _ => server_error(e),
                    })
                })
                .await
        })
    }

    pub fn login_oauth(&self) -> Result<()> {
        let homeserver = self.ready(Method::Oauth)?;
        let inner = self.inner.clone();
        self.start(Busy::LoggingIn, async move {
            let ready = inner.state.lock().unwrap().login.clone();
            let done = inner
                .log_in(&homeserver, async |client| {
                    let login =
                        timeout(SERVER, async { client.oauth().login_with_device_code(None, Some(registration().into()), None).await })
                            .await
                            .map_err(|_| "The server didn't answer.".to_owned())?
                            .map_err(oauth_error)?;
                    let url = login.verification_uri_complete().unwrap_or(login.verification_uri());
                    // The person types their password there. Nor may it be something else that a browser opens.
                    safe(url).map_err(|_| "The server's login page has no secure web address (https).")?;
                    let expires = SystemTime::now() + login.expires_in();
                    inner.state.lock().unwrap().login = Login::Approve {
                        homeserver: homeserver.clone(),
                        url: url.to_string(),
                        code: login.user_code().to_owned(),
                        expires_ms: expires.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64),
                    };
                    inner.events.settings_changed();
                    login.finish().await.map_err(oauth_error)
                })
                .await;
            if done.is_err() {
                inner.state.lock().unwrap().login = ready;
            }
            done
        })
    }

    /// Stops looking for a server or logging in, or goes back to naming a server.
    pub fn cancel_login(&self) {
        self.inner.cancel.send_replace(());
        let mut state = self.inner.state.lock().unwrap();
        if state.busy.is_none() {
            state.login = Login::Server;
            state.error = None;
        }
        drop(state);
        self.inner.events.settings_changed();
    }

    /// Verifies this device and fetches the keys of old messages.
    pub fn recover(&self, recovery_key: String) -> Result<()> {
        let session = self.present()?;
        self.start(Busy::Recovering, async move {
            let recovery = session.client.encryption().recovery();
            match timeout(SERVER, recovery.recover(recovery_key.trim())).await {
                Ok(done) => done.map_err(|e| match e {
                    RecoveryError::SecretStorage(SecretStorageError::SecretStorageKey(_)) => {
                        "That isn't this account's recovery key.".into()
                    }
                    RecoveryError::SecretStorage(SecretStorageError::MissingKeyInfo { .. }) => {
                        "This account has no recovery key yet. Set one up in another Matrix app, such as Element.".into()
                    }
                    e => format!("The recovery failed: {e}"),
                }),
                Err(_) => Err("The server didn't answer.".into()),
            }
        })
    }

    /// The hub read our chats, so it is connected.
    pub fn hub_reads(&self) {
        self.inner.state.lock().unwrap().hub_read = Some(Instant::now());
    }

    /// Verifies this device by emoji, or another one that asks for it.
    pub fn verify(&self) -> Result<()> {
        self.present()?.verify()
    }

    pub fn verify_match(&self, same: bool) -> Result<()> {
        self.present()?.verify_match(same)
    }

    pub fn verify_cancel(&self) -> Result<()> {
        self.present()?.verify_cancel();
        Ok(())
    }

    /// Whether others are told what we have read. Our own devices always are.
    pub fn set_receipts(&self, on: bool) -> Result<()> {
        {
            let mut state = self.inner.state.lock().unwrap();
            let Phase::In(account, session) = &mut state.phase else {
                return Err(Error::new(Code::NotPossible, "No account is open."));
            };
            let account = {
                account.receipts = on;
                account.clone()
            };
            session.set_receipts(on);
            self.inner.mark(&account).map_err(|e| Error::new(Code::Failed, format!("This couldn't be saved: {e}")))?;
        }
        self.inner.events.settings_changed();
        Ok(())
    }

    /// Makes an encrypted room and invites people to it, named by their addresses.
    pub fn create_room(&self, name: String, invite: String) -> Result<()> {
        let session = self.present()?;
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Err(Error::new(Code::Invalid, "The room needs a name."));
        }
        let people = invite
            .split([' ', ',', '\n'])
            .filter(|p| !p.is_empty())
            .map(|p| {
                UserId::parse(p).map_err(|_| Error::new(Code::Invalid, format!("{p} isn't a Matrix address: it looks like @user:server.")))
            })
            .collect::<Result<Vec<_>>>()?;
        self.start(Busy::CreatingRoom, async move {
            let mut request = create_room::v3::Request::new();
            request.name = Some(name);
            request.invite = people;
            request.preset = Some(create_room::v3::RoomPreset::PrivateChat);
            request.initial_state =
                vec![InitialStateEvent::with_empty_state_key(RoomEncryptionEventContent::with_recommended_defaults()).to_raw_any()];
            match timeout(SERVER, session.client.create_room(request)).await {
                Ok(done) => done.map(drop).map_err(server_error),
                Err(_) => Err("The server didn't answer. The room may have been made: look in your chats first.".into()),
            }
        })
    }

    /// Ends the session on the server and removes everything of the account from this device. With `force`, removes it
    /// even if the server can't be told.
    pub fn log_out(&self, force: bool) -> Result<()> {
        let (account, session) = match &self.inner.state.lock().unwrap().phase {
            Phase::In(a, s) => (a.clone(), Some(s.clone())),
            Phase::Shut(a, _) => (a.clone(), None),
            _ => return Err(Error::new(Code::NotPossible, "No account is open.")),
        };
        if session.is_none() && !force {
            return Err(Error::new(Code::NotPossible, "The account can't be opened, so the server can't be told."));
        }
        let inner = self.inner.clone();
        self.start(Busy::LoggingOut, async move {
            if let Some(session) = session {
                if session.link() != Link::Revoked {
                    match timeout(Duration::from_secs(20), session.client.logout()).await {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) if matches!(e.client_api_error_kind(), Some(ErrorKind::UnknownToken { .. })) => {}
                        _ if force => {}
                        _ => return Err("The server couldn't be told. The account is still logged in.".into()),
                    }
                }
                let _ = timeout(Duration::from_secs(5), session.stop()).await;
            }
            inner.state.lock().unwrap().phase = Phase::Empty;
            inner.events.accounts_changed();
            // The marker goes first: without it the rest is only leftovers. One failure doesn't keep the others from going.
            let marker = fs::remove_file(inner.dir.join("account.json"));
            let files = fs::remove_dir_all(inner.dir.join(&account.id));
            let key = if account.key_in == KeyIn::Keyring { secrets::delete(&account.id).await } else { Ok(()) };
            marker.and(files).map_err(|e| format!("Logged out, but not all files could be removed: {e}"))?;
            key.map_err(|e| format!("Logged out, but the old key is still in the keyring. {e}"))
        })
    }

    /// Tries again to open an account that couldn't be opened, or to reach its server.
    pub fn retry(&self) -> Result<()> {
        if let Ok(session) = self.present() {
            session.reconnect();
            return Ok(());
        }
        let account = {
            let mut state = self.inner.state.lock().unwrap();
            // It may be being removed.
            let (Phase::Shut(account, _), None) = (&state.phase, state.busy) else {
                return Err(Error::new(Code::NotPossible, "There is nothing to try again."));
            };
            let account = account.clone();
            state.phase = Phase::Opening(account.clone());
            account
        };
        let inner = self.inner.clone();
        self.rt.as_ref().expect("taken only by drop").spawn(async move { inner.reopen(account).await });
        self.inner.events.settings_changed();
        Ok(())
    }

    fn present(&self) -> Result<Arc<Session>> {
        match &self.inner.state.lock().unwrap().phase {
            Phase::In(_, s) => Ok(s.clone()),
            _ => Err(Error::new(Code::NotPossible, "No account is open.")),
        }
    }

    fn ready(&self, wanted: Method) -> Result<String> {
        self.logged_out()?;
        match &self.inner.state.lock().unwrap().login {
            Login::Ready { homeserver, method, .. } if *method == wanted => Ok(homeserver.clone()),
            _ => Err(Error::new(Code::NotPossible, "The server doesn't log in this way, or none is chosen.")),
        }
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        let rt = self.rt.take().expect("dropped once");
        self.inner.cancel.send_replace(());
        if let Phase::In(_, session) = std::mem::replace(&mut self.inner.state.lock().unwrap().phase, Phase::Empty) {
            let _ = rt.block_on(async { timeout(Duration::from_secs(3), session.stop()).await });
        }
        rt.shutdown_timeout(Duration::from_secs(2));
    }
}

impl Provider for Adapter {
    fn info(&self) -> Result<Info> {
        Ok(Info {
            contract: VERSION.into(),
            protocol: "Matrix".into(),
            settings_app: SETTINGS_APP.into(),
            address_hint: "@user:server".into(),
        })
    }

    fn accounts(&self) -> Result<Vec<Account>> {
        let shut = |a: &Known, state| Account { id: a.user.clone(), address: a.user.clone(), name: None, state };
        Ok(match &self.inner.state.lock().unwrap().phase {
            Phase::Empty => vec![],
            Phase::Opening(a) => vec![shut(a, AccountState::Connecting)],
            Phase::Shut(a, why) => vec![shut(a, AccountState::Attention(why.clone()))],
            Phase::In(_, s) => vec![s.account()],
        })
    }

    fn conversations(&self, account: &str) -> Result<Vec<Conversation>> {
        self.list(account, Session::conversations)
    }

    fn spaces(&self, account: &str) -> Result<Vec<Space>> {
        self.list(account, Session::spaces)
    }

    fn threads(&self, account: &str, conversation: &str) -> Result<Vec<Message>> {
        self.session(account)?.threads(conversation)
    }

    fn members(&self, account: &str, conversation: &str) -> Result<Vec<Sender>> {
        self.session(account)?.members(conversation)
    }

    fn window(&self, account: &str, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        self.session(account)?.window(conversation, before, limit)
    }

    fn act(&self, account: &str, conversation: &str, action: Action) -> Result<Option<String>> {
        self.session(account)?.act(conversation, action)
    }

    fn open_chat(&self, account: &str, address: &str) -> Result<String> {
        self.session(account)?.open_chat(address)
    }

    fn accept_invite(&self, account: &str, conversation: &str) -> Result<()> {
        self.session(account)?.accept_invite(conversation)
    }

    fn leave(&self, account: &str, conversation: &str) -> Result<()> {
        self.session(account)?.leave(conversation)
    }
}

impl Inner {
    /// Removes what a login or logout that was cut short left behind.
    fn remove_leftovers(&self, known: Option<&Known>) {
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("account-") && known.is_none_or(|a| a.id != name) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    async fn cancellable<T>(&self, work: impl Future<Output = Told<T>>) -> Told<T> {
        let mut cancel = self.cancel.subscribe();
        tokio::select! {
            done = work => done,
            _ = cancel.changed() => Err("Cancelled.".into()),
        }
    }

    async fn reopen(self: Arc<Self>, account: Known) {
        let opened = async {
            let dir = self.dir.join(&account.id);
            let key = secrets::load(&dir, &account.id, account.key_in).await?;
            let saved: Saved =
                secrets::unseal(&dir.join("session"), &key).map_err(|e| format!("This account's session can't be read: {e}"))?;
            // Not looked up again, so that this works offline.
            let sync = if saved.stable_sync { VersionBuilder::Stable } else { VersionBuilder::Unstable };
            let client = client(&dir, &key, &saved.homeserver, sync).await?;
            keep_session(&client, &dir, key)?;
            match saved.session {
                SavedSession::Password(s) => client.matrix_auth().restore_session(s, RoomLoadSettings::default()).await,
                SavedSession::Oauth(s) => client.oauth().restore_session(s, RoomLoadSettings::default()).await,
            }
            .map_err(text)?;
            Session::start(client, self.events.clone(), account.receipts).await
        }
        .await;
        self.state.lock().unwrap().phase = match opened {
            Ok(session) => Phase::In(account.clone(), session),
            Err(why) => Phase::Shut(account.clone(), why),
        };
        self.announce(&account.user);
    }

    /// Makes a client, has `log_in` log it in, and only then makes it the adapter's account.
    async fn log_in(self: &Arc<Self>, homeserver: &str, log_in: impl AsyncFnOnce(&Client) -> Told<()>) -> Told<()> {
        let id = format!("account-{:016x}", SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64));
        let dir = self.dir.join(&id);
        fs::create_dir_all(&dir).map_err(text)?;
        let (mut key_in, mut made) = (None, None);
        let done = async {
            let (key, place, client) = self
                .cancellable(async {
                    let (key, place) = secrets::create(&dir, &id).await?;
                    key_in = Some(place);
                    let client = client(&dir, &key, homeserver, VersionBuilder::Discover).await?;
                    made = Some(client.clone());
                    log_in(&client).await?;
                    Ok((key, place, client))
                })
                .await?;
            keep_session(&client, &dir, key)?;
            save(&client, &dir, &key)?;
            let user = client.user_id().ok_or("The server didn't say who logged in.")?.to_string();
            let account = Known { user, id: id.clone(), key_in: place, receipts: true };
            let session = Session::start(client, self.events.clone(), account.receipts).await?;
            if let Err(why) = self.mark(&account) {
                session.stop().await;
                return Err(why);
            }
            Ok((account, session))
        }
        .await;
        match done {
            Ok((account, session)) => {
                let user = account.user.clone();
                {
                    let mut state = self.state.lock().unwrap();
                    state.phase = Phase::In(account, session);
                    state.login = Login::Server;
                }
                self.announce(&user);
                Ok(())
            }
            Err(why) => {
                // The server may have logged us in before it was cancelled or went wrong.
                if let Some(client) = made.filter(|c: &Client| c.session_tokens().is_some()) {
                    let _ = timeout(Duration::from_secs(20), client.logout()).await;
                }
                let _ = fs::remove_dir_all(&dir);
                if key_in != Some(KeyIn::File) {
                    let _ = secrets::delete(&id).await;
                }
                Err(why)
            }
        }
    }

    fn mark(&self, account: &Known) -> Told<()> {
        let marker = serde_json::to_vec(account).map_err(text)?;
        secrets::write_private(&self.dir.join("account.json"), &marker).map_err(text)
    }

    fn announce(&self, account: &str) {
        self.events.accounts_changed();
        self.events.conversations_changed(account);
        self.events.settings_changed();
    }
}

async fn client(dir: &Path, key: &Key, homeserver: &str, sync: VersionBuilder) -> Told<Client> {
    Client::builder()
        .homeserver_url(homeserver)
        .sqlite_store_with_config_and_cache_path(matrix_sdk::SqliteStoreConfig::new(dir.join("store")).key(Some(key)), None::<PathBuf>)
        .sliding_sync_version_builder(sync)
        .cross_process_store_config(CrossProcessLockConfig::SingleProcess)
        .handle_refresh_tokens()
        // The server was found and checked before. The answer to a login could name an address that isn't secure.
        .respect_login_well_known(false)
        // Keeps threads apart from the rest of their room, and counts what is unread in each.
        .with_threading_support(ThreadingSupport::Enabled { with_subscriptions: false })
        .with_encryption_settings(EncryptionSettings {
            // Only makes keys for an account that has none.
            auto_enable_cross_signing: true,
            backup_download_strategy: BackupDownloadStrategy::AfterDecryptionFailure,
            auto_enable_backups: false,
        })
        .build()
        .await
        .map_err(text)
}

/// Saves the session whenever its tokens are renewed: the old ones stop working.
fn keep_session(client: &Client, dir: &Path, key: Key) -> Told<()> {
    let dir = dir.to_owned();
    client
        .set_session_callbacks(
            Box::new(|client| -> std::result::Result<SessionTokens, _> { client.session_tokens().ok_or_else(|| "not logged in".into()) }),
            Box::new(move |client| save(&client, &dir, &key).map_err(Into::into)),
        )
        .map_err(text)
}

fn save(client: &Client, dir: &Path, key: &Key) -> Told<()> {
    let session = match client.session().ok_or("not logged in")? {
        AuthSession::Matrix(s) => SavedSession::Password(s),
        AuthSession::OAuth(s) => SavedSession::Oauth(*s),
        _ => return Err("an unknown kind of session".into()),
    };
    let stable_sync = matches!(client.sliding_sync_version(), SlidingSyncVersion::Stable);
    secrets::seal(&dir.join("session"), key, &Saved { homeserver: client.homeserver().to_string(), stable_sync, session })
}

/// The server named by a Matrix id, a server name or an address, and the user if there was one.
fn server_of(address: &str) -> Result<(String, String)> {
    let (server, user) = if address.starts_with('@') {
        let id = UserId::parse(address).map_err(|_| Error::new(Code::Invalid, "A Matrix id looks like @user:server."))?;
        (id.server_name().to_string(), id.localpart().to_owned())
    } else {
        (address.to_owned(), String::new())
    };
    if server.is_empty() || server.contains(char::is_whitespace) {
        return Err(Error::new(Code::Invalid, "Enter a Matrix id, such as @user:server, or a server's name."));
    }
    if server.contains("://") {
        let url = Url::parse(&server).map_err(|_| Error::new(Code::Invalid, "That isn't a web address."))?;
        safe(&url).map_err(|e| Error::new(Code::Invalid, e))?;
    }
    Ok((server, user))
}

/// Passwords and tokens travel to this address.
fn safe(url: &Url) -> Told<()> {
    let here = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if url.scheme() == "https" || url.scheme() == "http" && here {
        Ok(())
    } else {
        Err("That server's address isn't secure (https).".into())
    }
}

async fn find_server(server: &str) -> Told<(String, Method)> {
    let look = async {
        let client = Client::builder()
            .server_name_or_homeserver_url(server)
            .build()
            .await
            .map_err(|_| format!("No Matrix server was found at {server}."))?;
        let homeserver = client.homeserver();
        safe(&homeserver)?;
        if client.available_sliding_sync_versions().await.is_empty() {
            return Err("This server is too old: it doesn't support sliding sync.".into());
        }
        if client.oauth().server_metadata().await.is_ok_and(|m| m.device_authorization_endpoint.is_some()) {
            return Ok((homeserver.to_string(), Method::Oauth));
        }
        let types = client.matrix_auth().get_login_types().await.map_err(|e| server_error(e.into()))?;
        if types.flows.iter().any(|f| matches!(f, LoginType::Password(_))) {
            return Ok((homeserver.to_string(), Method::Password));
        }
        Err("This server only offers ways to log in that Hurdling Cats doesn't have yet.".into())
    };
    timeout(SERVER, look).await.unwrap_or_else(|_| Err("The server didn't answer.".into()))
}

fn server_error(e: matrix_sdk::Error) -> String {
    match e.client_api_error_kind() {
        Some(ErrorKind::LimitExceeded { .. }) => "The server wants you to wait before trying again.".into(),
        Some(ErrorKind::UserDeactivated) => "This account was deactivated.".into(),
        Some(_) => format!("The server refused: {e}"),
        None => "The server can't be reached.".into(),
    }
}

fn oauth_error(e: DeviceCodeLoginError) -> String {
    match e {
        DeviceCodeLoginError::AccessDenied => "The login was refused on the server's page.".into(),
        DeviceCodeLoginError::ExpiredToken => "The code expired. Try again.".into(),
        e => format!("The login failed: {e}"),
    }
}

/// What the server's login page shows about this app.
fn registration() -> Raw<ClientMetadata> {
    let page = Localized::new(Url::parse(HOME_PAGE).expect("a constant"), None);
    // Some servers, Tuwunel among them, register no app without a redirect address, though this login has no use for one.
    let redirect = OAuthGrantType::AuthorizationCode { redirect_uris: vec![Url::parse("http://127.0.0.1/").expect("a constant")] };
    let metadata = ClientMetadata {
        client_name: Some(Localized::new(APP.to_owned(), None)),
        ..ClientMetadata::new(ApplicationType::Native, vec![OAuthGrantType::DeviceCode, redirect], page)
    };
    Raw::new(&metadata).expect("plain data")
}
