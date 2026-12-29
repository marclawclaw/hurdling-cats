//! A person's own Freenet node, over its WebSocket.

use freenet_stdlib::{
    client_api::{ClientRequest, ContractRequest, ContractResponse, ErrorKind, HostResponse, WebApi},
    prelude::*,
};
use futures_util::StreamExt as _;
use std::{future::Future, sync::Arc, time::Duration};
use tokio::time::{Instant, timeout_at};

/// How long the node may look on the network for something.
const WAIT: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
    /// The node answered that it can't, in its own words.
    Refused(String),
    /// No answer: what was asked may or may not have happened.
    Silent,
}

pub type Result<T> = std::result::Result<T, Fail>;

pub trait Node: Send + Sync + 'static {
    /// The key River's author signs with which room contract is the newest.
    const AUTHOR: &'static str = "9Ebskq4y7NvJpTQTrF1FAxU8g6bR4Rhe4TRikXba55EJ";
    type Link: Link;
    /// `address` is as `check_address` takes it.
    fn connect(&self, address: &str) -> impl Future<Output = Result<Self::Link>> + Send;
}

/// One connection, over which one contract is followed.
pub trait Link: Send + 'static {
    /// The contract's state. `None` if the node knows of no such contract, which on a network is no proof. With
    /// `code`, the node also gets hold of the contract's code.
    fn get(&mut self, id: ContractInstanceId, code: bool) -> impl Future<Output = Result<Option<Vec<u8>>>> + Send;
    fn put(&mut self, code: &'static [u8], parameters: Vec<u8>, state: Vec<u8>) -> impl Future<Output = Result<()>> + Send;
    /// Has `changed` tell of this contract.
    fn subscribe(&mut self, id: ContractInstanceId) -> impl Future<Output = Result<()>> + Send;
    /// Success doesn't mean that the contract took the change: it drops what its rules forbid without a word.
    fn update(&mut self, key: ContractKey, delta: Vec<u8>) -> impl Future<Output = Result<()>> + Send;
    /// Waits until a contract subscribed to has changed, by us or by others, and answers its new state if the node gave
    /// it whole. Can be given up without losing anything.
    fn changed(&mut self) -> impl Future<Output = Result<Option<Vec<u8>>>> + Send;
}

/// Reads an address as a person types it: the node's own page, or only a port. Only this computer's, as the
/// connection isn't encrypted.
pub fn check_address(typed: &str) -> std::result::Result<String, &'static str> {
    let rest = typed.trim();
    let rest = ["ws://", "http://"].iter().find_map(|s| rest.strip_prefix(s)).unwrap_or(rest);
    let place = rest.split('/').next().unwrap_or_default();
    let (host, port) = place.rsplit_once(':').unwrap_or(("127.0.0.1", place));
    let port: u16 = port.parse().ok().filter(|p| *p > 0).ok_or("A node's address looks like 127.0.0.1:7509.")?;
    match host {
        "127.0.0.1" | "localhost" | "[::1]" => Ok(format!("{host}:{port}")),
        _ => Err("Only a node on this computer can be used, such as 127.0.0.1:7509."),
    }
}

#[derive(Clone)]
pub struct Live;

pub struct Socket {
    api: WebApi,
    /// A change that came while an answer was waited for. A later one takes its place, as each is the whole state.
    changed: Option<Option<Vec<u8>>>,
}

enum Heard {
    Answer(ContractResponse),
    Refusal(String),
    Change(Option<Vec<u8>>),
}

impl Node for Live {
    type Link = Socket;

    async fn connect(&self, address: &str) -> Result<Socket> {
        let url = format!("ws://{address}/v1/contract/command?encodingProtocol=native");
        let (ws, _) = timeout_at(Instant::now() + Duration::from_secs(10), tokio_tungstenite::connect_async(url))
            .await
            .map_err(|_| Fail::Silent)?
            .map_err(|_| Fail::Silent)?;
        Ok(Socket { api: WebApi::start(ws), changed: None })
    }
}

impl Socket {
    async fn hear(&mut self) -> Result<Heard> {
        loop {
            // Unlike `recv`, this can be given up without losing anything.
            return match self.api.next().await.ok_or(Fail::Silent)? {
                Ok(HostResponse::ContractResponse(ContractResponse::UpdateNotification { update, .. })) => {
                    Ok(Heard::Change(match update {
                        UpdateData::State(s) | UpdateData::StateAndDelta { state: s, .. } => Some(s.into_bytes()),
                        _ => None,
                    }))
                }
                Ok(HostResponse::ContractResponse(r)) => Ok(Heard::Answer(r)),
                Ok(_) => continue,
                Err(e) => match e.kind() {
                    ErrorKind::RequestError(_) | ErrorKind::OperationError { .. } | ErrorKind::Unhandled { .. } => {
                        Ok(Heard::Refusal(e.kind().to_string()))
                    }
                    _ => Err(Fail::Silent),
                },
            };
        }
    }

    async fn ask<T>(&mut self, request: ContractRequest<'static>, answer: impl Fn(ContractResponse) -> Option<T> + Send) -> Result<T> {
        let until = Instant::now() + WAIT;
        timeout_at(until, self.api.send(ClientRequest::ContractOp(request))).await.map_err(|_| Fail::Silent)?.map_err(|_| Fail::Silent)?;
        loop {
            match timeout_at(until, self.hear()).await.map_err(|_| Fail::Silent)?? {
                Heard::Answer(r) => {
                    if let Some(answer) = answer(r) {
                        return Ok(answer);
                    }
                }
                Heard::Refusal(why) => return Err(Fail::Refused(why)),
                Heard::Change(state) => self.changed = Some(state),
            }
        }
    }
}

impl Link for Socket {
    async fn get(&mut self, id: ContractInstanceId, code: bool) -> Result<Option<Vec<u8>>> {
        let request = ContractRequest::Get { key: id, return_contract_code: code, subscribe: false, blocking_subscribe: false };
        self.ask(request, |r| match r {
            ContractResponse::GetResponse { key, state, .. } if *key.id() == id => Some(Some(state.to_vec())),
            ContractResponse::NotFound { instance_id } if instance_id == id => Some(None),
            _ => None,
        })
        .await
    }

    async fn put(&mut self, code: &'static [u8], parameters: Vec<u8>, state: Vec<u8>) -> Result<()> {
        let contract = ContractContainer::from(ContractWasmAPIVersion::V1(WrappedContract::new(
            Arc::new(ContractCode::from(code)),
            Parameters::from(parameters),
        )));
        let wanted = contract.key();
        let request = ContractRequest::Put {
            contract,
            state: WrappedState::new(state),
            related_contracts: Default::default(),
            subscribe: false,
            blocking_subscribe: false,
        };
        self.ask(request, |r| matches!(r, ContractResponse::PutResponse { key } if key == wanted).then_some(())).await
    }

    /// Asked for by itself: a node in local mode ignores the `subscribe` of a Get or Put without saying so.
    async fn subscribe(&mut self, id: ContractInstanceId) -> Result<()> {
        let done = self.ask(ContractRequest::Subscribe { key: id, summary: None }, |r| match r {
            ContractResponse::SubscribeResponse { key, subscribed } if *key.id() == id => Some(subscribed),
            ContractResponse::NotFound { instance_id } if instance_id == id => Some(false),
            _ => None,
        });
        if done.await? { Ok(()) } else { Err(Fail::Refused("not subscribed".into())) }
    }

    async fn update(&mut self, key: ContractKey, delta: Vec<u8>) -> Result<()> {
        let request = ContractRequest::Update { key, data: UpdateData::Delta(delta.into()) };
        self.ask(request, |r| matches!(r, ContractResponse::UpdateResponse { key: k, .. } if k == key).then_some(())).await
    }

    async fn changed(&mut self) -> Result<Option<Vec<u8>>> {
        loop {
            if let Some(state) = self.changed.take() {
                return Ok(state);
            }
            if let Heard::Change(state) = self.hear().await? {
                return Ok(state);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::check_address;

    #[test]
    fn only_a_node_on_this_computer() {
        for typed in ["127.0.0.1:7509", " http://127.0.0.1:7509/v1/contract/web/x/ ", "ws://127.0.0.1:7509", "7509"] {
            assert_eq!(check_address(typed).as_deref(), Ok("127.0.0.1:7509"), "{typed}");
        }
        for typed in ["", "node", "192.168.1.2:7509", "example.org:7509", "127.0.0.1:0", "127.0.0.1@example.org:80"] {
            assert!(check_address(typed).is_err(), "{typed}");
        }
    }
}
