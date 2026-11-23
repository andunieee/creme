//! Liquid addresses and payment links (`liquidnetwork:<address>?amount=0.0001&assetid=…`), as a
//! payer scans or pastes them.

use std::str::FromStr;

use lwk_wollet::elements::{Address, AssetId};

use super::Chain;

/// An address to pay, and what the link asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct PaymentRequest {
    pub address: String,
    pub amount_sat: Option<u64>,
    pub label: Option<String>,
}

/// An amount of bitcoin as a link writes it, `0.00012`, in sats.
fn btc_to_sats(text: &str) -> Option<u64> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    if fraction.len() > 8 || !(whole.chars().chain(fraction.chars())).all(|c| c.is_ascii_digit()) {
        return None;
    }
    let whole: u64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let fraction: u64 = format!("{fraction:0<8}").parse().ok()?;
    whole.checked_mul(100_000_000)?.checked_add(fraction)
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                match std::str::from_utf8(&bytes[i + 1..i + 3])
                    .ok()
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                {
                    Some(byte) => {
                        out.push(byte);
                        i += 3;
                        continue;
                    }
                    None => out.push(b'%'),
                }
            }
            b'+' => out.push(b' '),
            byte => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What `text` asks to be paid on `chain`: `None` if it is no address or payment link at all,
/// an error if it is one this wallet cannot pay (another chain, another asset).
pub fn parse(text: &str, chain: &Chain) -> Option<Result<PaymentRequest, String>> {
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    let scheme = ["liquidnetwork:", "liquidtestnet:"]
        .into_iter()
        .find(|s| lower.starts_with(s));
    let rest = scheme.map_or(text, |s| &text[s.len()..]);
    let (address, query) = rest.split_once('?').unwrap_or((rest, ""));
    let parsed = Address::from_str(address);
    if scheme.is_none() && parsed.is_err() {
        return None;
    }
    Some((|| {
        let address = parsed.map_err(|e| format!("not a Liquid address: {e}"))?;
        if address.params != chain.lwk.address_params() {
            return Err(format!("this address is not on {}", chain.name()));
        }
        let mut request = PaymentRequest {
            address: address.to_string(),
            amount_sat: None,
            label: None,
        };
        let mut asset = None;
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            match key {
                "amount" => {
                    request.amount_sat = Some(
                        btc_to_sats(value)
                            .ok_or_else(|| format!("the link asks for '{value}', not an amount"))?,
                    )
                }
                "label" | "message" if request.label.is_none() => {
                    request.label = Some(decode(value))
                }
                "assetid" => {
                    asset = Some(AssetId::from_str(value).map_err(|e| format!("asset: {e}"))?)
                }
                _ => {}
            }
        }
        if asset.is_some_and(|asset| asset != *chain.lwk.policy_asset()) {
            return Err(
                "the link asks for an asset other than L-BTC, which this wallet does not send"
                    .into(),
            );
        }
        Ok(request)
    })())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cassis_core::NetworkId;
    use lwk_wollet::Network;

    fn testnet() -> Chain {
        Chain {
            id: NetworkId("liquid::testnet".into()),
            lwk: Network::TestnetLiquid,
            esplora_url: String::new(),
        }
    }

    const ADDRESS: &str = "tlq1qqvyernlr77e8ap4we263gn47gqpzutg45dtl578820v6vhtppt6sl53uj80xxvfrjujg8qn7qtgfxuh23q807vvs0mdzdhuyd";

    #[test]
    fn reads_amounts() {
        assert_eq!(btc_to_sats("1"), Some(100_000_000));
        assert_eq!(btc_to_sats("0.00012"), Some(12_000));
        assert_eq!(btc_to_sats(".5"), Some(50_000_000));
        assert_eq!(btc_to_sats("0.000000001"), None);
        assert_eq!(btc_to_sats("-1"), None);
        assert_eq!(btc_to_sats("1e3"), None);
    }

    #[test]
    fn reads_bare_addresses_and_links() {
        let chain = testnet();
        let bare = parse(ADDRESS, &chain).unwrap().unwrap();
        assert_eq!(bare.address, ADDRESS);
        assert_eq!(bare.amount_sat, None);

        let policy = chain.lwk.policy_asset().to_string();
        let link =
            format!("liquidtestnet:{ADDRESS}?amount=0.0001&label=Two%20coffees&assetid={policy}");
        let request = parse(&link, &chain).unwrap().unwrap();
        assert_eq!(request.amount_sat, Some(10_000));
        assert_eq!(request.label.as_deref(), Some("Two coffees"));
    }

    #[test]
    fn refuses_other_assets_and_chains() {
        let chain = testnet();
        let usdt = format!(
            "liquidtestnet:{ADDRESS}?amount=1&assetid={}",
            "ab".repeat(32)
        );
        assert!(parse(&usdt, &chain).unwrap().is_err());

        let mainnet = Chain {
            id: NetworkId("liquid".into()),
            lwk: Network::Liquid,
            esplora_url: String::new(),
        };
        assert!(parse(ADDRESS, &mainnet).unwrap().is_err());
    }

    #[test]
    fn leaves_other_text_alone() {
        let chain = testnet();
        assert_eq!(parse("cop://abc", &chain), None);
        assert_eq!(parse("{\"invoice\":1}", &chain), None);
        assert!(parse("liquidtestnet:nonsense", &chain).unwrap().is_err());
    }
}
