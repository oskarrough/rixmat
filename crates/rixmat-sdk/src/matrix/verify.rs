//! Device verification: recovery-key unlock and emoji (SAS) verification
//! with the user's other devices. Nothing from matrix-sdk leaves this file;
//! the UI only sees [`VerifyState`].

use crate::{Action, VerifyState};
use futures_util::{Stream, StreamExt};
use matrix_sdk::{
    Client,
    encryption::{
        VerificationState,
        recovery::RecoveryState,
        verification::{SasState, SasVerification, VerificationRequest, VerificationRequestState},
    },
    event_handler::EventHandlerDropGuard,
    ruma::{
        OwnedTransactionId, OwnedUserId,
        events::key::verification::request::ToDeviceKeyVerificationRequestEvent,
    },
};
use std::{future::pending, pin::Pin, sync::Arc};
use tokio::{
    sync::{Notify, mpsc},
    task::JoinHandle,
};

type Changes<T> = Pin<Box<dyn Stream<Item = T>>>;

/// One verification flow with another device, from request to done.
struct Flow {
    request: VerificationRequest,
    request_changes: Option<Changes<VerificationRequestState>>,
    sas: Option<SasVerification>,
    sas_changes: Option<Changes<SasState>>,
    sas_requested: bool,
    sas_accepted: bool,
}

impl Flow {
    fn new(request: VerificationRequest) -> Self {
        Self {
            request_changes: Some(Box::pin(request.changes())),
            request,
            sas: None,
            sas_changes: None,
            sas_requested: false,
            sas_accepted: false,
        }
    }
    fn attach(&mut self, sas: SasVerification) {
        self.sas_changes = Some(Box::pin(sas.changes()));
        self.sas = Some(sas);
    }
}

pub(super) enum Wake {
    Base,
    Incoming(OwnedUserId, OwnedTransactionId),
    Flow,
    RequestEnded,
    SasEnded,
}

pub(super) struct Verifier {
    client: Client,
    /// Fires when verification or recovery state changes. Watched from a task of its own:
    /// eyeball keeps a waker per poll until the value changes, so polling them from the actor's
    /// loop on every wake piled up wakers for the whole session.
    base: Arc<Notify>,
    base_task: JoinHandle<()>,
    incoming: mpsc::UnboundedReceiver<(OwnedUserId, OwnedTransactionId)>,
    _handler: EventHandlerDropGuard,
    flow: Option<Flow>,
    /// What an active flow or a failure shows over the base state.
    phase: Option<VerifyState>,
}

impl Drop for Verifier {
    fn drop(&mut self) {
        self.base_task.abort();
    }
}

impl Verifier {
    pub fn new(client: &Client) -> Self {
        let (tx, incoming) = mpsc::unbounded_channel();
        let handle = client.add_event_handler(move |ev: ToDeviceKeyVerificationRequestEvent| {
            let tx = tx.clone();
            async move {
                let _ = tx.send((ev.sender, ev.content.transaction_id));
            }
        });
        let encryption = client.encryption();
        let (mut verification, mut recovery) =
            (encryption.verification_state(), Box::pin(encryption.recovery().state_stream()));
        let base = Arc::new(Notify::new());
        let notify = base.clone();
        let base_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    Some(_) = verification.next() => notify.notify_one(),
                    Some(_) = recovery.next() => notify.notify_one(),
                    else => break,
                }
            }
        });
        Self {
            base,
            base_task,
            incoming,
            _handler: client.event_handler_drop_guard(handle),
            flow: None,
            phase: None,
            client: client.clone(),
        }
    }

    pub fn state(&self) -> VerifyState {
        let encryption = self.client.encryption();
        derive(
            encryption.verification_state().get() == VerificationState::Verified,
            encryption.recovery().state() == RecoveryState::Enabled,
            self.phase.clone(),
        )
    }

    /// Waits for anything that may change [`Self::state`]. Cancel-safe, so it
    /// can sit in a `select!`; pass the result to [`Self::apply`].
    pub async fn wake(&mut self) -> Wake {
        {
            let Self { base, incoming, flow, .. } = self;
            let (request, sas) = match flow {
                Some(f) => (f.request_changes.as_mut(), f.sas_changes.as_mut()),
                None => (None, None),
            };
            tokio::select! {
                () = base.notified() => Wake::Base,
                Some((sender, id)) = incoming.recv() => Wake::Incoming(sender, id),
                item = next(request) => if item.is_some() { Wake::Flow } else { Wake::RequestEnded },
                item = next(sas) => if item.is_some() { Wake::Flow } else { Wake::SasEnded },
            }
        }
    }

    pub async fn apply(&mut self, wake: Wake) {
        match wake {
            Wake::Base => (),
            Wake::Incoming(sender, id) => self.incoming(sender, id).await,
            Wake::Flow => self.step().await,
            Wake::RequestEnded => {
                if let Some(f) = &mut self.flow {
                    f.request_changes = None;
                }
                self.step().await;
            }
            Wake::SasEnded => {
                if let Some(f) = &mut self.flow {
                    f.sas_changes = None;
                }
                self.step().await;
            }
        }
    }

    pub async fn dispatch(&mut self, action: Action) {
        let result = match action {
            Action::UnlockWithKey(key) => self.unlock(key.trim()).await,
            Action::StartEmojiVerify => self.start().await,
            Action::AcceptVerification => self.accept().await,
            Action::ConfirmEmojis => self.sas_call(Sas::Confirm).await,
            Action::MismatchEmojis => self.sas_call(Sas::Mismatch).await,
            Action::CancelVerification => {
                self.cancel().await;
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(message) = result {
            self.fail(message);
        } else {
            self.step().await;
        }
    }

    async fn unlock(&mut self, key: &str) -> Result<(), String> {
        if key.is_empty() {
            return Ok(());
        }
        match self.client.encryption().recovery().recover(key).await {
            Ok(()) => {
                self.phase = None;
                Ok(())
            }
            Err(e) => {
                // The error names what failed, never the key itself.
                tracing::warn!("Recovery failed: {e}");
                Err("That recovery key didn't unlock this account".into())
            }
        }
    }

    async fn start(&mut self) -> Result<(), String> {
        if self.flow.is_some() {
            return Ok(());
        }
        let encryption = self.client.encryption();
        let user = self.client.user_id().ok_or("Session has no user")?.to_owned();
        let identity = encryption
            .get_user_identity(&user)
            .await
            .map_err(|_| "Cannot read this account's identity")?
            .ok_or("Set up verification on another device first")?;
        let request = identity.request_verification().await.map_err(|_| "Cannot reach your other devices")?;
        self.phase = Some(VerifyState::Waiting);
        self.flow = Some(Flow::new(request));
        Ok(())
    }

    async fn incoming(&mut self, sender: OwnedUserId, flow_id: OwnedTransactionId) {
        // Only our own devices for now; a busy flow wins over a new one.
        if self.flow.is_some() || self.client.user_id() != Some(&sender) {
            return;
        }
        let Some(request) = self.client.encryption().get_verification_request(&sender, &flow_id).await else {
            return;
        };
        self.phase =
            Some(VerifyState::IncomingRequest { sender: sender.to_string(), flow_id: flow_id.to_string() });
        self.flow = Some(Flow::new(request));
        self.step().await;
    }

    async fn accept(&mut self) -> Result<(), String> {
        let Some(flow) = &mut self.flow else {
            return Ok(());
        };
        if matches!(flow.request.state(), VerificationRequestState::Requested { .. }) {
            flow.request.accept().await.map_err(|_| "Cannot accept the verification request")?;
            self.phase = Some(VerifyState::Waiting);
        }
        Ok(())
    }

    async fn sas_call(&mut self, call: Sas) -> Result<(), String> {
        let Some(sas) = self.flow.as_ref().and_then(|f| f.sas.clone()) else {
            return Ok(());
        };
        let result = match call {
            Sas::Confirm => sas.confirm().await,
            Sas::Mismatch => sas.mismatch().await,
        };
        result.map_err(|_| "Cannot reach the other device".into())
    }

    async fn cancel(&mut self) {
        self.phase = None;
        let Some(flow) = self.flow.take() else { return };
        let result = match &flow.sas {
            Some(sas) => sas.cancel().await,
            None => flow.request.cancel().await,
        };
        if let Err(e) = result {
            tracing::warn!("Cancelling verification failed: {e}");
        }
    }

    fn fail(&mut self, message: String) {
        self.flow = None;
        self.phase = Some(VerifyState::Failed(message));
    }

    /// Moves the flow along from whatever state matrix-sdk reports now.
    async fn step(&mut self) {
        if let Err(message) = self.try_step().await {
            if let Some(flow) = self.flow.take() {
                let _ = flow.request.cancel().await;
            }
            self.fail(message);
        }
    }

    async fn try_step(&mut self) -> Result<(), String> {
        let Some(flow) = &mut self.flow else {
            return Ok(());
        };
        if flow.sas.is_none() {
            match flow.request.state() {
                VerificationRequestState::Created { .. } => {
                    self.phase = Some(VerifyState::Waiting);
                }
                VerificationRequestState::Requested { .. } => (),
                VerificationRequestState::Ready { .. } => {
                    // The side that asked starts the emoji comparison.
                    if flow.request.we_started() && !flow.sas_requested {
                        flow.sas_requested = true;
                        match flow.request.start_sas().await {
                            Ok(Some(sas)) => flow.attach(sas),
                            Ok(None) => return Err("The other device can't compare emojis".into()),
                            Err(_) => return Err("Cannot start emoji verification".into()),
                        }
                    }
                    self.phase = Some(VerifyState::Waiting);
                }
                VerificationRequestState::Transitioned { verification } => match verification.sas() {
                    Some(sas) => flow.attach(sas),
                    None => return Err("The other device chose a method Rixmat can't do".into()),
                },
                VerificationRequestState::Done => {
                    self.finish();
                    return Ok(());
                }
                VerificationRequestState::Cancelled(info) => {
                    return Err(cancelled(info.reason(), info.cancelled_by_us()));
                }
            }
        }
        let Some(flow) = &mut self.flow else {
            return Ok(());
        };
        let Some(sas) = flow.sas.clone() else {
            return Ok(());
        };
        match sas.state() {
            SasState::Created { .. } | SasState::Accepted { .. } | SasState::Confirmed => {
                self.phase = Some(VerifyState::Waiting);
            }
            SasState::Started { .. } => {
                if !sas.we_started() && !flow.sas_accepted {
                    flow.sas_accepted = true;
                    sas.accept().await.map_err(|_| "Cannot accept emoji verification")?;
                }
                self.phase = Some(VerifyState::Waiting);
            }
            SasState::KeysExchanged { .. } => {
                let emojis = sas.emoji().ok_or("The other device can't show emojis")?;
                self.phase = Some(VerifyState::ComparingEmojis(
                    emojis.iter().map(|e| (e.symbol.to_owned(), e.description.to_owned())).collect(),
                ));
            }
            SasState::Done { .. } => self.finish(),
            SasState::Cancelled(info) => {
                return Err(cancelled(info.reason(), info.cancelled_by_us()));
            }
        }
        Ok(())
    }

    fn finish(&mut self) {
        self.flow = None;
        self.phase = None;
    }
}

enum Sas {
    Confirm,
    Mismatch,
}

async fn next<S: Stream + Unpin + ?Sized>(stream: Option<&mut S>) -> Option<S::Item> {
    match stream {
        Some(s) => s.next().await,
        None => pending().await,
    }
}

/// An active flow or failure shows over the base state; otherwise the device
/// counts as verified once cross-signing trusts it or recovery holds all secrets.
fn derive(cross_signed: bool, recovered: bool, phase: Option<VerifyState>) -> VerifyState {
    match phase {
        Some(phase) => phase,
        None if cross_signed || recovered => VerifyState::Verified,
        None => VerifyState::NeedsUnlock,
    }
}

fn cancelled(reason: &str, by_us: bool) -> String {
    if by_us {
        format!("Verification stopped: {reason}")
    } else {
        format!("The other device stopped verification: {reason}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_shows_over_base_state() {
        assert_eq!(derive(false, false, None), VerifyState::NeedsUnlock);
        assert_eq!(derive(true, false, None), VerifyState::Verified);
        assert_eq!(derive(false, true, None), VerifyState::Verified);
        let incoming = VerifyState::IncomingRequest { sender: "@a:b".into(), flow_id: "f".into() };
        assert_eq!(derive(true, true, Some(incoming.clone())), incoming);
        assert_eq!(
            derive(false, false, Some(VerifyState::Failed("x".into()))),
            VerifyState::Failed("x".into())
        );
    }

    #[test]
    fn cancel_messages_name_who_stopped() {
        assert!(cancelled("The user cancelled", true).starts_with("Verification stopped"));
        assert!(cancelled("The user cancelled", false).starts_with("The other device"));
    }
}
