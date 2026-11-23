# Crème

<img src="assets/logo.svg" width="96" align="right" alt="A bottle of crème de cassis">

A [Liquid](https://liquid.net) wallet for desktop and Android, built with [Freya](https://github.com/marc2332/freya) on [LWK](https://github.com/blockstream/lwk), whose main way to pay is [Cassis](https://github.com/andunieee/cassis) through the [Cassis Order Protocol](https://github.com/cassiscash/cassis_order_protocol) (COP).

- **Wallet**: the L-BTC balance, the coins that make it up as pills (confirmed, unconfirmed, change), the HTLCs locked for Cassis payments still waiting to be claimed or refunded, and the latest activity. Tapping a pill shows all there is to know of it.
- **Scan & pay**: scan or paste a Liquid address or `liquidnetwork:` link (it opens the send screen), a Cassis invoice, or a `cop://` address or web address that publishes one. An order is a hypereffect page the merchant streams; when it sends an invoice, the wallet shows its own payment screen for it, and when it offers money (a refund) the wallet makes an invoice for it.
- **Send**: L-BTC straight to an address, an amount or everything, with the fee shown before signing.
- **Receive**: a `cop://` link, as a QR code, to the wallet's own payment portal (a COP server it runs while it is open) that hands payers a Cassis invoice on Liquid, either for a set amount or for what the payer chooses; or a plain confidential Liquid address.
- **Activity**: chain transactions and Cassis payments. The lockups, claims and refunds a Cassis payment made show inside it, with its route and the order it was paid in.
- One recovery phrase covers everything: the Liquid wallet (BIP84 under coin type 1776, SLIP-77 blinding) and the Cassis node's keys derive from it.

## How Cassis payments work here

There is one wallet. The Cassis node (`cassis-wallet`'s `Node`) is given the LWK wallet as its funder and receiver on `liquid`: paying locks an HTLC from the wallet's own coins, and being paid claims the HTLC straight into it. The HTLCs are `cassis-liquid`'s (`HtlcSpec`: P2WSH, explicit L-BTC, non-RBF lockups, 0-conf coverage checked on mainnet), and the claim key sits at the same path, so routers and payees running the `cassis-liquid` adapter see what they expect. An invoice on another network is paid over a route from Liquid.

Invoices the wallet issues are kept nowhere: what a payment needs comes back in the invoice's metadata, whose HMAC under a key of the wallet's is the preimage (see `src/engine/invoice.rs`).

## Layout

```
src/
  engine/          the wallet without a UI
    liquid.rs        LWK wallet: sync, coins, sends, and the HTLC funder/receiver of the node
    cassis.rs        pay an invoice, answer an invoicerequest, settle the records
    invoice.rs       stateless invoices and the preimage releaser
    portal.rs        the COP server the receive links point to
    coins.rs         balance, coins and locked HTLCs, as the screens show them
    transactions.rs  the activity lists
    uri.rs           Liquid addresses and payment links
    store.rs         orangedb: Cassis payments, their chain transactions, COP sessions, settings
  app.rs           theme, routes, the dock (or sidebar on wide windows)
  screens/         wallet, coins, send, pay (scan), order, receive, transactions, transaction, settings
  ui.rs            shared widgets and the palette
assets/logo.svg    the logo
```

## Desktop

```sh
cargo run                         # Liquid mainnet
CREME_NETWORK=testnet cargo run   # Liquid testnet
```

Data lives in `$CREME_HOME`, else `$XDG_DATA_HOME/creme`, else `~/.local/share/creme`; testnet in a `testnet` folder under it, with its own recovery phrase. `$CREME_ESPLORA_URL` replaces the public esplora (Blockstream's for mainnet, liquid.network's for testnet). Back up `cassis/config.toml`, or write down the recovery phrase in Settings.

## Android

Requirements: Android SDK with API 36, NDK r26, `cargo-ndk`, and the `aarch64-linux-android` / `x86_64-linux-android` Rust targets.

```sh
just android
```

## Tests

```sh
cargo test
# against the public Liquid testnet esplora:
cargo test --lib -- --ignored --nocapture engine_smoke
```
