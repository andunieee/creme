//! Paying and receiving Cassis invoices, on Liquid.
//!
//! The Liquid wallet is the node's funder and receiver (see [`super::liquid`]): it locks the HTLCs
//! of payments from its coins and claims the ones it is paid into itself. An invoice on another
//! network is paid over a route from Liquid.

use std::collections::HashSet;

use cassis_core::{Invoice, routing::RouteAnnouncement, sats_for_msat};
use serde_json::Value;

use super::{
    Engine, invoice,
    store::{
        CassisDirection, CassisStatus, CassisTx, CassisTxHash, CopSessionId, HtlcStep, RouteHop,
        Setting, SettingKey, unix_now,
    },
};

/// What paying an invoice would do, for the wallet's payment screen. Everything here comes from
/// the invoice itself, never from the page it was sent with.
#[derive(Clone, Debug)]
pub struct PaymentOffer {
    pub(crate) invoice: Invoice,
    pub amount_sat: u64,
    /// The payee's key.
    pub payee: String,
    pub description: Option<String>,
    pub expires_at: u64,
    /// The networks the payee takes it on.
    pub networks: Vec<String>,
    /// Whether it is paid straight on Liquid, rather than over a route.
    pub direct: bool,
    pub balance_sat: u64,
    /// Whether the balance covers the invoice with room for fees.
    pub enough: bool,
}

impl PartialEq for PaymentOffer {
    fn eq(&self, other: &Self) -> bool {
        self.invoice.body.payment_hash == other.invoice.body.payment_hash
    }
}

/// What the history keeps of a payment besides the invoice.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaymentNotes {
    /// Who it is paid to, as the server called itself.
    pub peer: Option<String>,
    /// Shown in place of the invoice's description.
    pub memo: Option<String>,
    /// The COP session it is paid in.
    pub cop_session: Option<String>,
}

/// An invoice that was paid.
#[derive(Clone, Debug, PartialEq)]
pub struct PaidInvoice {
    pub amount_sat: u64,
    pub fee_sat: u64,
}

/// The nostr relays routes are read from, until the user picks their own.
pub const DEFAULT_RELAYS: &[&str] = &[
    "wss://nos.lol",
    "wss://relay.ditto.pub",
    "wss://relay.primal.net",
    "wss://nostr.wine",
];

const RELAYS_KEY: &str = "relays";

/// A relay as typed, as a `wss://` URL. A bare host gets `wss://`; any scheme but `ws` and `wss`
/// is not a relay.
pub fn normalize_relay(relay: &str) -> Option<String> {
    let relay = relay.trim();
    if relay.contains(char::is_whitespace) {
        return None;
    }
    let (scheme, host) = relay.split_once("://").unwrap_or(("wss", relay));
    let host = host.trim_end_matches('/');
    if host.is_empty() || !matches!(scheme, "wss" | "ws") {
        return None;
    }
    Some(format!("{scheme}://{host}"))
}

fn route_hop(hop: &RouteAnnouncement) -> RouteHop {
    RouteHop {
        node: hop.node_pubkey.to_string(),
        from: hop.from.0.clone(),
        to: hop.to.0.clone(),
        fee_base_msat: hop.fee_base_msat,
        fee_ppm: hop.fee_ppm,
    }
}

fn hash_bytes(hex: &str) -> Option<[u8; 32]> {
    lowercase_hex::decode(hex).ok()?.try_into().ok()
}

/// The most fees can add to paying `amount_sat`: the lockup's chain fee, and a percent for
/// routers.
fn fee_room(amount_sat: u64) -> u64 {
    amount_sat.div_ceil(100) + 50
}

impl Engine {
    /// The nostr relays Cassis routes are read from.
    pub fn relays(&self) -> Vec<String> {
        self.0
            .db
            .settings()
            .get(SettingKey(RELAYS_KEY.to_owned()))
            .ok()
            .flatten()
            .and_then(|setting| serde_json::from_slice(&setting.data).ok())
            .unwrap_or_else(|| DEFAULT_RELAYS.iter().map(|r| (*r).to_owned()).collect())
    }

    /// Keep the relays to read Cassis routes from. At least one is needed.
    pub fn set_relays(&self, mut relays: Vec<String>) -> Result<(), String> {
        let mut seen = HashSet::new();
        relays.retain(|relay| seen.insert(relay.clone()));
        if relays.is_empty() {
            return Err("Add at least one relay.".into());
        }
        let data = serde_json::to_vec(&relays).map_err(|e| e.to_string())?;
        self.0
            .db
            .settings()
            .upsert(&Setting {
                key: SettingKey(RELAYS_KEY.to_owned()),
                data,
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Read an invoice a server sent and work out how it could be paid.
    pub async fn offer(&self, invoice: Value) -> Result<PaymentOffer, String> {
        let invoice: Invoice =
            serde_json::from_value(invoice).map_err(|e| format!("not a Cassis invoice: {e}"))?;
        invoice.verify()?;
        let amount_sat = sats_for_msat(invoice.body.amount_msat);
        let networks: Vec<String> = invoice
            .body
            .networks
            .iter()
            .map(|n| n.target.network().0.clone())
            .collect();
        let balance_sat = self.balance().await?;
        Ok(PaymentOffer {
            amount_sat,
            payee: invoice.receiver.payee().to_string(),
            description: invoice.body.description.clone(),
            expires_at: invoice.body.expires_at,
            direct: networks.contains(&self.chain().id.0),
            networks,
            balance_sat,
            enough: balance_sat >= amount_sat + fee_room(amount_sat),
            invoice,
        })
    }

    /// Pay an offer, noting `notes` in the history.
    pub async fn pay(
        &self,
        offer: &PaymentOffer,
        notes: PaymentNotes,
    ) -> Result<PaidInvoice, String> {
        let (engine, offer) = (self.clone(), offer.clone());
        self.run(async move {
            let network = engine.chain().id.clone();
            let hash = offer.invoice.body.payment_hash.to_string();
            let mut row = CassisTx {
                description: notes.memo.or_else(|| offer.description.clone()),
                peer: notes.peer,
                cop_session: notes.cop_session.map(CopSessionId),
                ..CassisTx::pending(
                    hash.clone(),
                    CassisDirection::Sent,
                    offer.amount_sat,
                    offer.expires_at,
                )
            };
            engine
                .0
                .db
                .cassis_txes()
                .upsert(&row)
                .map_err(|e| e.to_string())?;

            // The HTLC is funded from the wallet's coins, see [`super::liquid`].
            let outcome = match engine
                .0
                .node
                .pay(&offer.invoice, &network, &engine.relays(), &HashSet::new())
                .await
            {
                // A payment that could not start has no route; otherwise the report says how far
                // it got.
                Ok(report) => {
                    row.route = report.route.iter().map(route_hop).collect();
                    report.outcome.map(|_| ()).map_err(|failure| {
                        if let Some(hop) = &failure.hop {
                            row.failed_hop = u32::try_from(hop.index).ok();
                            row.hop_error = Some(hop.error.to_string());
                        }
                        failure.message
                    })
                }
                Err(error) => Err(error),
            };
            engine.changed();
            match outcome {
                Ok(()) => {
                    row.status = CassisStatus::Done;
                    // What left the wallet for it, less what the payee got: the chain fee of the
                    // lockup and what the routers took.
                    let spent = engine.spent_on(&hash).await;
                    row.fee_sat = spent.saturating_sub(offer.amount_sat);
                    engine
                        .0
                        .db
                        .cassis_txes()
                        .upsert(&row)
                        .map_err(|e| e.to_string())?;
                    Ok(PaidInvoice {
                        amount_sat: offer.amount_sat,
                        fee_sat: row.fee_sat,
                    })
                }
                Err(error) => {
                    row.status = CassisStatus::Failed;
                    row.error = Some(error.clone());
                    engine
                        .0
                        .db
                        .cassis_txes()
                        .upsert(&row)
                        .map_err(|e| e.to_string())?;
                    Err(error)
                }
            }
        })
        .await
    }

    /// The sats the lockups of the payment `payment_hash` took out of the wallet, fees included.
    async fn spent_on(&self, payment_hash: &str) -> u64 {
        let Ok(rows) = self
            .0
            .db
            .htlc_txes()
            .by_payment_hash(payment_hash.to_owned())
        else {
            return 0;
        };
        let mut spent = 0;
        for row in rows.iter().filter(|r| r.step == HtlcStep::Lockup) {
            if let Some(tx) = self.0.wallet.transaction(&row.txid.0) {
                spent += self.0.wallet.net_sat(&tx).min(0).unsigned_abs();
            }
        }
        spent
    }

    /// Whether the wallet can take money on one of the `networks` a server offered to pay from.
    pub fn can_receive_on(&self, networks: &[String]) -> bool {
        networks.contains(&self.chain().id.0)
    }

    /// Make the invoice that answers an `invoicerequest` offering `amount_sat`. Returns it as the
    /// JSON to send back.
    pub async fn invoice_for_offer(
        &self,
        amount_sat: u64,
        memo: Option<String>,
        expires_in: Option<u64>,
        peer: Option<String>,
    ) -> Result<Value, String> {
        let invoice = self
            .issue_invoice(amount_sat, memo, expires_in, peer)
            .await?;
        serde_json::to_value(&invoice).map_err(|e| e.to_string())
    }

    /// Where the payment of the invoice for `payment_hash` is, once a payer has committed to it.
    pub fn payment_status(&self, payment_hash: &str) -> Option<CassisStatus> {
        let row = self
            .0
            .db
            .cassis_txes()
            .get(CassisTxHash(payment_hash.to_owned()))
            .ok()??;
        Some(row.status)
    }

    /// Make an invoice for `amount_sat`, payable on Liquid. Nothing of it is kept: the metadata
    /// brings it back with the payment, see [`invoice`].
    pub(super) async fn issue_invoice(
        &self,
        amount_sat: u64,
        memo: Option<String>,
        expires_in: Option<u64>,
        peer: Option<String>,
    ) -> Result<Invoice, String> {
        let engine = self.clone();
        self.run(async move {
            let expires_at = unix_now() + expires_in.unwrap_or(15 * 60).clamp(60, 24 * 3600);
            let (metadata, preimage) = invoice::issue(
                &invoice::invoice_secret(&engine.0.seed),
                invoice::Terms {
                    amount_msat: amount_sat * 1000,
                    expires_at,
                    memo: memo.clone(),
                    peer,
                },
            )?;
            engine
                .0
                .node
                .build_invoice(
                    &[engine.chain().id.clone()],
                    preimage.sha256(),
                    amount_sat * 1000,
                    expires_at,
                    memo,
                    Some(metadata),
                )
                .await
        })
        .await
    }

    /// Settle the records of Cassis payments with what the node knows of them. Returns whether
    /// one changed.
    pub(crate) async fn reconcile_cassis(&self) -> bool {
        let now = unix_now();
        let Ok(rows) = self.0.db.cassis_txes().all() else {
            return false;
        };
        let mut changed = false;
        for mut row in rows
            .into_iter()
            .filter(|r| r.status == CassisStatus::Pending)
        {
            let done = hash_bytes(&row.payment_hash.0).is_some_and(|hash| {
                self.0
                    .node
                    .db()
                    .transactions()
                    .get(cassis_wallet::db::TransactionHash(hash))
                    .ok()
                    .flatten()
                    .is_some()
            });
            if done {
                row.status = CassisStatus::Done;
            } else if row.expires_at + 3600 < now {
                row.status = CassisStatus::Failed;
                row.error = Some("expired".into());
            } else {
                continue;
            }
            changed |= self.0.db.cassis_txes().upsert(&row).is_ok();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_relays() {
        assert_eq!(normalize_relay("nos.lol").as_deref(), Some("wss://nos.lol"));
        assert_eq!(
            normalize_relay("  wss://relay.primal.net/ ").as_deref(),
            Some("wss://relay.primal.net")
        );
        assert_eq!(
            normalize_relay("ws://localhost:7777").as_deref(),
            Some("ws://localhost:7777")
        );
        assert_eq!(normalize_relay("https://relay.example.com"), None);
        assert_eq!(normalize_relay("wss://"), None);
        assert_eq!(normalize_relay(""), None);
        assert_eq!(normalize_relay("nos .lol"), None);
    }

    #[test]
    fn decodes_payment_hashes() {
        let hash = [0xab; 32];
        assert_eq!(hash_bytes(&lowercase_hex::encode(hash)), Some(hash));
        assert_eq!(hash_bytes("abab"), None);
        assert_eq!(hash_bytes("not hex"), None);
    }
}
