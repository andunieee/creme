use freya::prelude::State;
use freya_cop::CopUri;

use crate::engine::PaymentRequest;

/// A flow to open: the order screen takes it when it appears.
#[derive(Clone, PartialEq)]
pub struct FlowRequest {
    pub uri: CopUri,
    /// The session to reopen, or none for a new one.
    pub session: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct PendingFlow(pub State<Option<FlowRequest>>);

/// An address to send to, scanned or pasted, for the send screen to pick up.
#[derive(Clone, Copy, PartialEq)]
pub struct PendingSend(pub State<Option<PaymentRequest>>);

/// Bumped when the wallet's data changed, so screens load it again.
#[derive(Clone, Copy, PartialEq)]
pub struct Refresh(pub State<u64>);

/// The transaction the transaction screen is about, by the id of its list row.
#[derive(Clone, Copy, PartialEq)]
pub struct SelectedTx(pub State<Option<String>>);
