//! `<data>/creme.redb`: what the wallet keeps besides LWK's own store, in orangedb.
//!
//! LWK keeps the chain: the wallet's transactions and coins. This keeps what the chain does not
//! say: the Cassis payments, which chain transactions each one made, the COP sessions that were
//! opened, the servers they were with, what payers left with their payments and the settings.

pub use schema::*;

#[orangedb::schema]
pub mod schema {
    /// Which way a Cassis payment moved money.
    #[embed]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CassisDirection {
        Sent,
        Received,
    }

    #[embed]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CassisStatus {
        /// Waiting for the payee to claim it, or for the payer to pay.
        Pending,
        Done,
        Failed,
    }

    /// A hop of the route a payment took.
    #[embed]
    #[derive(Clone, Debug, PartialEq)]
    pub struct RouteHop {
        /// The router's node key.
        pub node: String,
        pub from: String,
        pub to: String,
        pub fee_base_msat: u64,
        pub fee_ppm: u64,
        /// The name the router published, once it is known.
        pub name: Option<String>,
    }

    /// A Cassis payment, as the wallet shows it.
    #[entity]
    #[derive(Clone, Debug, PartialEq)]
    pub struct CassisTx {
        /// Hex payment hash.
        #[id(String)]
        pub payment_hash: CassisTxHash,
        pub direction: CassisDirection,
        pub amount_sat: u64,
        pub fee_sat: u64,
        pub description: Option<String>,
        /// The invoice the payment is for, as it was received or issued. The invoices of payments
        /// the wallet learned of when the payer committed are not kept.
        #[fingerprint = "cassis-invoice-json/1"]
        #[serde(with = "super::stored_invoice")]
        pub invoice: Option<super::StoredInvoice>,
        /// The merchant or server it was paid to or received from, as it called itself.
        pub peer: Option<String>,
        pub status: CassisStatus,
        pub error: Option<String>,
        /// The route a payment was sent over: empty when it was direct, or never got one.
        pub route: Vec<RouteHop>,
        /// The position in `route` of the hop a failed payment stopped at, when a hop is to blame.
        pub failed_hop: Option<u32>,
        /// What the failed hop did.
        pub hop_error: Option<String>,
        /// The hops attempts to pay it failed at, which the next attempt routes around.
        pub failed_hops: Vec<RouteHop>,
        /// The COP session the payment was made in, if it was made in one.
        #[references(CopSession, on_delete = set_null)]
        pub cop_session: Option<CopSessionId>,
        #[index]
        pub at: u64,
        /// When an unpaid invoice we issued stops being payable.
        pub expires_at: u64,
    }

    /// What a chain transaction did for a Cassis payment.
    #[embed]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum HtlcStep {
        /// Locked the wallet's coins into an HTLC.
        Lockup,
        /// Claimed an HTLC paid to the wallet.
        Claim,
        /// Took back an HTLC that expired unclaimed.
        Refund,
    }

    /// A chain transaction made for a Cassis payment: the activity list shows it inside the
    /// payment rather than on its own.
    #[entity]
    #[derive(Clone, Debug, PartialEq)]
    pub struct HtlcTx {
        /// Hex txid.
        #[id(String)]
        pub txid: HtlcTxId,
        #[index]
        pub payment_hash: String,
        pub step: HtlcStep,
        pub at: u64,
    }

    /// A COP session that was opened, kept so it can be reopened with the same session id.
    #[entity]
    #[derive(Clone, Debug, PartialEq)]
    pub struct CopSession {
        /// The session id sent to the COP server, which names the session there.
        #[id(String)]
        pub id: CopSessionId,
        /// The `cop://` URI it was opened with.
        pub uri: String,
        pub name: Option<String>,
        #[index]
        pub last_opened: u64,
    }

    /// A COP server as it described itself, kept for the services on the home screen.
    #[entity]
    #[derive(Clone, Debug, PartialEq)]
    pub struct CopServer {
        /// The `cop://` URI its flows are opened with.
        #[id(String)]
        pub uri: CopServerUri,
        pub name: Option<String>,
        /// Where its icon is, and the image fetched from there.
        pub icon_url: Option<String>,
        pub icon: Option<Vec<u8>>,
        /// Whether its URI starts one flow only: an order, not a service.
        pub single_use: bool,
        /// Whether it is pinned to the home screen.
        pub pinned: bool,
    }

    /// What a Cassis payment brought besides its invoice, apart from the payment so the payments
    /// keep their layout.
    #[entity]
    #[derive(Clone, Debug, PartialEq)]
    pub struct PaymentExtra {
        /// Hex payment hash, as [`CassisTx::payment_hash`].
        #[id(String)]
        pub payment_hash: PaymentExtraHash,
        /// The note the payer left on the payment portal's page.
        pub note: Option<String>,
    }

    /// A setting, as JSON.
    #[entity]
    #[derive(Clone, Debug, PartialEq)]
    pub struct Setting {
        #[id(String)]
        pub key: SettingKey,
        pub data: Vec<u8>,
    }
}

use std::sync::Arc;

use cassis_core::{Invoice, XOnlyPubKey, routing};

/// An invoice as the history keeps it. Invoices never change for a payment, so their hash is
/// enough to compare them by.
#[derive(Clone, Debug)]
pub struct StoredInvoice(pub Invoice);

impl PartialEq for StoredInvoice {
    fn eq(&self, other: &Self) -> bool {
        self.0.body.payment_hash == other.0.body.payment_hash
    }
}

/// Rows are written with postcard, which keeps fields by position, while an invoice's serde
/// skips absent fields and reads them back by name: it is kept as its JSON, the format Cassis
/// keeps stable.
mod stored_invoice {
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    use super::StoredInvoice;

    pub fn serialize<S: Serializer>(
        invoice: &Option<StoredInvoice>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let json = invoice
            .as_ref()
            .map(|invoice| serde_json::to_string(&invoice.0))
            .transpose()
            .map_err(serde::ser::Error::custom)?;
        json.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<StoredInvoice>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|json| serde_json::from_str(&json).map(StoredInvoice))
            .transpose()
            .map_err(D::Error::custom)
    }
}

impl RouteHop {
    /// The router's key. Its `Display` form is `<pk=hex>`, as earlier versions kept it.
    pub fn router_key(&self) -> Option<XOnlyPubKey> {
        let hex = self.node.trim_start_matches("<pk=").trim_end_matches('>');
        hex.parse().ok()
    }

    /// The name the router published, or else the one made up from its key.
    pub fn router_name(&self) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| match self.router_key() {
                Some(key) => routing::autoname(&key),
                None => crate::fmt::short(&self.node),
            })
    }
}

/// What each hop of `route` charged to carry `amount_msat` to the payee. A hop is paid on what it
/// forwards, so this works back from the payee.
pub fn hop_fees_msat(route: &[RouteHop], amount_msat: u64) -> Vec<u64> {
    let mut forwarded = amount_msat;
    let mut fees = vec![0; route.len()];
    for (fee, hop) in fees.iter_mut().zip(route).rev() {
        *fee = routing::fee_msat(hop.fee_base_msat, hop.fee_ppm, forwarded);
        forwarded = forwarded.saturating_add(*fee);
    }
    fees
}

/// Open (or create) the database file.
pub fn open(path: &std::path::Path) -> Result<Arc<Db>, String> {
    Db::open(path)
        .map(Arc::new)
        .map_err(|e| format!("open {}: {e}", path.display()))
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl CassisTx {
    /// A payment that has not happened yet.
    pub fn pending(
        payment_hash: String,
        direction: CassisDirection,
        amount_sat: u64,
        expires_at: u64,
    ) -> Self {
        Self {
            payment_hash: CassisTxHash(payment_hash),
            direction,
            amount_sat,
            fee_sat: 0,
            description: None,
            invoice: None,
            peer: None,
            status: CassisStatus::Pending,
            error: None,
            route: Vec::new(),
            failed_hop: None,
            hop_error: None,
            failed_hops: Vec::new(),
            cop_session: None,
            at: unix_now(),
            expires_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hop(fee_base_msat: u64, fee_ppm: u64) -> RouteHop {
        RouteHop {
            node: "not a key".into(),
            from: "liquid".into(),
            to: "cashu::mint".into(),
            fee_base_msat,
            fee_ppm,
            name: None,
        }
    }

    #[test]
    fn keeps_a_payments_invoice() {
        let payee = iroh::SecretKey::from_bytes(&[1; 32]).public();
        let invoice: Invoice = serde_json::from_value(serde_json::json!({
            "payment_hash": "ab".repeat(32),
            "amount_msat": 21_500,
            "expires_at": 1_900_000_000u64,
            "networks": [],
            "description": "Two coffees",
            "payee": payee.to_string(),
        }))
        .unwrap();
        let db = Db::in_memory().unwrap();
        let mut row = CassisTx::pending("ab".repeat(32), CassisDirection::Sent, 21, 1_900_000_000);
        row.invoice = Some(StoredInvoice(invoice));
        db.cassis_txes().upsert(&row).unwrap();
        db.cassis_txes()
            .upsert(&CassisTx::pending(
                "cd".repeat(32),
                CassisDirection::Received,
                5,
                1_900_000_000,
            ))
            .unwrap();

        let kept = db
            .cassis_txes()
            .get(row.payment_hash.clone())
            .unwrap()
            .unwrap();
        let invoice = &kept.invoice.as_ref().unwrap().0;
        assert_eq!(invoice.body.amount_msat, 21_500);
        assert_eq!(invoice.body.description.as_deref(), Some("Two coffees"));
        assert_eq!(invoice.receiver.payee(), &payee);
        assert_eq!(kept, row);
        let none = db
            .cassis_txes()
            .get(CassisTxHash("cd".repeat(32)))
            .unwrap()
            .unwrap();
        assert!(none.invoice.is_none());
    }

    #[test]
    fn hops_are_paid_on_what_they_forward() {
        // The last hop forwards 1,000,000 msat for 1,000 + 1,000; the first forwards 1,002,000
        // for 500 + 2,004.
        let route = [hop(500, 2_000), hop(1_000, 1_000)];
        assert_eq!(hop_fees_msat(&route, 1_000_000), vec![2_504, 2_000]);
        assert!(hop_fees_msat(&[], 1_000_000).is_empty());
    }

    #[test]
    fn names_a_router_by_its_key_until_it_names_itself() {
        let mut named = hop(0, 0);
        assert_eq!(named.router_name(), "not a key");
        named.name = Some("Coffee Router".into());
        assert_eq!(named.router_name(), "Coffee Router");
        // The generator's x coordinate, a valid key.
        let g = "79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798";
        let key: XOnlyPubKey = g.parse().unwrap();
        let mut old = RouteHop {
            node: format!("<pk={g}>"),
            ..hop(0, 0)
        };
        assert_eq!(old.router_key(), Some(key));
        old.node = g.into();
        assert_eq!(old.router_key(), Some(key));
        assert_eq!(old.router_name(), routing::autoname(&key));
    }
}
