//! The Liquid wallet: LWK watching the CT descriptor of the recovery phrase, signing with its
//! software signer, and syncing over esplora.
//!
//! It is also what the Cassis node pays and is paid with on Liquid (see the [`HtlcFunder`] and
//! [`HtlcReceiver`] impls below): HTLC lockups are funded from the wallet's own coins and claims
//! and refunds land back in it, so there is no second wallet for Cassis. The HTLCs are the ones
//! `cassis-liquid` defines ([`HtlcSpec`]), with the same claim key path, so routers and payees
//! running its adapter see what they expect, and a `cassis-wallet` restored from the same phrase
//! could take over what this one left pending.

use std::{path::Path, str::FromStr, sync::Arc, time::Duration};

use async_trait::async_trait;
use cassis_core::{
    Bytes32, Htlc, HtlcDescriptor, HtlcFunder, HtlcReceiver, HtlcRequest, InvoiceTarget,
    NetworkError, NetworkId, OutgoingHtlcs, OutgoingState, PubKey, sats_for_msat,
};
use cassis_networks::liquid::{
    self as cassis_liquid, HtlcSpec, NON_FINAL_SEQUENCE, btc_pubkey, ensure_non_rbf,
    min_refund_locktime, refund_locktime,
};
use lwk_common::Signer as _;
use lwk_signer::SwSigner;
use lwk_wollet::{
    ExternalUtxo, FileStore, Network as LwkNetwork, WalletTx, WalletTxOut, Wollet, WolletBuilder,
    WolletDescriptor,
    clients::asyncr::{EsploraClient, WaterfallsClient},
    elements::{
        Address, AssetId, LockTime, OutPoint, Sequence, Transaction, TxInWitness, TxOut,
        TxOutSecrets, Txid,
        bitcoin::{
            PublicKey as BtcPublicKey,
            bip32::{DerivationPath, Fingerprint},
            hex::FromHex as _,
            secp256k1,
        },
        confidential::{Asset, AssetBlindingFactor, Nonce, Value, ValueBlindingFactor},
        encode::Decodable as _,
        pset::PartiallySignedTransaction,
    },
};
use tokio::sync::Mutex;

use super::store::{Db, HtlcStep, HtlcTx, HtlcTxId, unix_now};

/// Fee rate of plain sends, in sats per kilo-vbyte: 0.1 sat/vbyte, the relay minimum.
const SEND_FEE_RATE: f32 = 100.0;
/// Fee rate of HTLC lockups, claims and refunds: the one `cassis-liquid` prices them at, so the
/// smallest HTLC a payee announces still pays its claim.
const HTLC_FEE_RATE: f32 = 100.0;
/// Derivation path of the HTLC claim (and refund) key, as `cassis-liquid` has it.
const CLAIM_KEY_PATH: &str = "m/1037'/0";
/// Liquid blocks land about every minute.
pub const BLOCK_TIME_SECS: u64 = 60;
/// Propagation pause standing in for the 0-conf coverage wait on testnet, which the 0-conf
/// service does not observe.
const TESTNET_PROPAGATION_WAIT_SECS: u64 = 5;
/// Weight of an HTLC claim before its HTLC input's witness, and the dust of its lockup: see
/// `cassis-liquid`, whose smallest HTLC this wallet announces too.
const CLAIM_TX_WEIGHT: usize = 218 * 4 + 8 - (24 + 32) * 4;
const LOCKUP_DUST_SATS: u64 = (78_u64 + 67).div_ceil(10);

/// Which Liquid the wallet is on, and where it reads the chain.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    pub id: NetworkId,
    pub lwk: LwkNetwork,
    /// Esplora, for broadcasts, transactions and the tip.
    pub esplora_url: &'static str,
    /// Waterfalls, for syncs: the history of the whole descriptor in one request.
    pub waterfalls_url: &'static str,
}

#[cfg(all(feature = "mainnet", feature = "testnet"))]
compile_error!(
    "build for one network: `--features testnet` or `--no-default-features --features mainnet`"
);
#[cfg(not(any(feature = "mainnet", feature = "testnet")))]
compile_error!(
    "build for a network: `--features testnet` or `--no-default-features --features mainnet`"
);

impl Chain {
    /// The Liquid this build is for: the network is a Cargo feature, never a setting.
    pub fn built() -> Self {
        if cfg!(feature = "mainnet") {
            Self::mainnet()
        } else {
            Self::testnet()
        }
    }

    pub fn mainnet() -> Self {
        Self {
            id: NetworkId("liquid".into()),
            lwk: LwkNetwork::Liquid,
            esplora_url: cassis_liquid::MAINNET_ESPLORA_URL,
            waterfalls_url: cassis_liquid::MAINNET_WATERFALLS_URL,
        }
    }

    pub fn testnet() -> Self {
        Self {
            id: NetworkId("liquid::testnet".into()),
            lwk: LwkNetwork::TestnetLiquid,
            esplora_url: cassis_liquid::TESTNET_ESPLORA_URL,
            waterfalls_url: cassis_liquid::TESTNET_WATERFALLS_URL,
        }
    }

    /// The nostr relays Cassis routes are read from, until the user picks their own.
    pub fn default_relays(&self) -> &'static [&'static str] {
        if self.is_mainnet() {
            &["wss://nostr.wine"]
        } else {
            &[
                "wss://relay.primal.net",
                "wss://relay.ditto.pub",
                "wss://nos.lol",
                "wss://relay.damus.io",
            ]
        }
    }

    pub fn is_mainnet(&self) -> bool {
        self.lwk.is_mainnet()
    }

    /// What the screens call it.
    pub fn name(&self) -> &'static str {
        if self.is_mainnet() {
            "Liquid"
        } else {
            "Liquid testnet"
        }
    }
}

/// How much to send.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SendAmount {
    Sats(u64),
    /// Everything, less the fee.
    All,
}

/// A send, before it is signed.
#[derive(Clone, Debug, PartialEq)]
pub struct SendPreview {
    pub address: String,
    pub amount_sat: u64,
    pub fee_sat: u64,
    /// Whether the address hides the amount from everyone but the payee.
    pub confidential: bool,
}

fn lwk_error(e: impl std::fmt::Display) -> NetworkError {
    NetworkError::network(format!("lwk: {e}"))
}

pub(crate) struct LiquidWallet {
    pub chain: Chain,
    signer: SwSigner,
    fingerprint: Fingerprint,
    claim_path: DerivationPath,
    /// Locks HTLCs paid to the wallet and refunds the ones it funded.
    claim_pk: BtcPublicKey,
    wollet: Mutex<Wollet>,
    /// Held while a transaction picks wallet coins and spends them, so that two never pick the
    /// same ones.
    spending: Mutex<()>,
    /// Held while syncing, so that two syncs do not run at once.
    syncing: Mutex<()>,
    esplora: Mutex<EsploraClient>,
    waterfalls: Mutex<WaterfallsClient>,
    http: reqwest::Client,
    db: Arc<Db>,
    /// What the wallet held at its last sync, for the screens.
    snapshot: std::sync::Mutex<Arc<Snapshot>>,
}

/// The wallet as of its last sync.
pub(crate) struct Snapshot {
    pub synced: bool,
    pub tip: u32,
    pub balance: lwk_common::Balance,
    pub utxos: Vec<WalletTxOut>,
    /// Newest first.
    pub transactions: Vec<WalletTx>,
    /// The first address not yet paid to, and its index.
    pub address: (String, u32),
}

impl Snapshot {
    fn of(wollet: &Wollet) -> Result<Self, String> {
        let address = wollet.address(None).map_err(|e| e.to_string())?;
        Ok(Self {
            synced: !wollet.never_scanned(),
            tip: wollet.tip().height(),
            balance: wollet.balance().map_err(|e| e.to_string())?,
            utxos: wollet.utxos().map_err(|e| e.to_string())?,
            transactions: wollet.transactions().map_err(|e| e.to_string())?,
            address: (address.address().to_string(), address.index()),
        })
    }
}

impl LiquidWallet {
    /// The wallet of `mnemonic` on `chain`, its LWK state kept under `dir`.
    pub fn open(chain: Chain, mnemonic: &str, dir: &Path, db: Arc<Db>) -> Result<Self, String> {
        let network = chain.lwk;
        let signer = SwSigner::new(mnemonic, network.is_mainnet())
            .map_err(|e| format!("recovery phrase: {e}"))?;
        let fingerprint = signer.fingerprint();
        let claim_path = DerivationPath::from_str(CLAIM_KEY_PATH).map_err(|e| e.to_string())?;
        let claim_pk = BtcPublicKey::new(
            signer
                .derive_xprv(&claim_path)
                .map_err(|e| format!("claim key: {e}"))?
                .private_key
                .public_key(&secp256k1::Secp256k1::new()),
        );

        // SLIP-77 blinding and BIP84 under SLIP-44 coin type 1776, as `cassis-liquid` and most
        // Liquid wallets derive them.
        let blinding = signer
            .slip77_master_blinding_key()
            .map_err(|e| format!("slip77 key: {e}"))?;
        let coin_type = if network.is_mainnet() { 1776 } else { 1 };
        let account = DerivationPath::from_str(&format!("m/84'/{coin_type}'/0'"))
            .map_err(|e| e.to_string())?;
        let xpub = signer
            .derive_xpub(&account)
            .map_err(|e| format!("account key: {e}"))?;
        let descriptor: WolletDescriptor = format!(
            "ct(slip77({blinding}),elwpkh([{fingerprint}/84'/{coin_type}'/0']{xpub}/<0;1>/*))"
        )
        .parse()
        .map_err(|e| format!("wallet descriptor: {e}"))?;

        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let store = FileStore::new(dir.to_path_buf()).map_err(|e| format!("liquid store: {e}"))?;
        let wollet = WolletBuilder::new(network, descriptor)
            .with_stores(Arc::new(store))
            .map_err(|e| format!("liquid store: {e}"))?
            .build()
            .map_err(|e| format!("liquid wallet: {e}"))?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| format!("http client: {e}"))?;
        let snapshot = Snapshot::of(&wollet)?;
        Ok(Self {
            snapshot: std::sync::Mutex::new(Arc::new(snapshot)),
            esplora: Mutex::new(EsploraClient::new(network, chain.esplora_url)),
            waterfalls: Mutex::new(WaterfallsClient::new(network, chain.waterfalls_url)),
            chain,
            signer,
            fingerprint,
            claim_path,
            claim_pk,
            wollet: Mutex::new(wollet),
            spending: Mutex::new(()),
            syncing: Mutex::new(()),
            http,
            db,
        })
    }

    fn policy_asset(&self) -> AssetId {
        *self.chain.lwk.policy_asset()
    }

    /// Bring the wallet up to the chain, over waterfalls: a scan over esplora asks for every
    /// batch of addresses and is soon rate-limited.
    ///
    /// The scan holds the wallet for as long as it talks to waterfalls, so what the screens read
    /// comes from the [`Snapshot`] taken after it, never from the wallet itself. It keeps holding
    /// it until the update is applied: a transaction applied in between (see
    /// [`Self::broadcast`]) would have LWK refuse the update as made on another wallet state.
    pub async fn sync(&self) -> Result<(), String> {
        let _syncing = self.syncing.lock().await;
        let mut wollet = self.wollet.lock().await;
        let update = self
            .waterfalls
            .lock()
            .await
            .full_scan(&wollet)
            .await
            .map_err(|e| format!("sync: {e}"))?;
        if let Some(mut update) = update {
            // The rangeproofs are most of a transaction and only needed to unblind it, which the
            // update has done: the store keeps the transactions without them.
            update.prune_witnesses();
            wollet
                .apply_update(update)
                .map_err(|e| format!("sync: {e}"))?;
        }
        self.take_snapshot(&wollet)
    }

    fn take_snapshot(&self, wollet: &Wollet) -> Result<(), String> {
        let snapshot = Snapshot::of(wollet)?;
        *self.snapshot.lock().unwrap_or_else(|e| e.into_inner()) = Arc::new(snapshot);
        Ok(())
    }

    fn snapshot(&self) -> Arc<Snapshot> {
        self.snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Whether the wallet was ever synced: before, it knows of no coins at all.
    pub fn synced(&self) -> bool {
        self.snapshot().synced
    }

    pub fn balance_sat(&self) -> u64 {
        self.snapshot()
            .balance
            .get(&self.policy_asset())
            .copied()
            .unwrap_or(0)
    }

    /// The unspent L-BTC outputs of the wallet.
    pub fn utxos(&self) -> Vec<WalletTxOut> {
        let policy = self.policy_asset();
        self.snapshot()
            .utxos
            .iter()
            .filter(|u| u.unblinded.asset == policy)
            .cloned()
            .collect()
    }

    /// Every transaction of the wallet, newest first.
    pub fn transactions(&self) -> Vec<WalletTx> {
        self.snapshot().transactions.clone()
    }

    pub fn transaction(&self, txid: &str) -> Option<WalletTx> {
        let txid = Txid::from_str(txid).ok()?;
        self.snapshot()
            .transactions
            .iter()
            .find(|tx| tx.txid == txid)
            .cloned()
    }

    /// The height of the last block the wallet synced to.
    pub fn synced_height(&self) -> u32 {
        self.snapshot().tip
    }

    /// The L-BTC amount of a wallet transaction, signed: what it brought in, or took out
    /// with its fee.
    pub fn net_sat(&self, tx: &WalletTx) -> i64 {
        tx.balance.get(&self.policy_asset()).copied().unwrap_or(0)
    }

    /// The first address not yet paid to, and its index.
    pub fn address(&self) -> (String, u32) {
        self.snapshot().address.clone()
    }

    /// An address of this chain, to send to.
    fn recipient(&self, address: &str) -> Result<Address, String> {
        let address =
            Address::from_str(address.trim()).map_err(|e| format!("not a Liquid address: {e}"))?;
        if address.params != self.chain.lwk.address_params() {
            return Err(format!("this address is not on {}", self.chain.name()));
        }
        Ok(address)
    }

    fn build_send(
        &self,
        wollet: &Wollet,
        to: &Address,
        amount: SendAmount,
    ) -> Result<PartiallySignedTransaction, String> {
        let builder = wollet.tx_builder().fee_rate(Some(SEND_FEE_RATE));
        let builder = match (amount, to.is_blinded()) {
            (SendAmount::Sats(0), _) => return Err("Choose an amount to send.".into()),
            (SendAmount::Sats(sats), true) => builder.add_lbtc_recipient(to, sats),
            (SendAmount::Sats(sats), false) => {
                builder.add_explicit_recipient(to, sats, self.policy_asset())
            }
            (SendAmount::All, true) => builder.drain_lbtc_wallet().drain_lbtc_to(to),
            (SendAmount::All, false) => builder.drain_lbtc_wallet().drain_lbtc_to_explicit(to),
        }
        .map_err(|e| e.to_string())?;
        builder.finish().map_err(|e| match e {
            lwk_wollet::Error::InsufficientFunds { .. } => {
                "Not enough L-BTC to send this with its fee.".to_owned()
            }
            e => e.to_string(),
        })
    }

    /// What sending `amount` to `address` would do.
    pub async fn preview_send(
        &self,
        address: &str,
        amount: SendAmount,
    ) -> Result<SendPreview, String> {
        let to = self.recipient(address)?;
        let wollet = self.wollet.lock().await;
        let pset = self.build_send(&wollet, &to, amount)?;
        let details = wollet.get_details(&pset).map_err(|e| e.to_string())?;
        let fee_sat = details.balance().fees_in(&self.policy_asset());
        let net = details
            .balance()
            .balances()
            .get(&self.policy_asset())
            .copied()
            .unwrap_or(0);
        Ok(SendPreview {
            address: to.to_string(),
            amount_sat: net.unsigned_abs().saturating_sub(fee_sat),
            fee_sat,
            confidential: to.is_blinded(),
        })
    }

    /// Send `amount` to `address`. Returns the txid.
    pub async fn send(&self, address: &str, amount: SendAmount) -> Result<String, String> {
        let to = self.recipient(address)?;
        let _spending = self.spending.lock().await;
        let tx = {
            let wollet = self.wollet.lock().await;
            let mut pset = self.build_send(&wollet, &to, amount)?;
            if self.signer.sign(&mut pset).map_err(|e| e.to_string())? == 0 {
                return Err("the signer produced no signatures".into());
            }
            wollet.finalize(&mut pset).map_err(|e| e.to_string())?
        };
        Ok(self
            .broadcast(&tx)
            .await
            .map_err(|e| e.to_string())?
            .to_string())
    }

    async fn broadcast(&self, tx: &Transaction) -> Result<Txid, NetworkError> {
        let txid = self
            .esplora
            .lock()
            .await
            .broadcast(tx)
            .await
            .map_err(lwk_error)?;
        // The next transaction must not pick the coins this one spent: applying it marks them
        // spent at once, where a sync would wait on waterfalls indexing the mempool. A failed one
        // only delays that to the next sync.
        let mut wollet = self.wollet.lock().await;
        if let Err(error) = wollet.apply_transaction(tx.clone()) {
            tracing::warn!("apply {txid} after broadcast: {error}");
        }
        if let Err(error) = self.take_snapshot(&wollet) {
            tracing::warn!("snapshot after broadcast: {error}");
        }
        Ok(txid)
    }

    fn record(&self, txid: Txid, payment_hash: Bytes32, step: HtlcStep) {
        let row = HtlcTx {
            txid: HtlcTxId(txid.to_string()),
            payment_hash: payment_hash.to_string(),
            step,
            at: unix_now(),
        };
        if let Err(error) = self.db.htlc_txes().upsert(&row) {
            tracing::warn!("recording {txid}: {error}");
        }
    }

    fn claim_target(&self) -> InvoiceTarget {
        InvoiceTarget::Liquid {
            network: self.chain.id.clone(),
            target: PubKey::from_bytes(self.claim_pk.to_bytes().try_into().expect("33 bytes"))
                .expect("a valid key"),
        }
    }

    /// The height of the chain's tip, asked of esplora: HTLC timelocks count from it.
    pub async fn tip_height(&self) -> Result<u64, NetworkError> {
        let url = format!("{}/blocks/tip/height", self.chain.esplora_url);
        let text = self.get_text(&url).await?;
        text.trim()
            .parse()
            .map_err(|e| NetworkError::network(format!("tip height '{text}': {e}")))
    }

    async fn get_text(&self, url: &str) -> Result<String, NetworkError> {
        self.http
            .get(url)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(lwk_error)?
            .text()
            .await
            .map_err(lwk_error)
    }

    async fn confirmed(&self, txid: &Txid) -> Result<bool, NetworkError> {
        #[derive(serde::Deserialize)]
        struct Status {
            confirmed: bool,
        }
        let text = self
            .get_text(&format!("{}/tx/{txid}/status", self.chain.esplora_url))
            .await?;
        let status: Status = serde_json::from_str(&text).map_err(lwk_error)?;
        Ok(status.confirmed)
    }

    /// The value of the lockup at `outpoint`, which must pay explicit L-BTC to `spec` from a
    /// transaction that does not signal replace-by-fee.
    async fn lockup_value(&self, spec: &HtlcSpec, outpoint: OutPoint) -> Result<u64, NetworkError> {
        let tx = self
            .esplora
            .lock()
            .await
            .get_transaction(outpoint.txid)
            .await
            .map_err(lwk_error)?;
        ensure_non_rbf(&tx)?;
        let output = tx
            .output
            .get(outpoint.vout as usize)
            .ok_or_else(|| NetworkError::invalid("the lockup transaction has no such output"))?;
        if output.script_pubkey != spec.lockup_script_pubkey {
            return Err(NetworkError::invalid("the lockup does not pay this HTLC"));
        }
        if output.asset != Asset::Explicit(self.policy_asset()) {
            return Err(NetworkError::invalid("the lockup is not explicit L-BTC"));
        }
        let Value::Explicit(sats) = output.value else {
            return Err(NetworkError::invalid("the lockup value is not explicit"));
        };
        Ok(sats)
    }

    /// The transaction that spends `outpoint`, from the history of the lockup's address.
    async fn spending_tx(
        &self,
        spec: &HtlcSpec,
        outpoint: OutPoint,
    ) -> Result<Option<Transaction>, NetworkError> {
        #[derive(serde::Deserialize)]
        struct Vin {
            txid: Option<String>,
            vout: Option<u32>,
        }
        #[derive(serde::Deserialize)]
        struct Entry {
            txid: String,
            #[serde(default)]
            vin: Vec<Vin>,
        }
        let address = spec.lockup_address(self.chain.lwk.address_params())?;
        let url = format!("{}/address/{address}/txs", self.chain.esplora_url);
        let entries: Vec<Entry> =
            serde_json::from_str(&self.get_text(&url).await?).map_err(lwk_error)?;
        let lockup = outpoint.txid.to_string();
        let Some(spend) = entries.into_iter().find(|tx| {
            tx.vin
                .iter()
                .any(|vin| vin.txid.as_deref() == Some(&lockup) && vin.vout == Some(outpoint.vout))
        }) else {
            return Ok(None);
        };
        let hex = self
            .get_text(&format!("{}/tx/{}/hex", self.chain.esplora_url, spend.txid))
            .await?;
        let bytes = Vec::<u8>::from_hex(hex.trim()).map_err(lwk_error)?;
        Transaction::consensus_decode(&mut std::io::Cursor::new(&bytes))
            .map(Some)
            .map_err(lwk_error)
    }

    /// Claim (with `preimage`) or refund (at the `cltv` height) the HTLC at `outpoint`, worth
    /// `value_sat`, into the wallet. Its fee comes out of the HTLC.
    async fn spend_htlc(
        &self,
        spec: &HtlcSpec,
        outpoint: OutPoint,
        value_sat: u64,
        preimage: Option<[u8; 32]>,
        cltv: Option<u32>,
    ) -> Result<Txid, NetworkError> {
        let policy = self.policy_asset();
        let external = ExternalUtxo {
            outpoint,
            txout: TxOut {
                asset: Asset::Explicit(policy),
                value: Value::Explicit(value_sat),
                nonce: Nonce::Null,
                script_pubkey: spec.lockup_script_pubkey.clone(),
                witness: Default::default(),
            },
            tx: None,
            unblinded: TxOutSecrets::new(
                policy,
                AssetBlindingFactor::zero(),
                value_sat,
                ValueBlindingFactor::zero(),
            ),
            max_weight_to_satisfy: spec.max_weight_to_satisfy(preimage.is_some()),
        };
        let mut pset = {
            let wollet = self.wollet.lock().await;
            let to = wollet.address(None).map_err(lwk_error)?.address().clone();
            wollet
                .tx_builder()
                .add_external_utxos(vec![external])
                .map_err(lwk_error)?
                .drain_lbtc_to(&to)
                .map_err(lwk_error)?
                .fee_rate(Some(HTLC_FEE_RATE))
                .finish()
                .map_err(lwk_error)?
        };
        // Point the signer at the HTLC input: its script, and the key that signs it.
        let index = pset
            .inputs()
            .iter()
            .position(|i| {
                i.witness_utxo
                    .as_ref()
                    .is_some_and(|o| o.script_pubkey == spec.lockup_script_pubkey)
            })
            .ok_or_else(|| NetworkError::network("the HTLC input is missing"))?;
        let input = &mut pset.inputs_mut()[index];
        input.witness_script = Some(spec.witness_script.clone());
        input
            .bip32_derivation
            .insert(self.claim_pk, (self.fingerprint, self.claim_path.clone()));
        if let Some(height) = cltv {
            input.sequence = Some(Sequence::from_consensus(NON_FINAL_SEQUENCE));
            pset.global.tx_data.fallback_locktime = Some(LockTime::from_consensus(height));
        }
        let tx = self.sign_with_htlc(pset, outpoint, preimage, spec)?;
        self.broadcast(&tx).await
    }

    /// Sign `pset` and build every witness by hand: no finalizer can put the preimage in the
    /// HTLC's, which is `[sig, preimage?, selector, script]`; the wallet's own inputs get
    /// `[sig, pubkey]`.
    fn sign_with_htlc(
        &self,
        mut pset: PartiallySignedTransaction,
        htlc: OutPoint,
        preimage: Option<[u8; 32]>,
        spec: &HtlcSpec,
    ) -> Result<Transaction, NetworkError> {
        if self.signer.sign(&mut pset).map_err(lwk_error)? == 0 {
            return Err(NetworkError::network("the signer produced no signatures"));
        }
        let mut tx = pset.extract_tx().map_err(lwk_error)?;
        for (index, input) in tx.input.iter_mut().enumerate() {
            if input.is_pegin || !input.witness.script_witness.is_empty() {
                continue;
            }
            let signed = &pset.inputs()[index];
            let witness = if input.previous_output == htlc {
                let sig = signed
                    .partial_sigs
                    .get(&self.claim_pk)
                    .ok_or_else(|| NetworkError::network("the HTLC signature is missing"))?;
                spec.spend_witness(sig.clone(), preimage.as_ref())
            } else if let Some((pk, sig)) = signed.partial_sigs.iter().next() {
                vec![sig.clone(), pk.to_bytes()]
            } else {
                continue;
            };
            input.witness = TxInWitness::empty();
            input.witness.script_witness = witness;
        }
        Ok(tx)
    }

    /// The smallest HTLC worth locking to this wallet: its claim fee, plus dust.
    pub(crate) fn min_lock_sats(&self) -> u64 {
        let spec = HtlcSpec::build(&Bytes32([0; 32]), self.claim_pk, self.claim_pk, u32::MAX);
        let weight = CLAIM_TX_WEIGHT + spec.max_weight_to_satisfy(true);
        let fee = (weight.div_ceil(4) as f32 * HTLC_FEE_RATE / 1000.0).ceil() as u64;
        fee + LOCKUP_DUST_SATS
    }
}

#[async_trait]
impl OutgoingHtlcs for LiquidWallet {
    fn network_id(&self) -> NetworkId {
        self.chain.id.clone()
    }

    async fn check_outgoing(&self, htlc: &Htlc) -> Result<OutgoingState, NetworkError> {
        let (spec, outpoint) = HtlcSpec::of(htlc)?;
        Ok(match self.spending_tx(&spec, outpoint).await? {
            None => OutgoingState::Pending,
            Some(spend) => match spec.preimage_from_spend(&spend, outpoint) {
                Ok(preimage) => OutgoingState::Claimed(Bytes32(preimage)),
                Err(_) => OutgoingState::Refunded,
            },
        })
    }

    async fn refund_outgoing(&self, htlc: &Htlc) -> Result<(), NetworkError> {
        let (spec, outpoint) = HtlcSpec::of(htlc)?;
        let tip = self.tip_height().await?;
        if tip < u64::from(spec.refund_locktime) {
            return Err(NetworkError::network(format!(
                "the refund opens at block {}, the tip is {tip}",
                spec.refund_locktime
            )));
        }
        let value = self.lockup_value(&spec, outpoint).await?;
        let txid = self
            .spend_htlc(&spec, outpoint, value, None, Some(spec.refund_locktime))
            .await?;
        self.record(txid, htlc.payment_hash, HtlcStep::Refund);
        tracing::info!("refunded {}: {txid}", htlc.payment_hash.short());
        Ok(())
    }
}

#[async_trait]
impl HtlcFunder for LiquidWallet {
    async fn fund(&self, request: &HtlcRequest) -> Result<HtlcDescriptor, NetworkError> {
        let InvoiceTarget::Liquid { target: claim, .. } = &request.target else {
            return Err(NetworkError::invalid(
                "liquid HTLCs are locked to a full key",
            ));
        };
        let sats = sats_for_msat(request.amount_msat);
        let refund_at = refund_locktime(self.tip_height().await?, request.expiry)?;
        let spec = HtlcSpec::build(
            &request.payment_hash,
            btc_pubkey(claim)?,
            self.claim_pk,
            refund_at,
        );
        let lockup = spec.lockup_address(self.chain.lwk.address_params())?;

        let spending = self.spending.lock().await;
        self.sync().await.map_err(NetworkError::network)?;
        let tx = {
            let wollet = self.wollet.lock().await;
            let mut pset = wollet
                .tx_builder()
                .add_explicit_recipient(&lockup, sats, self.policy_asset())
                .map_err(lwk_error)?
                .fee_rate(Some(HTLC_FEE_RATE))
                .finish()
                .map_err(|e| match e {
                    lwk_wollet::Error::InsufficientFunds { .. } => NetworkError::invalid(format!(
                        "not enough L-BTC to lock {sats} sats with its fee"
                    )),
                    e => lwk_error(e),
                })?;
            // Receivers only trust lockups that cannot be replaced.
            for input in pset.inputs_mut() {
                if input
                    .sequence
                    .is_some_and(|s| s.to_consensus_u32() < NON_FINAL_SEQUENCE)
                {
                    input.sequence = Some(Sequence::from_consensus(NON_FINAL_SEQUENCE));
                }
            }
            if self.signer.sign(&mut pset).map_err(lwk_error)? == 0 {
                return Err(NetworkError::network("the signer produced no signatures"));
            }
            wollet.finalize(&mut pset).map_err(lwk_error)?
        };
        ensure_non_rbf(&tx)?;
        let vout = tx
            .output
            .iter()
            .position(|o| o.script_pubkey == spec.lockup_script_pubkey)
            .ok_or_else(|| NetworkError::network("the lockup output is missing"))?
            as u32;
        let txid = self.broadcast(&tx).await?;
        drop(spending);
        self.record(txid, request.payment_hash, HtlcStep::Lockup);
        tracing::info!(
            "locked {sats} sats for {} until block {refund_at}: {txid}",
            request.payment_hash.short()
        );

        // Return once the receiver can rely on the lockup unconfirmed.
        if self.chain.is_mainnet() {
            let span = tracing::Span::current();
            if let Err(error) =
                cassis_liquid::wait_for_zeroconf_coverage(&span, &txid.to_string()).await
            {
                tracing::warn!("lockup {txid} lacks 0-conf coverage: {error}");
            }
        } else {
            tokio::time::sleep(Duration::from_secs(TESTNET_PROPAGATION_WAIT_SECS)).await;
        }
        Ok(spec.to_descriptor(OutPoint::new(txid, vout), *claim))
    }
}

#[async_trait]
impl HtlcReceiver for LiquidWallet {
    fn network_id(&self) -> NetworkId {
        self.chain.id.clone()
    }

    fn incoming_delta_secs(&self) -> u64 {
        self.chain.id.default_incoming_delta()
    }

    fn min_htlc_msat(&self) -> u64 {
        self.min_lock_sats() * 1000
    }

    /// The same key whatever the payment: nothing is set up per payment.
    async fn incoming_target(
        &self,
        _: Bytes32,
        _: u64,
        _: u64,
    ) -> Result<InvoiceTarget, NetworkError> {
        Ok(self.claim_target())
    }

    async fn cancel_incoming(&self, _: Bytes32) -> Result<(), NetworkError> {
        Ok(())
    }

    async fn verify_incoming(&self, htlc: &Htlc) -> Result<(), NetworkError> {
        if !htlc.descriptor.pays(&self.claim_target()) {
            return Err(NetworkError::invalid(
                "the HTLC is not addressed to this wallet",
            ));
        }
        // The script is rebuilt from the payment hash, so a lockup paying it is bound to it.
        let (spec, outpoint) = HtlcSpec::of(htlc)?;
        if self.lockup_value(&spec, outpoint).await? < sats_for_msat(htlc.amount_msat) {
            return Err(NetworkError::invalid(
                "the lockup is worth less than the HTLC",
            ));
        }
        let tip = self.tip_height().await?;
        if u64::from(spec.refund_locktime) < min_refund_locktime(tip, htlc.expiry) {
            return Err(NetworkError::invalid("the refund opens before the expiry"));
        }
        if self.chain.is_mainnet() && !self.confirmed(&outpoint.txid).await? {
            cassis_liquid::check_zeroconf_coverage(&self.http, &outpoint.txid.to_string())
                .await
                .map_err(NetworkError::NotYet)?;
        }
        if self.spending_tx(&spec, outpoint).await?.is_some() {
            return Err(NetworkError::invalid("the lockup is already spent"));
        }
        Ok(())
    }

    async fn claim_incoming(&self, htlc: &Htlc, preimage: Bytes32) -> Result<(), NetworkError> {
        let (spec, outpoint) = HtlcSpec::of(htlc)?;
        // An earlier claim whose answer was lost already took it.
        if let Some(spend) = self.spending_tx(&spec, outpoint).await? {
            return match spec.preimage_from_spend(&spend, outpoint) {
                Ok(_) => Ok(()),
                Err(_) => Err(NetworkError::invalid("the HTLC was refunded")),
            };
        }
        let value = self.lockup_value(&spec, outpoint).await?;
        let txid = self
            .spend_htlc(&spec, outpoint, value, Some(preimage.0), None)
            .await?;
        self.record(txid, htlc.payment_hash, HtlcStep::Claim);
        tracing::info!("claimed {}: {txid}", htlc.payment_hash.short());
        Ok(())
    }
}

/// What a lockup of the wallet's pending payments says.
pub(crate) struct LockupTerms {
    pub lockup: String,
    pub refund_height: u32,
}

/// The lockup and refund height of a Liquid HTLC, from its descriptor.
pub(crate) fn lockup_terms(htlc: &Htlc) -> Option<LockupTerms> {
    let (spec, outpoint) = HtlcSpec::of(htlc).ok()?;
    Some(LockupTerms {
        lockup: format!("{}:{}", outpoint.txid, outpoint.vout),
        refund_height: spec.refund_locktime,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    fn wallet(name: &str) -> LiquidWallet {
        let dir = std::env::temp_dir().join(format!("creme-liquid-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = super::super::store::open(&dir.join("creme.redb")).unwrap();
        LiquidWallet::open(Chain::testnet(), PHRASE, &dir.join("liquid"), db).unwrap()
    }

    #[test]
    fn same_phrase_same_keys() {
        let (a, b) = (wallet("a"), wallet("b"));
        assert_eq!(a.claim_target(), b.claim_target());
    }

    #[test]
    fn smallest_htlc_matches_cassis_liquid() {
        // A 394 vbyte claim at 0.1 sat/vbyte, and 15 sats of dust, as `cassis-liquid` has it.
        assert_eq!(wallet("min").min_lock_sats(), 40 + 15);
    }

    #[tokio::test]
    async fn refuses_addresses_of_another_chain() {
        let wallet = wallet("addr");
        let (ours, _) = wallet.address();
        assert!(wallet.recipient(&ours).is_ok());
        let dir = std::env::temp_dir().join(format!("creme-liquid-main-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = super::super::store::open(&dir.join("creme.redb")).unwrap();
        let mainnet =
            LiquidWallet::open(Chain::mainnet(), PHRASE, &dir.join("liquid"), db).unwrap();
        let (theirs, _) = mainnet.address();
        assert!(theirs.starts_with("lq1"));
        assert!(mainnet.recipient(&theirs).is_ok());
        assert!(wallet.recipient(&theirs).is_err());
        assert!(wallet.recipient("not an address").is_err());
    }
}
