//! The adapter: the contract's calls, and the settings app's.
//!
//! On disk: `account.json` names the bot, `state.json` holds what was read, and `token` the bot's token when
//! there is no keyring to keep it in.

use crate::Events;
use crate::api::{Api, DISCORD, Fail};
use crate::saved::{self, Known};
use crate::secrets::{self, TokenIn};
use crate::session::{Session, tls};
use crate::wire::{Id, User};
use crate::world::World;
use hurdling_cats_interface::{Message, Sender, Window, contract::*};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::{runtime::Runtime, time::timeout};
use twilight_model::guild::Permissions;

pub const SETTINGS_APP: &str = "hurdling_cats_discord_ui";
/// What the invite link asks a server for, and all this adapter uses.
const PERMISSIONS: Permissions = Permissions::VIEW_CHANNEL
    .union(Permissions::READ_MESSAGE_HISTORY)
    .union(Permissions::SEND_MESSAGES)
    .union(Permissions::SEND_MESSAGES_IN_THREADS)
    .union(Permissions::CREATE_PUBLIC_THREADS)
    .union(Permissions::ADD_REACTIONS);
/// The hub gives `open_chat` and `leave` a minute.
const PATIENCE: Duration = Duration::from_secs(50);
/// The hub reads the list of a connected adapter at least twice in this time.
const HUB_READS: Duration = Duration::from_secs(75);

pub struct Adapter {
    inner: Arc<Inner>,
    // Last, so what runs on it goes first.
    rt: Option<Runtime>,
}

struct Inner {
    base: String,
    dir: PathBuf,
    events: Arc<dyn Events>,
    state: Mutex<State>,
}

struct State {
    phase: Phase,
    busy: bool,
    error: Option<String>,
    keyring: Option<bool>,
    hub_read: Option<Instant>,
}

enum Phase {
    Empty,
    /// Reading the token.
    Opening(Known),
    /// The token can't be read, and why.
    Shut(Known, String),
    In(Known, Arc<Session>),
}

/// Everything the settings app shows. Never the token.
#[derive(Debug, Serialize)]
pub struct Settings {
    pub account: Option<SignedIn>,
    pub busy: bool,
    /// Why the last thing asked for did not work.
    pub error: Option<String>,
    /// Where the token is, or would be. `None` until known.
    pub token_in: Option<TokenIn>,
    /// Whether Hurdling Cats is connected to this adapter.
    pub in_hub: bool,
}

#[derive(Debug, Serialize)]
pub struct SignedIn {
    /// The person's own account, not a bot.
    pub person: bool,
    pub address: String,
    pub name: Option<String>,
    pub state: AccountState,
    /// Adds the bot to a server, when opened by someone who manages it. `None` for a person.
    pub invite: Option<String>,
    pub servers: Vec<String>,
    /// How long Discord makes the account wait, when it does.
    pub limited: Option<String>,
}

type Told<T> = std::result::Result<T, String>;

impl Adapter {
    /// Answers at once; an account signed in earlier connects in the background.
    pub fn open(dir: &Path, events: Arc<dyn Events>) -> Told<Self> {
        Self::open_at(DISCORD, dir, events)
    }

    /// With something else in Discord's place, for tests. The module has no way to ask for this.
    #[doc(hidden)]
    pub fn open_at(base: &str, dir: &Path, events: Arc<dyn Events>) -> Told<Self> {
        tls();
        let text = |e: std::io::Error| e.to_string();
        fs::create_dir_all(dir).map_err(text)?;
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(text)?;
        let known: Option<Known> = saved::read(&dir.join("account.json"));
        let phase = known.clone().map_or(Phase::Empty, Phase::Opening);
        let state = Mutex::new(State { phase, busy: false, error: None, keyring: None, hub_read: None });
        let inner = Arc::new(Inner { base: base.into(), dir: dir.into(), events, state });
        let task = inner.clone();
        rt.spawn(async move {
            match known {
                Some(known) => task.reopen(known).await,
                None => {
                    let keyring = secrets::keyring_present().await;
                    task.lock().keyring = Some(keyring);
                    task.events.settings_changed();
                }
            }
        });
        Ok(Self { inner, rt: Some(rt) })
    }

    fn rt(&self) -> &Runtime {
        self.rt.as_ref().expect("taken only by drop")
    }

    /// Runs what the settings app asked for, one thing at a time, and shows how it went.
    fn start(&self, work: impl Future<Output = Told<()>> + Send + 'static) -> Result<()> {
        {
            let mut state = self.inner.lock();
            if state.busy {
                return Err(Error::new(Code::NotPossible, "Something else is still being done."));
            }
            (state.busy, state.error) = (true, None);
        }
        self.inner.events.settings_changed();
        let inner = self.inner.clone();
        self.rt().spawn(async move {
            let error = work.await.err();
            {
                let mut state = inner.lock();
                (state.busy, state.error) = (false, error);
            }
            inner.events.settings_changed();
        });
        Ok(())
    }

    fn session(&self, account: &str) -> Result<Arc<Session>> {
        let mine = |k: &Known| k.user.id.to_string() == account;
        match &self.inner.lock().phase {
            Phase::In(k, s) if mine(k) => Ok(s.clone()),
            Phase::Opening(k) if mine(k) => Err(Error::new(Code::Unavailable, "The account is still being signed in.")),
            Phase::Shut(k, why) if mine(k) => Err(Error::new(Code::Unavailable, why)),
            _ => Err(Error::new(Code::NotFound, "no such account")),
        }
    }

    /// Empty while the account is being signed in or can't be: `accounts` says why, and the hub would take an error
    /// for the adapter having stopped.
    fn listed<T>(&self, account: &str, f: impl FnOnce(&World) -> Vec<T>) -> Result<Vec<T>> {
        match self.session(account) {
            Ok(s) => Ok(s.world(f)),
            Err(e) if e.code == Code::Unavailable => Ok(vec![]),
            Err(e) => Err(e),
        }
    }

    /// The hub read our chats, so it is connected.
    pub fn hub_reads(&self) {
        self.inner.lock().hub_read = Some(Instant::now());
    }

    // The settings app's calls. They answer at once; `settings` shows how far the work is.

    pub fn settings(&self) -> Settings {
        let state = self.inner.lock();
        let bot = |k: &Known, account_state| SignedIn {
            person: k.person,
            address: k.user.handle(),
            name: k.user.global_name.clone(),
            state: account_state,
            invite: (!k.person).then(|| invite(k.application)),
            servers: vec![],
            limited: None,
        };
        let (account, token_in) = match &state.phase {
            Phase::Empty => (None, state.keyring.map(|k| if k { TokenIn::Keyring } else { TokenIn::File })),
            Phase::Opening(k) => (Some(bot(k, AccountState::Connecting)), Some(k.token_in)),
            Phase::Shut(k, why) => (Some(bot(k, AccountState::Attention(why.clone()))), Some(k.token_in)),
            Phase::In(k, s) => {
                let (now, servers) = s.world(|w| (w.state.clone(), w.servers()));
                (Some(SignedIn { servers, limited: s.limited(), ..bot(k, now) }), Some(k.token_in))
            }
        };
        let in_hub = state.hub_read.is_some_and(|at| at.elapsed() < HUB_READS);
        Settings { account, busy: state.busy, error: state.error.clone(), token_in, in_hub }
    }

    /// Signs in the bot whose token this is. Also how a token that stopped working is replaced.
    pub fn sign_in(&self, token: &str) -> Result<()> {
        self.sign_in_as(token, false)
    }

    /// Signs in to a person's own account. Discord's rules forbid this in apps other than its own, and it may
    /// close the account: the settings app says so and asks first.
    pub fn sign_in_as_person(&self, token: &str) -> Result<()> {
        self.sign_in_as(token, true)
    }

    fn sign_in_as(&self, token: &str, person: bool) -> Result<()> {
        // Browsers show it in quotes.
        let token = token.trim().trim_matches('"');
        let token = token.strip_prefix("Bot ").unwrap_or(token).to_owned();
        // Caught here, a secret pasted by mistake is sent to nobody.
        let part = |p: &str| p.len() >= 6 && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
        if person && (token.split('.').count() != 3 || !token.split('.').all(part)) {
            return Err(Error::new(
                Code::Invalid,
                "That isn't an account's token. It is a long line with two dots in it, and not your password.",
            ));
        }
        if token.split('.').count() != 3 || !token.split('.').all(part) {
            return Err(Error::new(
                Code::Invalid,
                "That isn't a bot token. It is on the \"Bot\" page of the developer portal, and has three parts with dots between.",
            ));
        }
        let working = match &self.inner.lock().phase {
            Phase::Empty | Phase::Shut(..) => false,
            Phase::Opening(_) => true,
            Phase::In(_, s) => !s.world(|w| matches!(w.state, AccountState::Attention(_))),
        };
        if working {
            return Err(Error::new(Code::NotPossible, "Disconnect the present account first."));
        }
        let inner = self.inner.clone();
        let rt = self.rt().handle().clone();
        self.start(async move { inner.sign_in(token, person, &rt).await })
    }

    /// Connects again, after the person changed what was wrong.
    pub fn retry(&self) -> Result<()> {
        let mut state = self.inner.lock();
        if state.busy {
            return Err(Error::new(Code::NotPossible, "Something else is still being done."));
        }
        match &state.phase {
            Phase::In(_, s) => {
                let s = s.clone();
                drop(state);
                s.connect();
            }
            Phase::Shut(k, _) => {
                let known = k.clone();
                state.phase = Phase::Opening(known.clone());
                drop(state);
                let inner = self.inner.clone();
                self.rt().spawn(async move { inner.reopen(known).await });
            }
            _ => return Err(Error::new(Code::NotPossible, "There is nothing to try again.")),
        }
        self.inner.events.settings_changed();
        Ok(())
    }

    /// Forgets the account: its token, what was read, and everything held.
    pub fn disconnect(&self) -> Result<()> {
        if matches!(self.inner.lock().phase, Phase::Empty | Phase::Opening(_)) {
            return Err(Error::new(Code::NotPossible, "No account is signed in."));
        }
        let inner = self.inner.clone();
        self.start(async move { inner.forget().await })
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        if let Phase::In(_, s) = &self.inner.lock().phase {
            s.stop();
        }
        if let Some(rt) = self.rt.take() {
            rt.shutdown_timeout(Duration::from_secs(2));
        }
    }
}

fn invite(application: Id) -> String {
    format!("https://discord.com/oauth2/authorize?client_id={application}&scope=bot&permissions={}", PERMISSIONS.bits())
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn announce(&self, account: Id) {
        self.events.accounts_changed();
        self.events.conversations_changed(&account.to_string());
        self.events.settings_changed();
    }

    async fn reopen(&self, known: Known) {
        let token = secrets::load(&self.dir, &known.user.id.to_string(), known.token_in).await;
        let rt = tokio::runtime::Handle::current();
        let account = known.user.id;
        self.lock().phase = match token {
            Ok(token) => {
                let session = Session::start(&self.base, &token, &known, self.dir.join("state.json"), self.events.clone(), &rt);
                Phase::In(known, session)
            }
            Err(why) => Phase::Shut(known, why),
        };
        self.announce(account);
    }

    async fn sign_in(&self, token: String, person: bool, rt: &tokio::runtime::Handle) -> Told<()> {
        #[derive(Deserialize)]
        struct Application {
            id: Id,
        }
        let api = Api::new(&self.base, &token, person, |_| {});
        let refused = |e: Fail| match e {
            Fail::Token if person => "Discord doesn't accept this token. Log in again in the browser and copy the new one.".into(),
            Fail::Token => {
                "Discord doesn't accept this token. Reset it on the \"Bot\" page of the developer portal and enter the new one.".into()
            }
            e => e.text(),
        };
        let user: User = api.ask("GET", "/users/@me", None).await.map_err(refused)?;
        let application = match (person, user.bot) {
            (true, false) => Id(0),
            (true, true) => return Err("That is a bot's token. Sign in as a bot instead.".into()),
            (false, false) => return Err("That is a person's token, not a bot's. It wasn't kept.".into()),
            (false, true) => api.ask::<Application>("GET", "/applications/@me", None).await.map_err(refused)?.id,
        };
        let before = match &self.lock().phase {
            Phase::In(k, _) | Phase::Shut(k, _) => Some(k.user.id),
            _ => None,
        };
        if before.is_some_and(|id| id != user.id) {
            self.forget().await?;
        }
        let token_in = secrets::keep(&self.dir, &user.id.to_string(), &token).await?;
        let known = Known { user, person, application, token_in };
        saved::write(&self.dir.join("account.json"), &known).map_err(|e| format!("The account can't be saved: {e}"))?;
        // Only now, so that the old one goes on if the new token can't be kept.
        if let Phase::In(_, s) = &self.lock().phase {
            s.stop();
        }
        let account = known.user.id;
        let session = Session::start(&self.base, &token, &known, self.dir.join("state.json"), self.events.clone(), rt);
        self.lock().phase = Phase::In(known, session);
        self.announce(account);
        Ok(())
    }

    async fn forget(&self) -> Told<()> {
        let known = match std::mem::replace(&mut self.lock().phase, Phase::Empty) {
            Phase::In(k, s) => {
                s.stop();
                k
            }
            Phase::Shut(k, _) | Phase::Opening(k) => k,
            Phase::Empty => return Ok(()),
        };
        self.lock().keyring = Some(known.token_in == TokenIn::Keyring);
        self.announce(known.user.id);
        for file in ["account.json", "state.json", "token.new"] {
            let _ = fs::remove_file(self.dir.join(file));
        }
        let gone = secrets::delete(&self.dir, &known.user.id.to_string(), known.token_in).await;
        gone.map_err(|e| format!("Disconnected, but the token is still kept. {e}"))
    }
}

impl Provider for Adapter {
    fn info(&self) -> Result<Info> {
        Ok(Info {
            contract: VERSION.into(),
            protocol: "Discord".into(),
            settings_app: SETTINGS_APP.into(),
            address_hint: "a username, or a user id of digits".into(),
        })
    }

    fn accounts(&self) -> Result<Vec<Account>> {
        let shut = |k: &Known, state| Account {
            id: k.user.id.to_string(),
            address: k.user.handle(),
            name: k.user.global_name.clone(),
            state,
            new_groups: Invites::None,
        };
        Ok(match &self.inner.lock().phase {
            Phase::Empty => vec![],
            Phase::Opening(k) => vec![shut(k, AccountState::Connecting)],
            Phase::Shut(k, why) => vec![shut(k, AccountState::Attention(why.clone()))],
            Phase::In(_, s) => s.world(|w| w.accounts()),
        })
    }

    fn conversations(&self, account: &str) -> Result<Vec<Conversation>> {
        self.listed(account, World::conversations)
    }

    fn spaces(&self, account: &str) -> Result<Vec<Space>> {
        self.listed(account, World::spaces)
    }

    fn threads(&self, account: &str, conversation: &str) -> Result<Vec<Message>> {
        self.session(account)?.world(|w| w.threads(conversation))
    }

    fn members(&self, account: &str, conversation: &str) -> Result<Vec<Sender>> {
        self.session(account)?.world(|w| w.members(conversation))
    }

    fn window(&self, account: &str, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        self.session(account)?.window(conversation, before, limit)
    }

    fn act(&self, account: &str, conversation: &str, action: Action) -> Result<Option<String>> {
        self.session(account)?.act(conversation, action)
    }

    fn open_chat(&self, account: &str, address: &str) -> Result<String> {
        let session = self.session(account)?;
        self.wait(async { session.open_chat(address).await })
    }

    fn create_group(&self, account: &str, _: &str) -> Result<String> {
        self.session(account)?;
        Err(Error::new(Code::NotPossible, "Groups can't be made in Discord from here."))
    }

    fn invite(&self, account: &str, conversation: &str, _: &[String]) -> Result<()> {
        self.session(account)?.world(|w| w.place(conversation))?;
        Err(Error::new(Code::NotPossible, "People can't be invited to Discord chats from here."))
    }

    fn invite_link(&self, account: &str, conversation: &str) -> Result<InviteLink> {
        self.session(account)?.world(|w| w.place(conversation))?;
        Err(Error::new(Code::NotPossible, "Discord invitations can't be made from here."))
    }

    fn accept_invite(&self, account: &str, conversation: &str) -> Result<()> {
        self.session(account)?.world(|w| w.place(conversation))?;
        Err(Error::new(Code::NotPossible, "Discord has no invites to answer here."))
    }

    fn leave(&self, account: &str, conversation: &str) -> Result<()> {
        let session = self.session(account)?;
        self.wait(async { session.leave(conversation).await })
    }
}

impl Adapter {
    fn wait<T>(&self, work: impl Future<Output = Result<T>>) -> Result<T> {
        let late = || Error::new(Code::Unavailable, "Discord didn't answer in time.");
        self.rt().block_on(async { timeout(PATIENCE, work).await }).unwrap_or_else(|_| Err(late()))
    }
}
