//! What goes to and comes from Signal's servers, and nothing else, so that tests can put their own here.
//! `Live` has run against Signal's mock server (see `../../../../test-server`), and never against Signal.

use crate::{interface::contract::MAX_IMAGE, secrets::Key, translate::Timer};
use futures_util::{AsyncReadExt as _, Stream, future};
use presage::{
    Error, Manager,
    libsignal_service::{
        attachment_cipher::decrypt_in_place,
        configuration::SignalServers,
        content::ContentBody,
        prelude::{AttachmentIdentifier, MessageSenderError, ProfileKey, ProtobufMessage as _, Uuid},
        protocol::{Aci, ServiceId},
        provisioning::ProvisioningError,
        push_service::{PushService, ServiceError},
        sender::{AttachmentSpec, AttachmentUploadError},
    },
    manager::{Registered, TransferArchive},
    model::messages::Received,
    proto::{AttachmentPointer, ContactDetails},
    store::Thread,
};
use presage_store_sqlite::{SqliteStore, SqliteStoreError};
use reqwest_websocket::HandshakeError;
use sha2::{Digest as _, Sha256};
use std::{pin::Pin, time::Duration};
use tokio::{sync::oneshot, task::spawn_blocking};

/// The most that is read for a picture. Padded and encrypted, a file is up to a twentieth longer.
const MAX_DOWNLOAD: usize = MAX_IMAGE + MAX_IMAGE / 10;
/// The most that is read for the archive of old chats, which is held in memory. It has no pictures or other files.
const MAX_ARCHIVE: usize = 512 << 20;
/// How long the server may wait for the phone before it answers. presage allows a little more.
const WAIT: Duration = Duration::from_secs(50);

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
    /// A file is larger than what we take.
    TooLarge,
    Other(String),
}

/// What the phone did about the archive of its chats.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offer {
    /// Nothing yet.
    Later,
    Here(Vec<u8>),
    /// It won't send one, and why.
    None(String),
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
    /// Downloads a picture.
    async fn fetch(&self, picture: &AttachmentPointer) -> Result<Vec<u8>, Trouble>;
    /// The key of the archive that the phone makes of its chats. Known only right after linking, and if it makes one.
    fn history_key(&self) -> Option<Key>;
    /// Waits a while for that archive.
    async fn history(&self) -> Result<Offer, Trouble>;
    /// Uploads a file. `described` is its pointer without where it is, which the answer has.
    async fn upload(&self, described: &AttachmentPointer, file: Vec<u8>) -> Result<AttachmentPointer, Trouble>;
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
                let _ = url.send(asking(found.as_str()));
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

    /// Not with presage's `get_attachment`, which reads however much there is before it looks at it.
    async fn fetch(&self, picture: &AttachmentPointer) -> Result<Vec<u8>, Trouble> {
        let gone = || Trouble::Other("the picture is no longer there. Signal keeps them for some weeks only.".into());
        let file = download(picture, MAX_DOWNLOAD).await?.ok_or_else(gone)?;
        let picture = picture.clone();
        // Messages arrive on this thread.
        spawn_blocking(move || decrypt(&picture, file)).await.unwrap_or_else(|e| Err(Trouble::Other(e.to_string())))
    }

    fn history_key(&self) -> Option<Key> {
        self.registration_data().ephemeral_backup_key()
    }

    async fn history(&self) -> Result<Offer, Trouble> {
        let none = |why: &str| Ok(Offer::None(why.into()));
        match self.transfer_archive(WAIT).await.map_err(trouble)? {
            None => Ok(Offer::Later),
            Some(TransferArchive::Uploaded { cdn, key }) => {
                let at = AttachmentPointer {
                    cdn_number: Some(cdn),
                    attachment_identifier: Some(AttachmentIdentifier::CdnKey(key)),
                    ..Default::default()
                };
                match download(&at, MAX_ARCHIVE).await? {
                    Some(archive) => Ok(Offer::Here(archive)),
                    None => none("What your phone sent is no longer on Signal's servers."),
                }
            }
            Some(TransferArchive::RelinkRequested) => none("Sending them was stopped on your phone."),
            Some(TransferArchive::ContinueWithoutUpload) => none("Your phone couldn't send them."),
        }
    }

    async fn upload(&self, described: &AttachmentPointer, file: Vec<u8>) -> Result<AttachmentPointer, Trouble> {
        let spec = AttachmentSpec {
            content_type: described.content_type().into(),
            length: file.len(),
            file_name: described.file_name.clone(),
            width: described.width,
            height: described.height,
            ..Default::default()
        };
        self.upload_attachment(spec, file).await.map_err(trouble)?.map_err(|e| match &e {
            AttachmentUploadError::ServiceError(e) => service_trouble(e).unwrap_or_else(|| Trouble::Other(e.to_string())),
            AttachmentUploadError::IoError(_) => no_server(),
        })
    }

    async fn unlink(&self) -> Result<(), Trouble> {
        self.unlink_self().await.map_err(trouble)
    }
}

/// What the code says to the phone. Without `backup5`, it doesn't offer to send its chats.
fn asking(url: &str) -> String {
    format!("{url}&capabilities=backup5")
}

/// A file as it lies on Signal's servers, encrypted. `None` if it isn't there.
async fn download(at: &AttachmentPointer, most: usize) -> Result<Option<Vec<u8>>, Trouble> {
    let mut service = PushService::new(SignalServers::Production, None, "presage-rs");
    let answer = match service.get_attachment(at).await {
        Ok(answer) => answer,
        Err(ServiceError::Http(e)) if e.status().is_some_and(|s| matches!(s.as_u16(), 403 | 404 | 410)) => return Ok(None),
        Err(e) => return Err(service_trouble(&e).unwrap_or_else(|| Trouble::Other(e.to_string()))),
    };
    let mut file = Vec::new();
    answer.stream.take(most as u64 + 1).read_to_end(&mut file).await.map_err(|_| no_server())?;
    if file.len() > most { Err(Trouble::TooLarge) } else { Ok(Some(file)) }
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

/// Only what the sender's pointer describes, without the padding. Its digest is of the encrypted file, or from the phone's
/// archive of the decrypted one.
fn decrypt(picture: &AttachmentPointer, mut file: Vec<u8>) -> Result<Vec<u8>, Trouble> {
    let damaged = || Trouble::Other("the picture is damaged.".into());
    let key = picture.key().try_into().map_err(|_| damaged())?;
    let described = |file: &[u8]| Sha256::digest(file)[..] == *picture.digest();
    let whole = described(&file);
    decrypt_in_place(key, &mut file).map_err(|_| damaged())?;
    file.truncate(picture.size() as usize);
    if whole || described(&file) { Ok(file) } else { Err(damaged()) }
}

fn no_server() -> Trouble {
    Trouble::Other("the server can't be reached.".into())
}

fn service_trouble(e: &ServiceError) -> Option<Trouble> {
    match e {
        ServiceError::Unauthorized => Some(Trouble::Unlinked),
        ServiceError::DeprecatedVersion => Some(Trouble::Outdated),
        // How connecting to receive is refused.
        ServiceError::WsError(e) if let reqwest_websocket::Error::Handshake(HandshakeError::UnexpectedStatusCode(status)) = &**e => {
            match status.as_u16() {
                401 | 403 => Some(Trouble::Unlinked),
                499 => Some(Trouble::Outdated),
                _ => Some(no_server()),
            }
        }
        ServiceError::WsError(_)
        | ServiceError::WsClosing { .. }
        | ServiceError::IO(_)
        | ServiceError::Timeout { .. }
        | ServiceError::Http(_) => Some(no_server()),
        ServiceError::AttachmentTooLarge => Some(Trouble::TooLarge),
        ServiceError::DeviceLimitReached { max, .. } => {
            Some(Trouble::Other(format!("Signal allows {max} linked devices. Remove one on your phone first.")))
        }
        _ => None,
    }
}

fn trouble(e: Error<SqliteStoreError>) -> Trouble {
    match &e {
        Error::NoProvisioningMessageReceived
        | Error::ProvisioningError(ProvisioningError::MissingMessage | ProvisioningError::WsClosing | ProvisioningError::WsError { .. }) => Some(Trouble::Expired),
        Error::ProvisioningError(ProvisioningError::ServiceError(e)) | Error::ServiceError(e) => service_trouble(e),
        Error::MessageSenderError(e) => match &**e {
            MessageSenderError::ServiceError(e) => service_trouble(e),
            MessageSenderError::NotFound { .. } => Some(Trouble::NoSuchPerson),
            _ => None,
        },
        _ => None,
    }.unwrap_or_else(|| Trouble::Other(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use presage::{libsignal_service::attachment_cipher::encrypt_in_place, proto::contact_details::Avatar};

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
    fn the_code_asks_the_phone_for_its_chats() {
        // What Signal for Android looks for before it offers that.
        let url = asking("sgnl://linkdevice?uuid=AAAA&pub_key=BBBB");
        assert_eq!(url, "sgnl://linkdevice?uuid=AAAA&pub_key=BBBB&capabilities=backup5");
    }

    #[test]
    fn a_picture_is_what_its_pointer_describes() {
        let key = [7; 64];
        // Senders pad it, so that its length tells less.
        let mut file = b"a cat\0\0\0".to_vec();
        encrypt_in_place([1; 16], key, &mut file);
        let digest = Some(Sha256::digest(&file).to_vec());
        let pointer = AttachmentPointer { key: Some(key.into()), size: Some(5), digest, ..Default::default() };
        assert_eq!(decrypt(&pointer, file.clone()).unwrap(), b"a cat");
        let in_archive = |contents: &[u8]| AttachmentPointer { digest: Some(Sha256::digest(contents).to_vec()), ..pointer.clone() };
        assert_eq!(decrypt(&in_archive(b"a cat"), file.clone()).unwrap(), b"a cat");
        assert!(decrypt(&in_archive(b"a dog"), file.clone()).is_err());
        assert!(decrypt(&pointer, file[1..].to_vec()).is_err());
        assert!(decrypt(&AttachmentPointer { key: Some(vec![8; 64]), ..pointer.clone() }, file.clone()).is_err());
        assert!(decrypt(&AttachmentPointer { digest: None, ..pointer }, file).is_err());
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
