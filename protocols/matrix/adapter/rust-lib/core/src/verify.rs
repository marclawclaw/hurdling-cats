//! Verifying this device by comparing emoji with another device of the same account.

use crate::{
    interface::contract::Result as Answer,
    session::{REMOTE, Session, impossible},
};
use futures_util::StreamExt as _;
use matrix_sdk::{
    Client,
    encryption::verification::{
        CancelInfo, SasState, SasVerification, Verification as Flow, VerificationRequest, VerificationRequestState as Request,
    },
    ruma::events::key::verification::{VerificationMethod, cancel::CancelCode, request::ToDeviceKeyVerificationRequestEvent},
};
use serde::Serialize;
use std::sync::{Arc, Weak};
use tokio::time::timeout;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Verification {
    /// Another device asks for it.
    Asked { device: String },
    /// Until the other device goes on.
    Waiting,
    /// The person compares these with what the other device shows.
    Compare { emoji: Vec<Emoji> },
    /// They match here. Until the other device says so too.
    Matched,
    /// It ended without verifying anything, and why.
    Failed { why: String },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Emoji {
    pub symbol: String,
    pub name: String,
}

/// The one that is under way, or how the last one failed.
pub struct Current {
    pub step: Verification,
    pub request: Option<VerificationRequest>,
    pub sas: Option<SasVerification>,
    /// Names it while there is no request yet.
    asking: Option<Arc<()>>,
}

impl Session {
    pub fn verification(&self) -> Option<Verification> {
        self.verification.lock().unwrap().as_ref().map(|v| v.step.clone())
    }

    /// Accepts what another device asks for, or asks the others.
    pub fn verify(self: &Arc<Self>) -> Answer<()> {
        let asking = Arc::new(());
        let asked = {
            let mut current = self.verification.lock().unwrap();
            match current.as_ref() {
                Some(Current { step: Verification::Asked { .. }, request, .. }) => request.clone(),
                Some(Current { step: Verification::Failed { .. }, .. }) | None => {
                    *current = Some(Current { step: Verification::Waiting, request: None, sas: None, asking: Some(asking.clone()) });
                    None
                }
                Some(_) => return Err(impossible("A verification is under way.")),
            }
        };
        self.events.settings_changed();
        let s = self.clone();
        self.spawn(async move {
            if let Some(request) = asked {
                if let Err(why) = accept(&request).await {
                    s.verification_ended(request.flow_id(), Some(why));
                }
                return;
            }
            let answer = timeout(REMOTE, ask(&s.client)).await.unwrap_or(Err("The server didn't answer.".into()));
            // It may have been cancelled meanwhile, and another one begun.
            let wanted = {
                let mut current = s.verification.lock().unwrap();
                let ours = current.as_mut().filter(|c| c.asking.as_ref().is_some_and(|a| Arc::ptr_eq(a, &asking)));
                let wanted = ours.is_some();
                if let Some(c) = ours {
                    *c = match &answer {
                        Ok(request) => Current { step: Verification::Waiting, request: Some(request.clone()), sas: None, asking: None },
                        Err(why) => failure(why.clone()),
                    };
                }
                wanted
            };
            match answer {
                Ok(request) if wanted => s.follow_request(request),
                Ok(request) => drop(request.cancel().await),
                Err(_) => s.events.settings_changed(),
            }
        });
        Ok(())
    }

    /// Whether the other device shows the same emoji.
    pub fn verify_match(self: &Arc<Self>, same: bool) -> Answer<()> {
        let (sas, flow) = match self.verification.lock().unwrap().as_ref() {
            Some(Current { step: Verification::Compare { .. }, sas: Some(sas), request: Some(r), .. }) => {
                (sas.clone(), r.flow_id().to_owned())
            }
            _ => return Err(impossible("There is nothing to compare.")),
        };
        let s = self.clone();
        self.spawn(async move {
            let told = if same { sas.confirm().await } else { sas.mismatch().await };
            if told.is_err() {
                s.verification_ended(&flow, Some("The server can't be reached.".into()));
            }
        });
        Ok(())
    }

    pub fn verify_cancel(self: &Arc<Self>) {
        let current = self.verification.lock().unwrap().take();
        self.spawn(async move {
            match current {
                // Cancels the request too. The other way around, the other device could still finish it.
                Some(Current { sas: Some(sas), .. }) => drop(sas.cancel().await),
                Some(Current { request: Some(request), .. }) => drop(request.cancel().await),
                _ => {}
            }
        });
        self.events.settings_changed();
    }

    fn follow_request(self: &Arc<Self>, request: VerificationRequest) {
        let s = self.clone();
        self.spawn(async move {
            let flow = request.flow_id().to_owned();
            let show = |step, sas| s.go_on(&flow, Some(Current { step, request: Some(request.clone()), sas, asking: None }));
            let done = follow(request.clone(), show).await;
            s.verification_ended(&flow, done.err());
        });
    }

    fn verification_ended(&self, flow: &str, why: Option<String>) {
        self.go_on(flow, why.map(failure));
    }

    /// Shows what became of a request, unless another one has taken its place.
    fn go_on(&self, flow: &str, next: Option<Current>) {
        {
            let mut current = self.verification.lock().unwrap();
            if !current.as_ref().and_then(|c| c.request.as_ref()).is_some_and(|r| r.flow_id() == flow) {
                return;
            }
            *current = next;
        }
        self.events.settings_changed();
    }

    /// Requests of our own other devices. Those of other people are left alone.
    pub(crate) fn hear_verification_requests(self: &Arc<Self>) {
        let s: Weak<Self> = Arc::downgrade(self);
        self.client.add_event_handler(move |ev: ToDeviceKeyVerificationRequestEvent| {
            let s = s.clone();
            async move {
                let Some(s) = s.upgrade().filter(|s| s.me == ev.sender) else { return };
                let Some(request) = s.client.encryption().get_verification_request(&ev.sender, &ev.content.transaction_id).await else {
                    return;
                };
                {
                    let mut current = s.verification.lock().unwrap();
                    if !matches!(current.as_ref().map(|c| &c.step), None | Some(Verification::Failed { .. } | Verification::Asked { .. })) {
                        return;
                    }
                    *current = Some(Current { step: Verification::Waiting, request: Some(request.clone()), sas: None, asking: None });
                }
                s.follow_request(request);
            }
        });
    }
}

fn failure(why: String) -> Current {
    Current { step: Verification::Failed { why }, request: None, sas: None, asking: None }
}

/// Asks the account's other devices.
async fn ask(client: &Client) -> Result<VerificationRequest, String> {
    let me = client.user_id().ok_or("not logged in")?;
    let identity = client
        .encryption()
        .get_user_identity(me)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Your account's other devices aren't known yet. Try again in a moment.")?;
    identity.request_verification_with_methods(vec![VerificationMethod::SasV1]).await.map_err(|_| "The server can't be reached.".into())
}

async fn accept(request: &VerificationRequest) -> Result<(), String> {
    request.accept_with_methods(vec![VerificationMethod::SasV1]).await.map_err(|_| "The server can't be reached.".into())
}

/// Follows a request to its end. `Ok` when both sides said the emoji match, or when it ended without us.
async fn follow(request: VerificationRequest, show: impl Fn(Verification, Option<SasVerification>)) -> Result<(), String> {
    let mut changes = std::pin::pin!(request.changes());
    let mut state = Some(request.state());
    while let Some(now) = state {
        match now {
            Request::Created { .. } => show(Verification::Waiting, None),
            Request::Requested { other_device_data, .. } => {
                let device = other_device_data.display_name().unwrap_or("Another device");
                show(Verification::Asked { device: format!("{device} ({})", other_device_data.device_id()) }, None);
            }
            Request::Ready { .. } => {
                show(Verification::Waiting, None);
                // Whoever asked begins.
                if request.we_started() {
                    request.start_sas().await.map_err(|_| "The server can't be reached.")?;
                }
            }
            Request::Transitioned { verification: Flow::SasV1(sas) } => {
                // When both devices begin at the same moment, the other's beginning may replace ours.
                let replaced = async {
                    loop {
                        match changes.next().await {
                            Some(next @ Request::Transitioned { .. }) => return next,
                            Some(_) => {}
                            None => std::future::pending().await,
                        }
                    }
                };
                tokio::select! {
                    biased;
                    next = replaced => {
                        state = Some(next);
                        continue;
                    }
                    done = compare(sas, &show) => return done,
                }
            }
            Request::Transitioned { .. } => return Err("The other device wants to verify in a way Hurdling Cats doesn't have.".into()),
            Request::Done => return Ok(()),
            Request::Cancelled(info) => return ended(&info),
        }
        state = changes.next().await;
    }
    Err("The verification stopped.".into())
}

async fn compare(sas: SasVerification, show: impl Fn(Verification, Option<SasVerification>)) -> Result<(), String> {
    let mut changes = std::pin::pin!(sas.changes());
    let mut state = Some(sas.state());
    while let Some(now) = state {
        match now {
            SasState::Started { .. } => sas.accept().await.map_err(|_| "The server can't be reached.")?,
            SasState::KeysExchanged { emojis: Some(e), .. } => {
                let emoji = e.emojis.iter().map(|e| Emoji { symbol: e.symbol.into(), name: e.description.into() }).collect();
                show(Verification::Compare { emoji }, Some(sas.clone()));
            }
            SasState::KeysExchanged { emojis: None, .. } => {
                let _ = sas.cancel().await;
                return Err("The other device can't show emoji.".into());
            }
            SasState::Confirmed => show(Verification::Matched, Some(sas.clone())),
            SasState::Done { .. } => return Ok(()),
            SasState::Cancelled(info) => return ended(&info),
            SasState::Created { .. } | SasState::Accepted { .. } => {}
        }
        state = changes.next().await;
    }
    Err("The verification stopped.".into())
}

fn ended(info: &CancelInfo) -> Result<(), String> {
    Err(match info.cancel_code() {
        // Yet another device answered.
        CancelCode::Accepted => return Ok(()),
        CancelCode::MismatchedSas => "The emoji didn't match, so nothing was verified. If you compared the right devices, someone may be \
            interfering: change your password."
            .into(),
        CancelCode::Timeout => "It took too long. Try again.".into(),
        CancelCode::User if info.cancelled_by_us() => return Ok(()),
        CancelCode::User => "It was cancelled on the other device.".into(),
        _ => format!("The verification failed: {}", info.reason()),
    })
}
