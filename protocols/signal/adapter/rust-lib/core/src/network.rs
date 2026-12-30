//! What goes to and comes from Signal's servers, and nothing else, so that tests can put their own here.
//! `Live` has run against Signal's mock server (see `../../../../test-server`), and never against Signal.

use crate::translate::Timer;
use futures_util::{Stream, future};
use presage::{
    Error, Manager,
    libsignal_service::{
        configuration::SignalServers,
        content::ContentBody,
        prelude::{MessageSenderError, ProfileKey, ProtobufMessage as _, Uuid},
        protocol::{Aci, ServiceId},
        provisioning::ProvisioningError,
        push_service::ServiceError,
    },
    manager::Registered,
    model::messages::Received,
    proto::{AttachmentPointer, ContactDetails},
    store::Thread,
};
use presage_store_sqlite::{SqliteStore, SqliteStoreError};
use reqwest_websocket::HandshakeError;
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
    /// The timers in a list of contacts that the phone sent.
    async fn timers(&self, contacts: &AttachmentPointer) -> Result<Vec<Timer>, Trouble>;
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
        })
        .await;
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
        }
        .map(drop)
        .map_err(trouble)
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

    async fn timers(&self, contacts: &AttachmentPointer) -> Result<Vec<Timer>, Trouble> {
        timers(&self.get_attachment(contacts).await.map_err(trouble)?)
    }

    async fn unlink(&self) -> Result<(), Trouble> {
        self.unlink_self().await.map_err(trouble)
    }
}

/// The file has one contact after the other, each with its length before it and its picture after it.
fn timers(mut file: &[u8]) -> Result<Vec<Timer>, Trouble> {
    let damaged = || Trouble::Other("the list of contacts is damaged.".into());
    let mut timers = Vec::new();
    while !file.is_empty() {
        let c = ContactDetails::decode_length_delimited(&mut file).map_err(|_| damaged())?;
        let picture = c.avatar.as_ref().map_or(0, |a| a.length() as usize);
        file = file.get(picture..).ok_or_else(damaged)?;
        let person = c.aci_binary.as_deref().and_then(|b| Uuid::from_slice(b).ok()).or_else(|| Uuid::parse_str(c.aci()).ok());
        // Some have only a number, and padding looks like contacts with nothing at all.
        if let Some(person) = person {
            let version = c.expire_timer_version.filter(|&v| v > 0).unwrap_or(1);
            timers.push(Timer {
                person: ServiceId::from(Aci::from(person)).service_id_string(),
                seconds: c.expire_timer(),
                version: Some(version),
            });
        }
    }
    Ok(timers)
}

fn trouble(e: Error<SqliteStoreError>) -> Trouble {
    let service = |e: &ServiceError| match e {
        ServiceError::Unauthorized => Some(Trouble::Unlinked),
        ServiceError::DeprecatedVersion => Some(Trouble::Outdated),
        // How connecting to receive is refused.
        ServiceError::WsError(e) if let reqwest_websocket::Error::Handshake(HandshakeError::UnexpectedStatusCode(status)) = &**e => {
            match status.as_u16() {
                401 | 403 => Some(Trouble::Unlinked),
                499 => Some(Trouble::Outdated),
                _ => Some(Trouble::Other("the server can't be reached.".into())),
            }
        }
        ServiceError::WsError(_) | ServiceError::WsClosing { .. } | ServiceError::IO(_) | ServiceError::Timeout { .. } => {
            Some(Trouble::Other("the server can't be reached.".into()))
        }
        ServiceError::DeviceLimitReached { max, .. } => {
            Some(Trouble::Other(format!("Signal allows {max} linked devices. Remove one on your phone first.")))
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use presage::proto::contact_details::Avatar;

    #[test]
    fn a_refused_connection_says_why() {
        let refused = |status: u16| {
            let e = HandshakeError::UnexpectedStatusCode(status.try_into().unwrap());
            trouble(Error::ServiceError(reqwest_websocket::Error::from(e).into()))
        };
        assert_eq!([refused(401), refused(403), refused(499)], [Trouble::Unlinked, Trouble::Unlinked, Trouble::Outdated]);
        assert!(matches!(refused(500), Trouble::Other(_)));
    }

    #[test]
    fn timers_are_read_from_a_contact_list() {
        let (bob, eve) = (Uuid::from_u128(0xbbbb), Uuid::from_u128(0xeeee));
        let mut file = ContactDetails {
            aci_binary: Some(bob.as_bytes().to_vec()),
            expire_timer: Some(60),
            expire_timer_version: Some(3),
            avatar: Some(Avatar { length: Some(4), ..Default::default() }),
            ..Default::default()
        }
        .encode_length_delimited_to_vec();
        file.extend([255; 4]);
        file.extend(ContactDetails { aci: Some(eve.to_string()), ..Default::default() }.encode_length_delimited_to_vec());
        file.extend([0; 5]);
        let timer = |person: Uuid, seconds, version| Timer { person: person.to_string(), seconds, version: Some(version) };
        assert_eq!(timers(&file).unwrap(), [timer(bob, 60, 3), timer(eve, 0, 1)]);
        // Half a list must not pass for a whole one.
        assert!(timers(&file[..20]).is_err());
    }
}
