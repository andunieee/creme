//! `<data>/creme.redb`: what the wallet keeps besides LWK's own store, in orangedb.
//!
//! LWK keeps the chain: the wallet's transactions and coins. This keeps what the chain does not
//! say: the Cassis payments, which chain transactions each one made, the COP sessions that were
//! opened and the settings.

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
            peer: None,
            status: CassisStatus::Pending,
            error: None,
            route: Vec::new(),
            failed_hop: None,
            hop_error: None,
            cop_session: None,
            at: unix_now(),
            expires_at,
        }
    }
}
