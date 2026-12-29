//! Paying and receiving Cassis invoices, on Liquid.
//!
//! The Liquid wallet is the node's funder and receiver (see [`super::liquid`]): it locks the HTLCs
//! of payments from its coins and claims the ones it is paid into itself. An invoice on another
//! network is paid over a route from Liquid.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use cassis_core::{
    Invoice, InvoiceReceiver, NetworkId,
    routing::{HopId, RouteAnnouncement},
    sats_for_msat,
};
use cassis_node::node::{PayRoute, RouteFinder};
use freya_cop::CopUri;
use iroh::PublicKey;
use serde_json::Value;

use super::{
    Engine, Inner, invoice,
    store::{
        CassisDirection, CassisStatus, CassisTx, CassisTxHash, CopSessionId, HtlcStep, RouteHop,
        Setting, SettingKey, StoredInvoice, unix_now,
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
    /// Whether it is paid straight on Liquid, rather than over a route.
    pub direct: bool,
    /// Whether it is payable on other networks too, over a route.
    pub routed: bool,
    pub balance_sat: u64,
    /// Whether the balance covers the invoice with room for fees.
    pub enough: bool,
}

impl PaymentOffer {
    /// Refuse an invoice that pays another payee than the one the link at `uri` names, as a gateway
    /// could send its own (section 5.5.4 of Cassis's `SPEC.md`).
    pub fn check_payee(&self, uri: &CopUri) -> Result<(), String> {
        check_payee(uri, self.invoice.receiver.payee())
    }

    pub fn payment_hash(&self) -> String {
        self.invoice.body.payment_hash.to_string()
    }

    /// Everything the invoice says, field by field, as names and values.
    pub fn fields(&self) -> Vec<(String, String)> {
        let body = &self.invoice.body;
        let receiver = &self.invoice.receiver;
        let mut fields = vec![(
            "Kind".to_owned(),
            match receiver {
                InvoiceReceiver::Direct(_) => "Direct",
                InvoiceReceiver::Gateway(_) => "Gateway",
                InvoiceReceiver::Delegated(_) => "Delegated",
            }
            .to_owned(),
        )];
        fields.push(("Payee".into(), receiver.payee().to_string()));
        if let Some(gateway) = receiver.gateway() {
            fields.push(("Gateway".into(), gateway.to_string()));
        }
        if let InvoiceReceiver::Delegated(delegated) = receiver {
            for server in &delegated.payee_authorization.preimage_servers {
                fields.push(("Preimage server".into(), server.to_string()));
            }
        }
        fields.push(("Payment hash".into(), body.payment_hash.to_string()));
        fields.push(("Amount".into(), format!("{} msat", body.amount_msat)));
        fields.push((
            "Expires".into(),
            format!(
                "{} ({})",
                crate::fmt::relative_and_when(body.expires_at),
                body.expires_at
            ),
        ));
        if let Some(description) = &body.description {
            fields.push(("Description".into(), description.clone()));
        }
        for entry in &body.networks {
            let network = entry.target.network();
            fields.push((
                format!("Pay on {}", crate::fmt::network_name(&network.0)),
                format!(
                    "{} (min delta {}s)",
                    entry.target.target_string(),
                    self.invoice.incoming_delta_for(network)
                ),
            ));
        }
        if let Some(relay) = &body.iroh_relay {
            fields.push(("Relay".into(), relay.clone()));
        }
        if let Some(metadata) = &body.metadata {
            fields.push((
                format!("Metadata ({} bytes)", metadata.as_bytes().len()),
                lowercase_hex::encode(metadata.as_bytes()),
            ));
        }
        fields
    }

    /// The invoice as it was sent, indented.
    pub fn json(&self) -> String {
        serde_json::to_string_pretty(&self.invoice).unwrap_or_default()
    }
}

fn check_payee(uri: &CopUri, payee: &PublicKey) -> Result<(), String> {
    let named: Option<PublicKey> = uri.params.get("payee").and_then(|key| key.parse().ok());
    match named {
        Some(named) if named != *payee => {
            Err("This invoice pays someone else than the link says: it was refused.".into())
        }
        _ => Ok(()),
    }
}

impl PartialEq for PaymentOffer {
    fn eq(&self, other: &Self) -> bool {
        self.invoice.body.payment_hash == other.invoice.body.payment_hash
    }
}

/// The ways to pay an invoice, best first, as the payment screen goes through them: the direct
/// one when there is one, then routes over the other networks it accepts, around the hops
/// attempts to pay it failed at. Cheap to clone.
#[derive(Clone)]
pub struct Routes(Arc<tokio::sync::Mutex<RouteFinder>>);

impl PartialEq for Routes {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// A route an invoice can be paid over, as the payment screen lists them.
#[derive(Clone, Debug, PartialEq)]
pub struct RouteOption {
    route: PayRoute,
    /// Its hops: none when the invoice is paid directly.
    pub hops: Vec<RouteHop>,
    /// What it costs on top of the invoice, chain fees aside.
    pub fee_msat: u64,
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
        node: hop.node_pubkey.to_hex(),
        from: hop.from.0.clone(),
        to: hop.to.0.clone(),
        fee_base_msat: hop.conditional_incoming_fee_msat,
        fee_ppm: hop.conditional_relative_fee_ppm,
        name: None,
    }
}

/// The announced hops `hops` were made from, to route around.
fn hop_ids(hops: &[RouteHop]) -> HashSet<HopId> {
    hops.iter()
        .filter_map(|hop| {
            Some(HopId {
                node_pubkey: hop.router_key()?,
                from: NetworkId(hop.from.clone()),
                to: NetworkId(hop.to.clone()),
            })
        })
        .collect()
}

/// Notes the names the routers of a payment published, which can take a while to fetch, so the
/// payment does not wait for them.
fn name_routers(inner: Arc<Inner>, payment_hash: String, route: Vec<RouteAnnouncement>) {
    if route.is_empty() {
        return;
    }
    tokio::spawn(async move {
        let names = futures::future::join_all(route.iter().map(|hop| hop.name())).await;
        if names.iter().all(Option::is_none) {
            return;
        }
        let Ok(Some(mut row)) = inner.db.cassis_txes().get(CassisTxHash(payment_hash)) else {
            return;
        };
        for (hop, name) in row.route.iter_mut().zip(names) {
            hop.name = name;
        }
        let _ = inner.save_payment(&row);
    });
}

/// What paying `amount_msat` over `route` adds to it: what is locked, and what routers keep of
/// their upfront fees.
fn route_fee_msat(route: &PayRoute, amount_msat: u64) -> u64 {
    let upfront = route
        .hops
        .iter()
        .map(|h| h.upfront_always_outgoing_fee_msat);
    route.cost_msat().saturating_sub(amount_msat) + upfront.sum::<u64>()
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
            .unwrap_or_else(|| {
                let defaults = self.chain().default_relays();
                defaults.iter().map(|r| (*r).to_owned()).collect()
            })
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
            routed: networks.iter().any(|n| *n != self.chain().id.0),
            balance_sat,
            enough: balance_sat >= amount_sat + fee_room(amount_sat),
            invoice,
        })
    }

    /// The hops attempts to pay `offer` failed at.
    fn failed_hops(&self, offer: &PaymentOffer) -> HashSet<HopId> {
        self.0
            .db
            .cassis_txes()
            .get(CassisTxHash(offer.payment_hash()))
            .ok()
            .flatten()
            .map(|t| hop_ids(&t.failed_hops))
            .unwrap_or_default()
    }

    /// The ways to pay `offer`, over the routers announced on the wallet's relays.
    pub fn routes(&self, offer: &PaymentOffer) -> Routes {
        let mut finder = RouteFinder::new(
            offer.invoice.clone(),
            self.chain().id.clone(),
            self.relays(),
        );
        self.failed_hops(offer)
            .into_iter()
            .for_each(|hop| finder.skip_hop(hop));
        Routes(Arc::new(tokio::sync::Mutex::new(finder)))
    }

    /// `options` but the ones over a hop an attempt to pay `offer` failed at.
    pub fn around_failed_hops(
        &self,
        offer: &PaymentOffer,
        mut options: Vec<RouteOption>,
    ) -> Vec<RouteOption> {
        let failed = self.failed_hops(offer);
        options.retain(|option| {
            !option
                .route
                .hops
                .iter()
                .any(|hop| failed.contains(&hop.id()))
        });
        options
    }

    /// Up to `n` more of `routes`, to pay `offer` over. `Err` when there is none, saying why.
    pub async fn more_routes(
        &self,
        routes: &Routes,
        offer: &PaymentOffer,
        n: usize,
    ) -> Result<Vec<RouteOption>, String> {
        let (engine, routes, offer) = (self.clone(), routes.clone(), offer.clone());
        self.run(async move {
            // The names routers published, as earlier payments learned them.
            let names: HashMap<String, String> = engine
                .0
                .db
                .cassis_txes()
                .all()
                .map_err(|e| e.to_string())?
                .into_iter()
                .flat_map(|t| t.route)
                .filter_map(|hop| Some((hop.router_key()?.to_hex(), hop.name?)))
                .collect();
            let mut finder = routes.0.lock().await;
            let mut found = Vec::new();
            while found.len() < n {
                match finder.next().await {
                    Ok(route) => found.push(RouteOption {
                        hops: route
                            .hops
                            .iter()
                            .map(|hop| RouteHop {
                                name: names.get(&hop.node_pubkey.to_hex()).cloned(),
                                ..route_hop(hop)
                            })
                            .collect(),
                        fee_msat: route_fee_msat(&route, offer.invoice.body.amount_msat),
                        route,
                    }),
                    Err(error) if found.is_empty() => return Err(error),
                    Err(_) => break,
                }
            }
            Ok(found)
        })
        .await
    }

    /// Pay an offer over `route`, or the next of `routes`, noting `notes` in the history.
    pub async fn pay(
        &self,
        offer: &PaymentOffer,
        notes: PaymentNotes,
        routes: &Routes,
        route: Option<RouteOption>,
    ) -> Result<PaidInvoice, String> {
        let (engine, offer, routes) = (self.clone(), offer.clone(), routes.clone());
        self.run(async move {
            let network = engine.chain().id.clone();
            let hash = offer.payment_hash();
            let earlier = engine
                .0
                .db
                .cassis_txes()
                .get(CassisTxHash(hash.clone()))
                .map_err(|e| e.to_string())?;
            if earlier
                .as_ref()
                .is_some_and(|t| t.status == CassisStatus::Done)
            {
                return Err("This invoice is already paid.".into());
            }
            if engine.locked_for(&hash) {
                return Err(
                    "Coins were already locked to pay this invoice, so it cannot be paid again."
                        .into(),
                );
            }
            let failed_hops = earlier.map(|t| t.failed_hops).unwrap_or_default();
            let skip_hops = hop_ids(&failed_hops);
            let mut row = CassisTx {
                description: notes.memo.or_else(|| offer.description.clone()),
                invoice: Some(StoredInvoice(offer.invoice.clone())),
                peer: notes.peer,
                cop_session: notes.cop_session.map(CopSessionId),
                failed_hops,
                ..CassisTx::pending(
                    hash.clone(),
                    CassisDirection::Sent,
                    offer.amount_sat,
                    offer.expires_at,
                )
            };
            engine.0.save_payment(&row)?;

            // The route picked on the payment screen, unless it crosses a hop an earlier attempt
            // failed at, or else the next one, which goes around those hops.
            let route = match route.filter(|option| {
                !option
                    .route
                    .hops
                    .iter()
                    .any(|hop| skip_hops.contains(&hop.id()))
            }) {
                Some(option) => Ok(option.route),
                None => routes.0.lock().await.next().await,
            };
            // The HTLC is funded from the wallet's coins, see [`super::liquid`].
            let outcome = match route {
                Ok(route) => {
                    engine
                        .0
                        .node
                        .pay_with_route(&offer.invoice, &network, &engine.relays(), &route)
                        .await
                }
                Err(error) => Err(error),
            };
            let mut failed_hop = None;
            let outcome = match outcome {
                // A payment that could not start has no route; otherwise the report says how far
                // it got.
                Ok(report) => {
                    row.route = report.route.iter().map(route_hop).collect();
                    name_routers(engine.0.clone(), hash.clone(), report.route.clone());
                    report.outcome.map(|_| ()).map_err(|failure| {
                        if let Some(hop) = &failure.hop {
                            failed_hop = report.route.get(hop.index).map(|hop| hop.id());
                            row.failed_hop = u32::try_from(hop.index).ok();
                            row.hop_error = Some(hop.error.to_string());
                            row.failed_hops.extend(row.route.get(hop.index).cloned());
                        }
                        failure.message
                    })
                }
                Err(error) => Err(error),
            };
            if let Some(hop) = failed_hop {
                routes.0.lock().await.skip_hop(hop);
            }
            engine.changed();
            // The routers' names may have come in meanwhile.
            if let Ok(Some(now)) = engine.0.db.cassis_txes().get(CassisTxHash(hash.clone())) {
                for (hop, known) in row.route.iter_mut().zip(now.route) {
                    hop.name = hop.name.take().or(known.name);
                }
            }
            match outcome {
                Ok(()) => {
                    row.status = CassisStatus::Done;
                    // What left the wallet for it, less what the payee got: the chain fee of the
                    // lockup and what the routers took.
                    let spent = engine.spent_on(&hash).await;
                    row.fee_sat = spent.saturating_sub(offer.amount_sat);
                    engine.0.save_payment(&row)?;
                    Ok(PaidInvoice {
                        amount_sat: offer.amount_sat,
                        fee_sat: row.fee_sat,
                    })
                }
                Err(error) => {
                    // Once coins are locked the payee can still claim them whatever the report
                    // says, so the payment stays pending until it is claimed or refunded.
                    if !engine.locked_for(&hash) {
                        row.status = CassisStatus::Failed;
                    }
                    row.error = Some(error.clone());
                    engine.0.save_payment(&row)?;
                    Err(error)
                }
            }
        })
        .await
    }

    /// Whether coins were locked in an HTLC to pay `payment_hash`: the payee could still claim
    /// them, so it is not paid again.
    pub fn locked_for(&self, payment_hash: &str) -> bool {
        self.0
            .db
            .htlc_txes()
            .by_payment_hash(payment_hash.to_owned())
            .is_ok_and(|rows| rows.iter().any(|r| r.step == HtlcStep::Lockup))
    }

    /// Whether an HTLC locked to pay `payment_hash` was taken back.
    fn refunded(&self, payment_hash: &str) -> bool {
        self.0
            .db
            .htlc_txes()
            .by_payment_hash(payment_hash.to_owned())
            .is_ok_and(|rows| rows.iter().any(|r| r.step == HtlcStep::Refund))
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

    /// Make the invoice that answers an `invoicerequest` offering `amount_sat` in the COP session
    /// `cop_session`, and note it in the history as a payment to come. Returns it as the JSON to
    /// send back, and its payment hash.
    pub async fn invoice_for_offer(
        &self,
        amount_sat: u64,
        memo: Option<String>,
        expires_in: Option<u64>,
        peer: Option<String>,
        cop_session: Option<String>,
    ) -> Result<(Value, String), String> {
        let invoice = self
            .issue_invoice(amount_sat, memo.clone(), expires_in, peer.clone(), None)
            .await?;
        let payment_hash = invoice.body.payment_hash.to_string();
        self.0.save_payment(&CassisTx {
            description: memo,
            invoice: Some(StoredInvoice(invoice.clone())),
            peer,
            cop_session: cop_session.map(CopSessionId),
            ..CassisTx::pending(
                payment_hash.clone(),
                CassisDirection::Received,
                amount_sat,
                invoice.body.expires_at,
            )
        })?;
        let invoice = serde_json::to_value(&invoice).map_err(|e| e.to_string())?;
        Ok((invoice, payment_hash))
    }

    /// The payment for `payment_hash`, as the history has it.
    pub fn payment(&self, payment_hash: &str) -> Option<CassisTx> {
        self.0
            .db
            .cassis_txes()
            .get(CassisTxHash(payment_hash.to_owned()))
            .ok()?
    }

    /// Where the payment of the invoice for `payment_hash` is, once a payer has committed to it.
    pub fn payment_status(&self, payment_hash: &str) -> Option<CassisStatus> {
        Some(self.payment(payment_hash)?.status)
    }

    /// The latest invoice the wallet sent in the COP session `cop_session` that is neither paid
    /// nor expired yet.
    pub fn awaited_in(&self, cop_session: &str) -> Option<CassisTx> {
        let now = unix_now();
        self.0
            .db
            .cassis_txes()
            .all()
            .ok()?
            .into_iter()
            .filter(|t| {
                t.direction == CassisDirection::Received
                    && t.status == CassisStatus::Pending
                    && t.expires_at > now
                    && t.cop_session.as_ref().is_some_and(|s| s.0 == cop_session)
            })
            .max_by_key(|t| t.at)
    }

    /// Make an invoice for `amount_sat`, payable on Liquid. Nothing of it is kept: the metadata
    /// brings it back with the payment, see [`invoice`].
    pub(super) async fn issue_invoice(
        &self,
        amount_sat: u64,
        memo: Option<String>,
        expires_in: Option<u64>,
        peer: Option<String>,
        note: Option<String>,
    ) -> Result<Invoice, String> {
        let min = self.min_receive_sats();
        if amount_sat < min {
            return Err(format!("The amount must be at least {min} sats."));
        }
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
                    note,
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
        for mut row in rows.into_iter().filter(|r| r.status != CassisStatus::Done) {
            let done = hash_bytes(&row.payment_hash.0).is_some_and(|hash| {
                self.0
                    .node
                    .db()
                    .transactions()
                    .get(cassis_node::db::TransactionHash(hash))
                    .ok()
                    .flatten()
                    .is_some()
            });
            // A payment marked failed may still have been claimed: the node has the last word.
            if done {
                row.status = CassisStatus::Done;
                row.error = None;
            } else if row.status != CassisStatus::Pending {
                continue;
            } else if row.direction == CassisDirection::Sent && self.locked_for(&row.payment_hash.0)
            {
                // Locked coins can be claimed until they are refunded, invoice expired or not.
                if !self.refunded(&row.payment_hash.0) {
                    continue;
                }
                row.status = CassisStatus::Failed;
            } else if row.expires_at + 3600 < now {
                row.status = CassisStatus::Failed;
                row.error = Some("expired".into());
            } else {
                continue;
            }
            changed |= self.0.save_payment(&row).is_ok();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_invoices_of_another_payee_than_the_links() {
        let key = |byte: u8| cassis_core::offline::endpoint_public_key(&[byte; 32]);
        let link = |params: &str| CopUri::parse(&format!("cop://{}{params}", key(1))).unwrap();
        let gateway = link(&format!("#payee={}&amount_msat=21000", key(2)));
        assert!(check_payee(&gateway, &key(2)).is_ok());
        assert!(check_payee(&gateway, &key(1)).is_err());
        assert!(check_payee(&link(""), &key(1)).is_ok());
        assert!(check_payee(&link("#payee=table+4"), &key(1)).is_ok());
    }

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
