//! What goes to and comes from Signal's servers, and nothing else, so that tests can put their own here.
//! `Live` has never run against Signal.

use futures_util::{Stream, future};
use presage::{
    Error, Manager,
    libsignal_service::{
        configuration::SignalServers,
        content::ContentBody,
        prelude::{MessageSenderError, ProfileKey, Uuid},
        protocol::ServiceId,
        provisioning::ProvisioningError,
        push_service::ServiceError,
    },
    manager::Registered,
    model::messages::Received,
    store::Thread,
};
use presage_store_sqlite::{SqliteStore, SqliteStoreError};
use std::pin::Pin;
use tokio::sync::oneshot;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Nobody scanned the code while it was good.
    Expired,
    /// The server no longer knows this device.
    Unlinked,
    /// The server wants a newer client.
    Outdated,
    /// The person has no Signal account any more.
    NoSuchPerson,
    Other(String),
}

pub type Arriving = Pin<Box<dyn Stream<Item = Received>>>;

/// Its futures stay on the thread they start on, as presage's must. What they learn goes into the store.
#[allow(async_fn_in_trait)]
pub trait Network: Send + 'static {
    type Line: Line;
    /// Links this device. `url` is told what the phone has to scan.
    async fn link(&self, store: SqliteStore, device: String, url: oneshot::Sender<String>) -> Result<Self::Line, Trouble>;
    /// An account linked before. Needs no network.
    async fn open(&self, store: SqliteStore) -> Result<Self::Line, Trouble>;
}

/// A linked account's connection.
#[allow(async_fn_in_trait)]
pub trait Line: Clone + 'static {
    /// Connects. What arrives ends when the connection does.
    async fn receive(&self) -> Result<Arriving, Trouble>;
    async fn send(&self, to: &Thread, body: ContentBody, timestamp: u64) -> Result<(), Trouble>;
    async fn find(&self, username: &str) -> Result<Option<ServiceId>, Trouble>;
    /// The name a person chose.
    async fn name(&self, person: Uuid, key: ProfileKey) -> Result<Option<String>, Trouble>;
    async fn unlink(&self) -> Result<(), Trouble>;
}

pub struct Live;

impl Network for Live {
    type Line = Manager<SqliteStore, Registered>;

    async fn link(&self, store: SqliteStore, device: String, url: oneshot::Sender<String>) -> Result<Self::Line, Trouble> {
        let (tx, rx) = futures_channel::oneshot::channel();
        let linking = Manager::link_secondary_device(store, SignalServers::Production, device, tx);
        let (linked, ()) = future::join(linking, async {
            if let Ok(found) = rx.await {
                let _ = url.send(found.to_string());
            }
        }).await;
        linked.map_err(trouble)
    }

    async fn open(&self, store: SqliteStore) -> Result<Self::Line, Trouble> {
        Manager::load_registered(store).await.map_err(trouble)
    }
}

impl Line for Manager<SqliteStore, Registered> {
    async fn receive(&self) -> Result<Arriving, Trouble> {
        Ok(Box::pin(self.clone().receive_messages().await.map_err(trouble)?))
    }

    async fn send(&self, to: &Thread, body: ContentBody, timestamp: u64) -> Result<(), Trouble> {
        let mut manager = self.clone();
        match to {
            Thread::Contact(person) => manager.send_message(*person, body, timestamp).await,
            Thread::Group(key) => manager.send_message_to_group(key, body, timestamp).await,
        }.map(drop).map_err(trouble)
    }

    async fn find(&self, username: &str) -> Result<Option<ServiceId>, Trouble> {
        Ok(self.clone().lookup_username(username).await.map_err(trouble)?.map(Into::into))
    }

    async fn name(&self, person: Uuid, key: ProfileKey) -> Result<Option<String>, Trouble> {
        let profile = self.clone().retrieve_profile_by_uuid(person, key).await.map_err(trouble)?;
        Ok(profile.name.map(|n| match n.family_name {
            Some(family) => format!("{} {family}", n.given_name),
            None => n.given_name,
        }))
    }

    async fn unlink(&self) -> Result<(), Trouble> {
        self.unlink_self().await.map_err(trouble)
    }
}

fn trouble(e: Error<SqliteStoreError>) -> Trouble {
    let service = |e: &ServiceError| match e {
        ServiceError::Unauthorized => Some(Trouble::Unlinked),
        ServiceError::DeprecatedVersion => Some(Trouble::Outdated),
        ServiceError::WsError(_) | ServiceError::WsClosing { .. } | ServiceError::IO(_) | ServiceError::Timeout { .. } =>
            Some(Trouble::Other("the server can't be reached.".into())),
        ServiceError::DeviceLimitReached { max, .. } =>
            Some(Trouble::Other(format!("Signal allows {max} linked devices. Remove one on your phone first."))),
        _ => None,
    };
    match &e {
        Error::NoProvisioningMessageReceived
        | Error::ProvisioningError(ProvisioningError::MissingMessage | ProvisioningError::WsClosing | ProvisioningError::WsError { .. }) => Some(Trouble::Expired),
        Error::ProvisioningError(ProvisioningError::ServiceError(e)) | Error::ServiceError(e) => service(e),
        Error::MessageSenderError(e) => match &**e {
            MessageSenderError::ServiceError(e) => service(e),
            MessageSenderError::NotFound { .. } => Some(Trouble::NoSuchPerson),
            _ => None,
        },
        _ => None,
    }.unwrap_or_else(|| Trouble::Other(e.to_string()))
}
