//! The activity of the wallet: its chain transactions, as LWK knows them, and its Cassis
//! payments. A chain transaction made for a Cassis payment (a lockup, a claim, a refund) shows
//! inside the payment, not on its own.

use std::collections::{HashMap, HashSet};

use lwk_wollet::{WalletTx, elements::Address};

use super::{
    Engine,
    coins::LockedHtlcView,
    store::{
        CassisDirection, CassisStatus, CassisTx, CassisTxHash, CopServerUri, CopSession,
        CopSessionId, HtlcStep, PaymentExtraHash, RouteHop, hop_fees_msat, unix_now,
    },
};

/// The id prefix of a chain transaction in the lists; Cassis payments go by their bare hash.
const CHAIN: &str = "tx:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxKind {
    /// L-BTC to an address of the wallet.
    Received,
    /// L-BTC to another address.
    Sent,
    CassisSent,
    CassisReceived,
}

impl TxKind {
    pub fn label(self) -> &'static str {
        match self {
            TxKind::Received => "Received",
            TxKind::Sent => "Sent",
            TxKind::CassisSent => "Cassis sent",
            TxKind::CassisReceived => "Cassis received",
        }
    }

    pub fn incoming(self) -> bool {
        matches!(self, TxKind::Received | TxKind::CassisReceived)
    }

    pub fn cassis(self) -> bool {
        matches!(self, TxKind::CassisSent | TxKind::CassisReceived)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxStatus {
    /// Unconfirmed, or a Cassis payment under way.
    Pending,
    /// A Cassis payment that reported an error after locking its coins: the payee can still
    /// claim them until they are refunded.
    LikelyFailed,
    Done,
    Failed,
}

/// A transaction, as the lists show it.
#[derive(Clone, Debug, PartialEq)]
pub struct TxView {
    pub id: String,
    pub kind: TxKind,
    pub amount_sat: u64,
    pub fee_sat: u64,
    pub description: String,
    /// The note the payer left with a received Cassis payment.
    pub payer_note: Option<String>,
    pub at: u64,
    pub status: TxStatus,
    /// The icon of the server a Cassis payment was made in: a merchant's logo, or a friend's
    /// picture.
    pub icon: Option<Vec<u8>>,
}

/// A chain transaction a Cassis payment made.
#[derive(Clone, Debug, PartialEq)]
pub struct ChainStep {
    pub txid: String,
    pub step: &'static str,
    /// What it moved in or out of the wallet, fee included.
    pub net_sat: i64,
    pub confirmed: bool,
}

/// A transaction with everything the wallet knows of it, for its own screen.
#[derive(Clone, Debug, PartialEq)]
pub struct TxDetail {
    pub view: TxView,
    /// Which way a Cassis payment went.
    pub direction: Option<CassisDirection>,
    /// The chain transaction, for one.
    pub txid: Option<String>,
    /// The block it was confirmed in.
    pub height: Option<u32>,
    /// Where a send went.
    pub address: Option<String>,
    /// Where to see it on a block explorer.
    pub explorer: Option<String>,
    /// The merchant or server of a Cassis payment, as it called itself.
    pub peer: Option<String>,
    pub error: Option<String>,
    /// The hops a Cassis payment was sent over, what each charged, and the one it failed at.
    pub route: Vec<RouteHop>,
    pub hop_fees_msat: Vec<u64>,
    pub failed_hop: Option<u32>,
    /// When an invoice stops being payable, for Cassis payments.
    pub expires_at: Option<u64>,
    /// The COP session the payment was made in.
    pub cop_session: Option<CopSession>,
    /// The HTLCs the payment locked that are still waiting to be claimed or refunded.
    pub pending_htlcs: Vec<LockedHtlcView>,
    /// The chain transactions a Cassis payment made, oldest first.
    pub chain: Vec<ChainStep>,
}

fn cassis_view(t: &CassisTx, payer_note: Option<String>, icon: Option<Vec<u8>>) -> TxView {
    let kind = match t.direction {
        CassisDirection::Sent => TxKind::CassisSent,
        CassisDirection::Received => TxKind::CassisReceived,
    };
    // The invoice names what the history does not: its description, and the payee a payment
    // went to.
    let invoice = t.invoice.as_ref().map(|i| &i.0);
    let what = t
        .description
        .clone()
        .or_else(|| invoice.and_then(|i| i.body.description.clone()))
        .filter(|d| !d.is_empty());
    let who = t.peer.clone().or_else(|| {
        invoice
            .filter(|_| t.direction == CassisDirection::Sent)
            .map(|i| crate::fmt::short(&i.receiver.payee().to_string()))
    });
    let description = match (what, who) {
        (Some(d), Some(p)) => format!("{p}: {d}"),
        (Some(d), None) => d,
        (None, Some(p)) => p,
        (None, None) => "Cassis payment".to_owned(),
    };
    TxView {
        id: t.payment_hash.0.clone(),
        kind,
        amount_sat: t.amount_sat,
        fee_sat: t.fee_sat,
        description,
        payer_note,
        at: t.at,
        status: match t.status {
            CassisStatus::Pending if t.error.is_some() => TxStatus::LikelyFailed,
            CassisStatus::Pending => TxStatus::Pending,
            CassisStatus::Done => TxStatus::Done,
            CassisStatus::Failed => TxStatus::Failed,
        },
        icon,
    }
}

fn step_label(step: HtlcStep) -> &'static str {
    match step {
        HtlcStep::Lockup => "HTLC lockup",
        HtlcStep::Claim => "HTLC claim",
        HtlcStep::Refund => "HTLC refund",
    }
}

impl Engine {
    /// The address a chain transaction paid that is not the wallet's, if any.
    fn paid_address(&self, tx: &WalletTx) -> Option<String> {
        let params = self.chain().lwk.address_params();
        tx.tx.output.iter().enumerate().find_map(|(i, output)| {
            let ours = tx.outputs.get(i).is_some_and(Option::is_some);
            if ours || output.is_fee() {
                return None;
            }
            Address::from_script(&output.script_pubkey, None, params).map(|a| a.to_string())
        })
    }

    fn chain_view(&self, tx: &WalletTx) -> TxView {
        let net = self.0.wallet.net_sat(tx);
        let incoming = net > 0;
        let address = (!incoming).then(|| self.paid_address(tx)).flatten();
        TxView {
            id: format!("{CHAIN}{}", tx.txid),
            kind: if incoming {
                TxKind::Received
            } else {
                TxKind::Sent
            },
            // A send shows what left for the payee; the fee is apart.
            amount_sat: if incoming {
                net.unsigned_abs()
            } else {
                net.unsigned_abs().saturating_sub(tx.fee)
            },
            fee_sat: if incoming { 0 } else { tx.fee },
            description: match address {
                Some(address) => format!("To {}", crate::fmt::short(&address)),
                None if incoming => format!("{} payment", self.chain().name()),
                None => "To yourself".to_owned(),
            },
            payer_note: None,
            at: tx.timestamp.map_or_else(unix_now, u64::from),
            status: if tx.height.is_some() {
                TxStatus::Done
            } else {
                TxStatus::Pending
            },
            icon: None,
        }
    }

    /// The icon of the server the COP session `session` was opened with, if it gave one.
    fn session_icon(&self, session: &CopSessionId) -> Option<Vec<u8>> {
        let db = &self.0.db;
        let session = db.cop_sessions().get(session.clone()).ok()??;
        db.cop_servers().get(CopServerUri(session.uri)).ok()??.icon
    }

    fn explorer(&self, txid: &str) -> String {
        let path = if self.chain().is_mainnet() {
            "liquid"
        } else {
            "liquidtestnet"
        };
        format!("https://blockstream.info/{path}/tx/{txid}")
    }

    /// Every transaction, newest first.
    pub async fn transactions(&self) -> Result<Vec<TxView>, String> {
        let engine = self.clone();
        self.run(async move {
            let cassis = engine.0.db.cassis_txes().all().map_err(|e| e.to_string())?;
            // Only the chain transactions of a payment still in the history are hidden: one left
            // without its payment would otherwise show nowhere.
            let hashes: HashSet<&str> = cassis.iter().map(|t| t.payment_hash.0.as_str()).collect();
            let linked: HashMap<String, String> = engine
                .0
                .db
                .htlc_txes()
                .all()
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|row| (row.txid.0, row.payment_hash))
                .collect();
            let mut views: Vec<TxView> = engine
                .0
                .wallet
                .transactions()
                .iter()
                .filter(|tx| {
                    !linked
                        .get(&tx.txid.to_string())
                        .is_some_and(|hash| hashes.contains(hash.as_str()))
                })
                .map(|tx| engine.chain_view(tx))
                .collect();
            let notes: HashMap<String, String> = engine
                .0
                .db
                .payment_extras()
                .all()
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter_map(|extra| Some((extra.payment_hash.0, extra.note?)))
                .collect();
            #[cfg(test)]
            if let Some(demo) = &engine.0.demo {
                views.extend(demo.transactions.iter().cloned());
            }
            views.extend(cassis.iter().map(|t| {
                let icon = t.cop_session.as_ref().and_then(|s| engine.session_icon(s));
                cassis_view(t, notes.get(&t.payment_hash.0).cloned(), icon)
            }));
            views.sort_by_key(|v| std::cmp::Reverse(v.at));
            Ok(views)
        })
        .await
    }

    /// The transaction `id` of a list, with all there is to know of it.
    pub async fn transaction(&self, id: &str) -> Result<TxDetail, String> {
        let (engine, id) = (self.clone(), id.to_owned());
        self.run(async move {
            if let Some(txid) = id.strip_prefix(CHAIN) {
                let tx = engine
                    .0
                    .wallet
                    .transaction(txid)
                    .ok_or("this transaction is gone")?;
                let view = engine.chain_view(&tx);
                return Ok(TxDetail {
                    txid: Some(txid.to_owned()),
                    height: tx.height,
                    address: (!view.kind.incoming())
                        .then(|| engine.paid_address(&tx))
                        .flatten(),
                    explorer: Some(engine.explorer(txid)),
                    view,
                    direction: None,
                    peer: None,
                    error: None,
                    route: Vec::new(),
                    hop_fees_msat: Vec::new(),
                    failed_hop: None,
                    expires_at: None,
                    cop_session: None,
                    pending_htlcs: Vec::new(),
                    chain: Vec::new(),
                });
            }

            let t = engine
                .0
                .db
                .cassis_txes()
                .get(CassisTxHash(id.clone()))
                .map_err(|e| e.to_string())?
                .ok_or("this payment is gone")?;
            let cop_session = match &t.cop_session {
                Some(session) => engine
                    .0
                    .db
                    .cop_sessions()
                    .get(session.clone())
                    .map_err(|e| e.to_string())?,
                None => None,
            };
            let pending_htlcs = match t.direction {
                CassisDirection::Sent => engine.locked_htlcs(|hash| hash == id).await?,
                CassisDirection::Received => Vec::new(),
            };
            let mut rows = engine
                .0
                .db
                .htlc_txes()
                .by_payment_hash(id.clone())
                .map_err(|e| e.to_string())?;
            rows.sort_by_key(|r| r.at);
            let mut chain = Vec::new();
            for row in rows {
                let tx = engine.0.wallet.transaction(&row.txid.0);
                chain.push(ChainStep {
                    step: step_label(row.step),
                    net_sat: tx.as_ref().map_or(0, |tx| engine.0.wallet.net_sat(tx)),
                    confirmed: tx.as_ref().is_some_and(|tx| tx.height.is_some()),
                    txid: row.txid.0,
                });
            }
            Ok(TxDetail {
                direction: Some(t.direction),
                view: cassis_view(
                    &t,
                    engine.payer_note(&id),
                    t.cop_session.as_ref().and_then(|s| engine.session_icon(s)),
                ),
                txid: None,
                height: None,
                address: None,
                explorer: None,
                peer: t.peer,
                hop_fees_msat: hop_fees_msat(
                    &t.route,
                    t.invoice
                        .as_ref()
                        .map_or(t.amount_sat * 1000, |i| i.0.body.amount_msat),
                ),
                error: t.error.or(t.hop_error),
                route: t.route,
                failed_hop: t.failed_hop,
                expires_at: Some(t.expires_at),
                cop_session,
                pending_htlcs,
                chain,
            })
        })
        .await
    }

    /// The note the payer left with the payment for `payment_hash`.
    fn payer_note(&self, payment_hash: &str) -> Option<String> {
        self.0
            .db
            .payment_extras()
            .get(PaymentExtraHash(payment_hash.to_owned()))
            .ok()??
            .note
    }

    /// Where to see the chain transaction `txid`.
    pub fn explorer_url(&self, txid: &str) -> String {
        self.explorer(txid)
    }

    /// Where to see the output `outpoint` (`txid:vout`) of a chain transaction, on liquid.network.
    pub fn explorer_output_url(&self, outpoint: &str) -> String {
        let (txid, vout) = outpoint.split_once(':').unwrap_or((outpoint, "0"));
        let network = if self.chain().is_mainnet() {
            ""
        } else {
            "/testnet"
        };
        format!("https://liquid.network{network}/tx/{txid}#vout={vout}")
    }
}
