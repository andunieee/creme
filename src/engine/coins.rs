//! The wallet's coins, as the screens show them: what it can spend, and what it locked in HTLCs
//! that are still waiting to be claimed or refunded.

use cassis_core::Htlc;
use lwk_wollet::Chain as AddressChain;

use super::{
    Engine,
    liquid::{BLOCK_TIME_SECS, SendAmount, SendPreview, lockup_terms},
    store::unix_now,
};

/// An unspent output of the wallet.
#[derive(Clone, Debug, PartialEq)]
pub struct CoinView {
    /// `txid:vout`.
    pub outpoint: String,
    pub amount_sat: u64,
    /// The block it was confirmed in, if it was.
    pub height: Option<u32>,
    pub address: String,
    /// Whether it is change from the wallet's own spend, rather than a payment to it.
    pub change: bool,
    /// The index of its address in its chain.
    pub index: u32,
}

/// An HTLC the wallet funded and is waiting on.
#[derive(Clone, Debug, PartialEq)]
pub struct LockedHtlcView {
    pub amount_sat: u64,
    /// `txid:vout` of the lockup.
    pub lockup: String,
    pub network: String,
    /// The hash it is locked to, which is also the id of the payment that funded it.
    pub payment_hash: String,
    /// The block from which it can be refunded.
    pub refund_height: u32,
    /// About when that is.
    pub refundable_at: u64,
}

/// Everything the wallet holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WalletCoins {
    pub balance_sat: u64,
    pub coins: Vec<CoinView>,
    pub locked: Vec<LockedHtlcView>,
    /// Whether the wallet was ever synced: before, it knows of no coins at all.
    pub synced: bool,
}

impl WalletCoins {
    /// What the wallet holds, spendable or locked.
    pub fn locked_sat(&self) -> u64 {
        self.locked.iter().map(|l| l.amount_sat).sum()
    }
}

impl Engine {
    pub async fn balance(&self) -> Result<u64, String> {
        let engine = self.clone();
        self.run(async move { Ok(engine.0.wallet.balance_sat()) })
            .await
    }

    /// The coins of the wallet, biggest first, and its pending HTLCs, first refundable first.
    pub async fn coins(&self) -> Result<WalletCoins, String> {
        #[cfg(test)]
        if let Some(demo) = &self.0.demo {
            return Ok(demo.coins.clone());
        }
        let engine = self.clone();
        self.run(async move {
            let wallet = &engine.0.wallet;
            let mut coins: Vec<CoinView> = wallet
                .utxos()
                .into_iter()
                .map(|u| CoinView {
                    outpoint: format!("{}:{}", u.outpoint.txid, u.outpoint.vout),
                    amount_sat: u.unblinded.value,
                    height: u.height,
                    address: u.address.to_string(),
                    change: u.ext_int == AddressChain::Internal,
                    index: u.wildcard_index,
                })
                .collect();
            coins.sort_by_key(|c| std::cmp::Reverse(c.amount_sat));
            Ok(WalletCoins {
                balance_sat: wallet.balance_sat(),
                coins,
                locked: engine.locked_htlcs(|_| true).await?,
                synced: wallet.synced(),
            })
        })
        .await
    }

    /// The HTLCs the node funded and is waiting on, of the payments `keep` takes by their hash.
    /// They left the wallet when they were locked, so only the node knows of them.
    pub(crate) async fn locked_htlcs(
        &self,
        keep: impl Fn(&str) -> bool,
    ) -> Result<Vec<LockedHtlcView>, String> {
        let payments = self
            .0
            .node
            .db()
            .pending_payments()
            .all()
            .map_err(|e| e.to_string())?;
        let tip = self.0.wallet.synced_height();
        let mut locked = Vec::new();
        for payment in payments {
            let Ok(htlc) = Htlc::try_from(&payment.htlc) else {
                continue;
            };
            let payment_hash = htlc.payment_hash.to_string();
            let Some(terms) = lockup_terms(&htlc).filter(|_| keep(&payment_hash)) else {
                continue;
            };
            let blocks = u64::from(terms.refund_height.saturating_sub(tip));
            locked.push(LockedHtlcView {
                amount_sat: htlc.amount_msat.div_ceil(1000),
                lockup: terms.lockup,
                network: payment.network.clone(),
                payment_hash,
                refund_height: terms.refund_height,
                // Before a first sync the tip is not known; the expiry is close enough.
                refundable_at: if tip == 0 {
                    htlc.expiry
                } else {
                    unix_now() + blocks * BLOCK_TIME_SECS
                },
            });
        }
        locked.sort_by_key(|l| l.refund_height);
        Ok(locked)
    }

    /// The address to receive at: the first one not paid to yet, and its index.
    pub async fn address(&self) -> Result<(String, u32), String> {
        let engine = self.clone();
        self.run(async move { Ok(engine.0.wallet.address()) }).await
    }

    /// What sending `amount` to `address` would cost.
    pub async fn preview_send(
        &self,
        address: &str,
        amount: SendAmount,
    ) -> Result<SendPreview, String> {
        let (engine, address) = (self.clone(), address.to_owned());
        self.run(async move { engine.0.wallet.preview_send(&address, amount).await })
            .await
    }

    /// Send `amount` to `address`. Returns the txid.
    pub async fn send(&self, address: &str, amount: SendAmount) -> Result<String, String> {
        let (engine, address) = (self.clone(), address.to_owned());
        self.run(async move {
            let txid = engine.0.wallet.send(&address, amount).await?;
            engine.changed();
            Ok(txid)
        })
        .await
    }
}
