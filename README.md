# Crème

<img src="assets/logo.svg" width="96" align="right" alt="A bottle of crème de cassis">

A [Liquid](https://liquid.net) wallet for desktop and Android, built with [Freya](https://github.com/marc2332/freya) on [LWK](https://github.com/blockstream/lwk), whose main way to pay is [Cassis](https://github.com/andunieee/cassis) through the [Cassis Order Protocol](https://github.com/cassiscash/cassis_order_protocol) (COP).

- **Wallet**: the L-BTC balance, the coins that make it up as pills (confirmed, unconfirmed, change), the HTLCs locked for Cassis payments still waiting to be claimed or refunded, and the latest activity. Tapping a pill shows all there is to know of it.
- **Scan & pay**: scan or paste a Liquid address or `liquidnetwork:` link (it opens the send screen), a Cassis invoice, or tap, scan or paste a `cop://` address or web address that publishes one. An order is a hypereffect page the merchant streams; when it sends an invoice, the wallet shows its own payment screen for it, and when it offers money (a refund) the wallet makes an invoice for it.
- **Send**: L-BTC straight to an address, an amount or everything, with the fee shown before signing.
- **Receive**: a `cop://` link, as a QR code, to the wallet's own payment portal (a COP server it runs while it is open) that hands payers a Cassis invoice on Liquid, either for a set amount or for what the payer chooses; or a plain confidential Liquid address.
- **Activity**: chain transactions and Cassis payments, each by the icon of the service it was paid in (a merchant's logo, a friend's picture) when it gave one. The lockups, claims and refunds a Cassis payment made show inside it, with its route and the order it was paid in.
- **One recovery phrase** covers everything: the Liquid wallet (BIP84 under coin type 1776, SLIP-77 blinding) and the Cassis node's keys derive from it.
- **One network per app**: separate mainnet and testnet builds, each with its own data and recovery phrase, so both can live side by side on the same machine or phone.

<p align="center">
  <img src="docs/screenshots/wallet-mobile.png" alt="The wallet screen on mobile, showing balance, services and recent payments" width="240">
  <img src="docs/screenshots/receive-mobile.png" alt="The receive screen on mobile, making a Cassis link for 10 USD on the keypad" width="240">
  <img src="docs/screenshots/order-mobile.png" alt="A pizza order page streamed by a merchant on mobile" width="240">
</p>

<p align="center">
  <img src="docs/screenshots/wallet-desktop.png" alt="The wallet screen on desktop" width="760">
</p>

<p align="center">
  <img src="docs/screenshots/receive-desktop.png" alt="The receive screen making a Cassis link on desktop" width="760">
</p>

<p align="center">
  <img src="docs/screenshots/order-desktop.png" alt="A pizza order page streamed by a merchant on desktop" width="760">
</p>

## Install

Grab the file for your system from the [latest release](https://github.com/andunieee/creme/releases/latest), or use the commands below, which all download the latest one. They install the **mainnet** build. Linux and Android also have a **testnet** build: replace `mainnet` with `testnet` in the pattern. Windows and macOS are mainnet only.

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
</details>

<details>
<summary>Android</summary>

Android 7+, on a 64-bit ARM phone.

**Zapstore**: install [Zapstore](https://zapstore.dev) and search for Crème. It lists the mainnet build and keeps it up to date.

**Manually**: download the `.apk`, open it and allow installing from this source. The mainnet and testnet APKs have different package ids, so both can be installed at once.

**With adb**, on a phone connected over `adb`:
```
curl -fL "$(curl -s https://api.github.com/repos/andunieee/creme/releases/latest | grep -o 'https://[^"]*android-mainnet[^"]*\.apk')" -o /tmp/creme.apk && adb install /tmp/creme.apk
```
</details>

## How Cassis payments work

There is one wallet. The Cassis node uses the Liquid wallet directly to fund and receive on Liquid: paying locks an HTLC from the wallet's own coins, and being paid claims the HTLC straight into it. An invoice on another network is paid over a Cassis route from Liquid.

Invoices the wallet issues are stateless and stored nowhere: what a payment needs comes back in the invoice's metadata, whose HMAC under a key of the wallet's is the preimage.
