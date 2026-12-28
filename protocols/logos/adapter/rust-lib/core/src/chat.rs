//! What the adapter asks of chat_module, as chat_module.lidl 0.4.1 declares it.

/// Why a call to chat_module failed.
#[derive(Clone, Debug)]
pub enum Fail {
    /// It answered no, and why.
    Refused(String),
    /// No answer: what was asked may or may not have happened.
    Unreachable,
}

pub type Result<T> = std::result::Result<T, Fail>;

#[derive(Clone, Debug, Default)]
pub struct Status {
    /// "initialising", "online", "offline", "error" or "stopped".
    pub delivery_state: String,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conversation {
    pub id: String,
    pub nickname: Option<String>,
    pub message_count: u64,
    pub last_activity_ms: u64,
    pub group: bool,
    pub peer: Option<String>,
    pub name: Option<String>,
    pub history_only: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub from_self: bool,
    pub content: String,
    pub timestamp_ms: u64,
    pub sender: Option<String>,
    pub message_id: Option<String>,
    pub delivered: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub address: String,
    pub pending: bool,
}

/// Every call blocks until chat_module answers or a time limit passes.
pub trait Chat: Send + Sync + 'static {
    fn init(&self, preset: &str) -> Result<()>;
    fn status(&self) -> Result<Status>;
    fn address(&self) -> Result<String>;
    /// Empty when the account has set none, or it isn't known yet.
    fn display_name(&self, address: &str) -> Result<String>;
    /// Public, and can be replaced but not removed.
    fn set_display_name(&self, name: &str) -> Result<()>;
    fn conversations(&self) -> Result<Vec<Conversation>>;
    fn messages(&self, conversation: &str) -> Result<Vec<Message>>;
    fn members(&self, conversation: &str) -> Result<Vec<Member>>;
    fn create_direct(&self, address: &str) -> Result<String>;
    fn create_group(&self, name: &str) -> Result<String>;
    fn add_members(&self, conversation: &str, addresses: &[String]) -> Result<()>;
    fn send(&self, conversation: &str, text: &str) -> Result<()>;
    fn delete(&self, conversation: &str) -> Result<()>;
}
