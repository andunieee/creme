//! Everything the wallet does, without a UI: the Liquid wallet, the Cassis node that pays and
//! receives invoices with it, and the database under both.
//!
//! The UI calls [`Engine`] methods from its own executor; the work runs on the engine's tokio
//! runtime (LWK's esplora client, iroh and reqwest need one) through [`Engine::run`].

mod cassis;
mod coins;
mod gateway;
mod invoice;
mod liquid;
mod offline;
mod portal;
mod prefs;
mod price;
mod services;
pub mod store;
mod transactions;
mod upgrade;
mod uri;

use std::{
    collections::HashMap,
    future::Future,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use cassis_node::{Node, NodeConfig};
use cassis_wallet::Home;
use liquid::LiquidWallet;
use store::Db;

pub use cassis::{PaidInvoice, PaymentNotes, PaymentOffer, RouteOption, Routes, normalize_relay};
pub use coins::{CoinView, LockedHtlcView, WalletCoins};
pub use gateway::{Asked, GatewayAccount, Providers, link as gateway_link};
pub use liquid::{Chain, SendAmount, SendPreview};
pub use portal::{Amount, Identity, LinkTerms};
pub use price::Currency;
pub use services::ServiceView;
pub use transactions::{TxDetail, TxKind, TxStatus, TxView};
pub use uri::PaymentRequest;

/// A handle to the wallet. Cheap to clone.
#[derive(Clone)]
pub struct Engine(Arc<Inner>);

struct Inner {
    /// Not dropped in place: a runtime cannot be dropped from inside an async context.
    runtime: std::mem::ManuallyDrop<tokio::runtime::Runtime>,
    dir: PathBuf,
    db: Arc<Db>,
    seed: [u8; 64],
    home: Mutex<Home>,
    node: Node,
    wallet: Arc<LiquidWallet>,
    /// The endpoint of the payment portal, once bound, see [`portal`].
    portal: tokio::sync::OnceCell<iroh::Endpoint>,
    /// The flows the portal remembers, by their session, see [`portal`].
    portal_sessions: Mutex<HashMap<String, portal::Session>>,
    offline: offline::Offline,
    /// The last error syncing with the chain, until a sync works.
    sync_error: Mutex<Option<String>>,
    /// Told when the wallet changed on its own, see [`Engine::changes`].
    changes: (async_channel::Sender<()>, async_channel::Receiver<()>),
    /// Told of each change to the Cassis payments, see [`Engine::watch_payments`].
    payments: tokio::sync::watch::Sender<()>,
    /// What the chain shows in place of the wallet's, see [`Engine::demo`].
    #[cfg(test)]
    demo: Option<DemoChain>,
}

/// The coins and chain transactions a demo wallet shows, for screenshots: its LWK wallet never
/// syncs.
#[cfg(test)]
pub struct DemoChain {
    pub coins: WalletCoins,
    pub transactions: Vec<TxView>,
}

impl Inner {
    fn portal_sessions(&self) -> MutexGuard<'_, HashMap<String, portal::Session>> {
        self.portal_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    fn sync_error(&self) -> MutexGuard<'_, Option<String>> {
        self.sync_error.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Keep a Cassis payment, and tell those watching the payments.
    fn save_payment(&self, row: &store::CassisTx) -> Result<(), String> {
        self.db
            .cassis_txes()
            .upsert(row)
            .map_err(|e| e.to_string())?;
        self.payments.send_replace(());
        Ok(())
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // SAFETY: taken once, here, and the field is never used again.
        unsafe { std::mem::ManuallyDrop::take(&mut self.runtime) }.shutdown_background();
    }
}

impl PartialEq for Engine {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Engine {
    /// Open the wallet of `chain` in `dir`, creating it (with a new recovery phrase) on first use.
    pub fn start(dir: &Path, chain: Chain) -> Result<Self, String> {
        let engine = Self::open(
            dir,
            chain,
            #[cfg(test)]
            None,
        )?;
        engine.0.runtime.spawn(engine.clone().open_portal());
        engine.0.runtime.spawn(engine.clone().offline_upkeep());
        engine.spawn_upkeep();
        Ok(engine)
    }

    /// A wallet in `dir` that never syncs nor serves its portal, whose chain is `demo`: the
    /// Cassis side is real, in its database.
    #[cfg(test)]
    pub fn demo(dir: &Path, chain: Chain, demo: DemoChain) -> Result<Self, String> {
        Self::open(dir, chain, Some(demo))
    }

    fn open(
        dir: &Path,
        chain: Chain,
        #[cfg(test)] demo: Option<DemoChain>,
    ) -> Result<Self, String> {
        crate::install_crypto_provider();
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .thread_name("creme")
            .build()
            .map_err(|e| format!("start the runtime: {e}"))?;

        let db = store::open(&dir.join("creme.redb"))?;
        // The node's keys and the wallet's coins come from the same phrase.
        let cassis_dir = dir.join("cassis");
        upgrade::prepare(&cassis_dir)?;
        let home = Home::open(Some(cassis_dir.clone()))?;
        upgrade::finish(&cassis_dir, &home.db)?;
        let phrase = home.config.mnemonic.clone();
        let seed = bip39::Mnemonic::parse(&phrase)
            .map_err(|e| format!("recovery phrase: {e}"))?
            .to_seed("");
        let wallet = Arc::new(LiquidWallet::open(
            chain.clone(),
            &phrase,
            &dir.join("liquid"),
            db.clone(),
        )?);
        let node = runtime.block_on(Node::start(
            NodeConfig {
                keys: home.keys.clone(),
                db: home.db.clone(),
                span: tracing::info_span!("creme"),
                serve: true,
                settle_interval: cassis_node::DEFAULT_SETTLE_INTERVAL,
            },
            Vec::new(),
        ))?;
        node.set_funder(chain.id.clone(), wallet.clone());
        node.set_receiver(chain.id.clone(), wallet.clone());

        let engine = Self(Arc::new(Inner {
            runtime: std::mem::ManuallyDrop::new(runtime),
            dir: dir.to_path_buf(),
            db,
            seed,
            home: Mutex::new(home),
            node,
            wallet,
            portal: tokio::sync::OnceCell::new(),
            portal_sessions: Mutex::default(),
            offline: offline::Offline::default(),
            sync_error: Mutex::default(),
            // One is enough: what changed is read again whole.
            changes: async_channel::bounded(1),
            payments: tokio::sync::watch::Sender::new(()),
            #[cfg(test)]
            demo,
        }));
        engine
            .0
            .node
            .set_preimage_releaser(invoice::releaser(&engine.0));
        Ok(engine)
    }

    pub fn db(&self) -> &Arc<Db> {
        &self.0.db
    }

    pub fn data_dir(&self) -> &Path {
        &self.0.dir
    }

    pub fn chain(&self) -> &Chain {
        &self.0.wallet.chain
    }

    /// The smallest amount an invoice can ask for: less would not be worth claiming on Liquid.
    pub fn min_receive_sats(&self) -> u64 {
        self.0.wallet.min_lock_sats()
    }

    /// The twelve words that recover the wallet.
    pub fn recovery_phrase(&self) -> String {
        self.0
            .home
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .config
            .mnemonic
            .clone()
    }

    /// What `text` asks to be paid, if it is a Liquid address or payment link: see [`uri::parse`].
    pub fn payment_request(&self, text: &str) -> Option<Result<PaymentRequest, String>> {
        uri::parse(text, self.chain())
    }

    /// The wallet's identity on Cassis: the iroh key payers reach it by.
    pub fn node_id(&self) -> String {
        self.0.node.iroh_peer_id()
    }

    /// The endpoint order flows to `server` (an iroh id) go out from: the one the node talks to
    /// it from, with the key it derives for that server.
    pub fn peer_endpoint(&self, server: &str) -> freya_cop::EndpointFuture {
        let node = self.0.node.clone();
        let server = server.to_string();
        Box::pin(async move {
            let peer = server
                .parse::<iroh::PublicKey>()
                .map_err(|e| format!("endpoint id: {e}"))?;
            Ok(node.peer_endpoint(&peer).await?.endpoint().clone())
        })
    }

    /// The runtime, for what needs one of its own (the order flows).
    pub fn handle(&self) -> tokio::runtime::Handle {
        self.0.runtime.handle().clone()
    }

    /// Run `future` on the engine's runtime. The returned future can be awaited from any
    /// executor, and the work goes on if it is dropped.
    pub async fn run<T: Send + 'static>(
        &self,
        future: impl Future<Output = Result<T, String>> + Send + 'static,
    ) -> Result<T, String> {
        self.0
            .runtime
            .spawn(future)
            .await
            .map_err(|e| format!("the task failed: {e}"))?
    }

    #[cfg(test)]
    fn run_blocking<T>(&self, future: impl Future<Output = T>) -> T {
        self.0.runtime.block_on(future)
    }

    /// A message each time the wallet changes on its own, as when a sync finds a payment no
    /// screen waited on: what is shown should be read again.
    pub fn changes(&self) -> async_channel::Receiver<()> {
        self.0.changes.1.clone()
    }

    fn changed(&self) {
        let _ = self.0.changes.0.try_send(());
    }

    /// Changes each time a Cassis payment is added or edited, as when the node claims one.
    pub fn watch_payments(&self) -> tokio::sync::watch::Receiver<()> {
        self.0.payments.subscribe()
    }

    /// Bring the wallet up to the chain now, as the screens ask when pulled. Tells
    /// [`Engine::changes`] when something changed.
    pub async fn sync(&self) -> Result<(), String> {
        let engine = self.clone();
        self.run(async move { engine.sync_now().await }).await
    }

    async fn sync_now(&self) -> Result<(), String> {
        let before = (self.0.wallet.balance_sat(), self.0.wallet.synced_height());
        let outcome = self.0.wallet.sync().await;
        let failed = outcome.as_ref().err().cloned();
        let error_changed = {
            let mut error = self.0.sync_error();
            let changed = *error != failed;
            *error = failed;
            changed
        };
        let after = (self.0.wallet.balance_sat(), self.0.wallet.synced_height());
        if before != after || error_changed {
            self.changed();
        }
        outcome
    }

    /// Why the last sync failed, if it did.
    pub fn sync_error(&self) -> Option<String> {
        self.0.sync_error().clone()
    }

    /// Housekeeping while the app is open: the chain synced every half minute, Cassis payments
    /// settling.
    fn spawn_upkeep(&self) {
        let engine = self.clone();
        self.0.runtime.spawn(async move {
            loop {
                if let Err(error) = engine.sync_now().await {
                    tracing::warn!("{error}");
                }
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        });
        let engine = self.clone();
        self.0.runtime.spawn(async move {
            loop {
                if engine.reconcile_cassis().await {
                    engine.changed();
                }
                tokio::time::sleep(Duration::from_secs(20)).await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh wallet syncs against the public testnet waterfalls and shows an address. Run with
    /// `cargo test --lib -- --ignored --nocapture engine_smoke`.
    #[test]
    #[ignore = "needs the network"]
    fn engine_smoke() {
        let dir = std::env::temp_dir().join(format!("creme-smoke-{}", store::unix_now()));
        let engine = Engine::start(&dir, Chain::testnet()).expect("start");
        engine.run_blocking(engine.sync()).expect("sync");
        let (address, index) = engine.run_blocking(engine.address()).expect("address");
        println!("fund {address} (#{index})");
        assert!(address.starts_with("tlq1"));
        assert_eq!(engine.run_blocking(engine.balance()).unwrap(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
