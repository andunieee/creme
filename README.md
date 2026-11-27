# Crème

<img src="assets/logo.svg" width="96" align="right" alt="A bottle of crème de cassis">

A [Liquid](https://liquid.net) wallet for desktop and Android, built with [Freya](https://github.com/marc2332/freya) on [LWK](https://github.com/blockstream/lwk), whose main way to pay is [Cassis](https://github.com/andunieee/cassis) through the [Cassis Order Protocol](https://github.com/cassiscash/cassis_order_protocol) (COP).

- **Wallet**: the L-BTC balance, the coins that make it up as pills (confirmed, unconfirmed, change), the HTLCs locked for Cassis payments still waiting to be claimed or refunded, and the latest activity. Tapping a pill shows all there is to know of it.
- **Scan & pay**: scan or paste a Liquid address or `liquidnetwork:` link (it opens the send screen), a Cassis invoice, or a `cop://` address or web address that publishes one. An order is a hypereffect page the merchant streams; when it sends an invoice, the wallet shows its own payment screen for it, and when it offers money (a refund) the wallet makes an invoice for it.
- **Send**: L-BTC straight to an address, an amount or everything, with the fee shown before signing.
- **Receive**: a `cop://` link, as a QR code, to the wallet's own payment portal (a COP server it runs while it is open) that hands payers a Cassis invoice on Liquid, either for a set amount or for what the payer chooses; or a plain confidential Liquid address.
- **Activity**: chain transactions and Cassis payments, each by the icon of the service it was paid in (a merchant's logo, a friend's picture) when it gave one. The lockups, claims and refunds a Cassis payment made show inside it, with its route and the order it was paid in.
- One recovery phrase covers everything: the Liquid wallet (BIP84 under coin type 1776, SLIP-77 blinding) and the Cassis node's keys derive from it.
- **One network per build**: a binary is compiled for Liquid testnet or mainnet, never switched from inside the app. Each network gets its own data directory, so both builds can live on one machine or phone.

<p align="center">
  <img src="docs/screenshots/wallet-mobile.png" alt="The wallet screen, with the services" width="240">
  <img src="docs/screenshots/receive-mobile.png" alt="The receive screen, making a Cassis link for 10 USD on the keypad" width="240">
  <img src="docs/screenshots/order-mobile.png" alt="A pizza order page sent by a merchant" width="240">
</p>

<p align="center"><img src="docs/screenshots/receive-desktop.png" alt="The receive screen making a Cassis link on desktop" width="760"></p>

The screenshots are drawn from made-up data by `src/shots/`: `cargo test --lib readme_screenshots -- --ignored` draws them again.

## Install

Grab the file for your system from the [latest release](https://github.com/andunieee/creme/releases/latest), or use the commands below, which all download the latest one. They install the **mainnet** build; replace `mainnet` with `testnet` in the pattern for the Liquid testnet build.

<details>
<summary>Linux</summary>

**Debian / Ubuntu**, `.deb`:
```
curl -fL "$(curl -s https://api.github.com/repos/andunieee/creme/releases/latest | grep -o 'https://[^"]*linux-x86_64-mainnet[^"]*\.deb')" -o /tmp/creme.deb && sudo apt install /tmp/creme.deb
```

**Fedora / openSUSE**, `.rpm`:
```
curl -fL "$(curl -s https://api.github.com/repos/andunieee/creme/releases/latest | grep -o 'https://[^"]*linux-x86_64-mainnet[^"]*\.rpm')" -o /tmp/creme.rpm && sudo dnf install /tmp/creme.rpm
```

**AppImage**, saves it to `~/.local/bin`:
```
mkdir -p ~/.local/bin && curl -fL "$(curl -s https://api.github.com/repos/andunieee/creme/releases/latest | grep -o 'https://[^"]*linux-x86_64-mainnet[^"]*\.AppImage')" -o ~/.local/bin/creme.AppImage && chmod +x ~/.local/bin/creme.AppImage && ~/.local/bin/creme.AppImage
```
It needs FUSE (otherwise run it with `--appimage-extract-and-run`).

**Portable** (`.tar.gz`), unpacks it to `~/.local/lib/creme`, puts `creme` in `~/.local/bin`:
```
mkdir -p ~/.local/lib ~/.local/bin && curl -fL "$(curl -s https://api.github.com/repos/andunieee/creme/releases/latest | grep -o 'https://[^"]*linux-x86_64-mainnet[^"]*\.tar\.gz')" | tar -xz -C ~/.local/lib && ln -sf ~/.local/lib/creme/bin/creme ~/.local/bin/creme
```

The `.deb` installs as `creme`, the testnet one as `creme-testnet`, so both packages can be installed together.
</details>

<details>
<summary>Windows</summary>

**Manually**: download the `windows-x64-mainnet-setup-` `.msi` from the [releases page](https://github.com/andunieee/creme/releases) and run it. It installs for your user (no admin rights) and adds a Start menu entry and an uninstaller.

**One-liner** (PowerShell), does the same: downloads the installer and runs it.
```
$u=(irm https://api.github.com/repos/andunieee/creme/releases/latest).assets.browser_download_url -match 'windows-x64-mainnet-setup-v'; iwr $u -OutFile $env:TEMP\creme-setup.msi; Start-Process $env:TEMP\creme-setup.msi
```

**No installer** (PowerShell): downloads the `.zip` and unzips it to `%LOCALAPPDATA%`. No Start menu entry.
```
$u=((irm https://api.github.com/repos/andunieee/creme/releases/latest).assets.browser_download_url -match 'windows-x64-mainnet-v.*\.zip$')[0]; iwr $u -OutFile $env:TEMP\creme.zip; Expand-Archive -Force $env:TEMP\creme.zip $env:LOCALAPPDATA; & $env:LOCALAPPDATA\creme\creme.exe
```

The app is unsigned, so SmartScreen shows "Windows protected your PC": More info → Run anyway.
</details>

<details>
<summary>macOS</summary>

Apple Silicon only, and the app is unsigned.

**Manually**: open the `macos-arm64-mainnet` `.dmg` and drag Creme to Applications. On first launch right-click it and choose Open, or run `xattr -dr com.apple.quarantine /Applications/Creme.app`.

**One-liner** (Terminal), copies the app out of the `.dmg` into `/Applications` (a download made with `curl` is not quarantined, so it opens straight away):
```
curl -fL "$(curl -s https://api.github.com/repos/andunieee/creme/releases/latest | grep -o 'https://[^"]*macos-arm64-mainnet[^"]*\.dmg')" -o /tmp/creme.dmg && hdiutil attach -nobrowse -mountpoint /tmp/creme-dmg /tmp/creme.dmg && ditto /tmp/creme-dmg/Creme.app /Applications/Creme.app; hdiutil detach /tmp/creme-dmg
```
The testnet build is `Creme Testnet.app`.
</details>

<details>
<summary>Android</summary>

Android 7+, on a 64-bit ARM phone.

**Manually**: download the `.apk`, open it and allow installing from this source. The mainnet and testnet APKs have different package ids, so both can be installed at once.

**With adb**, on a phone connected over `adb`:
```
curl -fL "$(curl -s https://api.github.com/repos/andunieee/creme/releases/latest | grep -o 'https://[^"]*android-mainnet[^"]*\.apk')" -o /tmp/creme.apk && adb install /tmp/creme.apk
```
</details>

## Network builds

The network is a compile-time Cargo feature, not a setting:

```sh
cargo run                                          # Liquid testnet (default)
cargo run --no-default-features --features mainnet # Liquid mainnet
```

`cargo build`, the APK and every release package take the same feature flags. Settings only displays the network and the servers it talks to, which are fixed per network:

| | Mainnet | Testnet |
| --- | --- | --- |
| Sync ([waterfalls](https://github.com/RCasatta/waterfalls)) | `waterfalls.liquidwebwallet.org/liquid/api` | `waterfalls.liquidwebwallet.org/liquidtestnet/api` |
| Chain data (esplora) | `blockstream.info/liquid/api` | `liquid.network/liquidtestnet/api` |
| Default nostr relays | `nostr.wine` | `relay.primal.net`, `relay.ditto.pub`, `nos.lol`, `relay.damus.io` |

The relays Cassis routes are read from can be changed in Settings; "Defaults" brings back the ones above.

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
  shots/           the README screenshots, drawn headless from made-up data
assets/logo.svg    the logo
android/           Gradle project that wraps the Rust cdylib
packaging/         icons and the Linux/Windows/macOS packages
```

## Desktop

```sh
just desktop           # Liquid testnet
just desktop-mainnet   # Liquid mainnet
```

Data lives in `$CREME_HOME`, else `$XDG_DATA_HOME/creme`, else `~/.local/share/creme`; testnet in a `testnet` folder under it, with its own recovery phrase. Back up `cassis/config.toml`, or write down the recovery phrase in Settings.

## Android

Requirements: Android SDK with API 36, NDK r26, `cargo-ndk`, and the `aarch64-linux-android` / `x86_64-linux-android` Rust targets.

```sh
just android            # testnet, installed on every connected adb device
just android mainnet
just apk mainnet        # a release APK in android/app/build/outputs/apk/release
```

Gradle runs `cargo ndk ... build --lib --release` from the repo root before packaging. `-Pnetwork=mainnet` selects the network; the default is `testnet`, whose app id is `dev.creme.wallet.testnet`. `-PrustAbis=arm64-v8a,x86_64` also builds the emulator's ABI.

Local builds are signed with `~/android-release/signing.properties` when it exists, or `android/keystore.properties` if that one is preferred. Both `debug` and `release` are signed with it, so a local debug APK can update a release one. Without a keystore the debug key is used.

## Publishing

Pushing a `v*` tag runs [`.github/workflows/release.yml`](.github/workflows/release.yml), which builds every Linux, Windows, macOS and Android package for both networks and creates the GitHub release. The tag must match the `version` in `Cargo.toml`. Crème's sibling path dependencies (`cassis`, `hypereffect`, `freya-hypereffect`, `freya-cop`) are checked out on their default branches next to it, so push them first.

The Android jobs use the same release keystore as local builds. Add these repository secrets:

| Secret | What it is |
| --- | --- |
| `ANDROID_KEYSTORE_BASE64` | `base64 -w0 ~/android-release/release.jks` |
| `ANDROID_KEYSTORE_PASSWORD` | the keystore password |
| `ANDROID_KEY_ALIAS` | the key alias |
| `ANDROID_KEY_PASSWORD` | the key password |

Without them the APKs are signed with the runner's debug key.

## Tests

```sh
cargo test
# against the public Liquid testnet:
cargo test --lib -- --ignored --nocapture engine_smoke
```
