//! The screenshots of the README, drawn headless from made-up mainnet data:
//!
//! ```sh
//! cargo test --lib readme_screenshots -- --ignored
//! ```
//!
//! They are written to `docs/screenshots/`, each at a phone and a desktop size. The Cassis side
//! of the wallet is real, in a database of its own; its chain is made up, see
//! [`crate::engine::DemoChain`].

use std::{cell::RefCell, path::Path, rc::Rc, time::Duration};

use base64::Engine as _;
use freya::{prelude::*, router::*};
use freya_hypereffect::{ClientHost, SharedHost};

use crate::{
    app::{Route, wallet_theme},
    engine::{
        Chain, CoinView, Currency, DemoChain, Engine, TxKind, TxStatus, TxView, WalletCoins,
        store::{
            CassisDirection, CassisStatus, CassisTx, CassisTxHash, CopServer, CopServerUri,
            CopSession, CopSessionId, unix_now,
        },
    },
    screens::{DemoOrder, DemoReceive},
    state::{PendingFlow, PendingSend, Refresh, SelectedTx},
};

const PIZZA: &str = "Pizza Vesuvio";
const PIZZA_ENDPOINT: &str = "8c41f0e27a9b3d56c1e48f2a07b9d63e5f1a2c84b7e09d3f6a5c2b1e8d7f4a90";

/// The screens to draw; each is drawn at both sizes.
const SCENES: [(Route, &str); 3] = [
    (Route::Wallet, "wallet"),
    (Route::Receive, "receive"),
    (Route::Order, "order"),
];

/// Logical sizes, drawn at twice the pixels.
const SIZES: [(&str, f32, f32); 2] = [("mobile", 390., 844.), ("desktop", 1200., 800.)];
const SCALE: f64 = 2.;

#[test]
#[ignore = "writes the README screenshots"]
fn readme_screenshots() {
    let dir = std::env::temp_dir().join("creme-screenshots");
    let _ = std::fs::remove_dir_all(&dir);
    let engine = Engine::demo(&dir, Chain::mainnet(), chain()).unwrap();
    engine.set_currency(Currency::Usd).unwrap();
    fill(&engine);
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/screenshots");
    std::fs::create_dir_all(&out).unwrap();
    for (route, name) in SCENES {
        for (size, width, height) in SIZES {
            let engine = engine.clone();
            let route = route.clone();
            let app = move || shot(engine.clone(), route.clone());
            let (mut runner, _) = freya_testing::TestingRunner::new(
                app,
                Size2D::new(width * SCALE as f32, height * SCALE as f32),
                |_| {},
                SCALE,
            );
            runner.sync_and_update();
            // The engine answers on its own runtime, and images are decoded in the background.
            runner.poll(Duration::from_millis(50), Duration::from_millis(2000));
            runner.sync_and_update();
            runner.render_to_file(out.join(format!("{name}-{size}.png")));
        }
    }
}

fn shot(engine: Engine, route: Route) -> Element {
    use_init_theme(|| wallet_theme(true));
    let selected_tx = use_state(|| None::<String>);
    use_provide_context(move || SelectedTx(selected_tx));
    let flow = use_state(|| None);
    use_provide_context(move || PendingFlow(flow));
    let send = use_state(|| None);
    use_provide_context(move || PendingSend(send));
    let refresh = use_state(|| 0u64);
    use_provide_context(move || Refresh(refresh));
    use_provide_context(move || engine.clone());
    let host: SharedHost = use_hook(|| {
        let mut host = ClientHost::new(|_| {});
        host.receive(pizza_order_page().as_bytes());
        Rc::new(RefCell::new(host))
    });
    use_provide_context(move || DemoOrder {
        name: PIZZA.to_owned(),
        endpoint: PIZZA_ENDPOINT.to_owned(),
        host: host.clone(),
    });
    use_provide_context(move || DemoReceive {
        fiat: Some("10".to_owned()),
    });
    Router::<Route>::new(move || RouterConfig::default().with_initial_path(route.clone()))
        .into_element()
}

/// A hex id: made up, but the same every time for the same `seed`.
fn hex_id(seed: u8) -> String {
    (0..32u8)
        .map(|i| {
            format!(
                "{:02x}",
                i.wrapping_mul(37).wrapping_add(seed.wrapping_mul(91))
            )
        })
        .collect()
}

fn hours_ago(hours: u64) -> u64 {
    unix_now() - hours * 3600
}

/// The wallet's coins and chain transactions.
fn chain() -> DemoChain {
    let coin = |seed, amount_sat, change| CoinView {
        outpoint: format!("{}:0", hex_id(seed)),
        amount_sat,
        height: Some(3_412_000),
        address: String::new(),
        change,
        index: 0,
    };
    let coins = vec![
        coin(200, 1_000_000, false),
        coin(201, 250_000, false),
        coin(202, 62_480, true),
    ];
    let chain_tx = |seed, hours, kind, amount_sat, description: &str| TxView {
        id: format!("tx:{}", hex_id(seed)),
        kind,
        amount_sat,
        fee_sat: if kind == TxKind::Sent { 26 } else { 0 },
        description: description.to_owned(),
        payer_note: None,
        at: hours_ago(hours),
        status: TxStatus::Done,
        icon: None,
    };
    DemoChain {
        coins: WalletCoins {
            balance_sat: coins.iter().map(|c| c.amount_sat).sum(),
            coins,
            locked: Vec::new(),
            synced: true,
        },
        transactions: vec![
            chain_tx(3, 26, TxKind::Received, 250_000, "Liquid payment"),
            chain_tx(4, 49, TxKind::Sent, 40_000, "To lq1qq2xv…8f3kz9"),
            chain_tx(7, 170, TxKind::Received, 1_000_000, "Liquid payment"),
        ],
    }
}

/// A server the wallet opened flows with: who it said it was, and its icon.
struct Server {
    seed: u8,
    name: &'static str,
    icon: &'static [u8],
}

const SERVERS: [Server; 7] = [
    Server {
        seed: 1,
        name: PIZZA,
        icon: include_bytes!("pizza.png"),
    },
    // Friends' own wallets, whose links show their names and pictures.
    Server {
        seed: 2,
        name: "Liam Becker",
        icon: include_bytes!("liam.jpg"),
    },
    Server {
        seed: 3,
        name: "Sofia Marin",
        icon: include_bytes!("sofia.jpg"),
    },
    Server {
        seed: 4,
        name: "Lighthouse Coffee",
        icon: include_bytes!("lighthouse.png"),
    },
    Server {
        seed: 5,
        name: "Satoshi's Bookshop",
        icon: include_bytes!("bookshop.png"),
    },
    Server {
        seed: 6,
        name: "Relay Radio",
        icon: include_bytes!("radio.png"),
    },
    Server {
        seed: 7,
        name: "Alpine Rail",
        icon: include_bytes!("rail.png"),
    },
];

/// The Cassis payments, made in flows with [`SERVERS`], as the wallet keeps them.
fn fill(engine: &Engine) {
    let db = engine.db();
    for (i, server) in SERVERS.iter().enumerate() {
        let uri = format!("cop://{}", hex_id(server.seed.wrapping_add(150)));
        db.cop_servers()
            .upsert(&CopServer {
                uri: CopServerUri(uri.clone()),
                name: Some(server.name.to_owned()),
                icon_url: None,
                icon: Some(server.icon.to_vec()),
                single_use: false,
                pinned: false,
            })
            .unwrap();
        db.cop_sessions()
            .upsert(&CopSession {
                id: CopSessionId(hex_id(server.seed.wrapping_add(50))),
                uri,
                name: None,
                // The services show in the order of SERVERS.
                last_opened: hours_ago(i as u64),
            })
            .unwrap();
    }
    let paid = |server: u8, hours, amount_sat, description: &str| {
        let peer = SERVERS.iter().find(|s| s.seed == server).unwrap().name;
        db.cassis_txes()
            .upsert(&CassisTx {
                payment_hash: CassisTxHash(hex_id(server.wrapping_add(100))),
                direction: CassisDirection::Sent,
                amount_sat,
                fee_sat: 3,
                description: Some(description.to_owned()),
                invoice: None,
                peer: Some(peer.to_owned()),
                status: CassisStatus::Done,
                error: None,
                route: Vec::new(),
                failed_hop: None,
                hop_error: None,
                failed_hops: Vec::new(),
                cop_session: Some(CopSessionId(hex_id(server.wrapping_add(50)))),
                at: hours_ago(hours),
                expires_at: 0,
            })
            .unwrap();
    };
    paid(1, 1, 21_000, "2 pizzas, hot honey, San Pellegrino");
    paid(2, 3, 7_800, "Milkshake");
    paid(4, 5, 6_400, "2 flat whites, table 4");
    paid(3, 30, 120_000, "Concert tickets");
    paid(5, 73, 18_900, "The Bitcoin Standard, paperback");
    paid(6, 120, 3_000, "Listener support, November");
    paid(7, 240, 54_000, "Zürich → Chur, 2nd class");
}

fn png(bytes: &[u8]) -> String {
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

/// What Pizza Vesuvio's server streams for an order ready to be paid.
fn pizza_order_page() -> String {
    let logo = png(include_bytes!("pizza.png"));
    let mut lines = vec![format!(
        "metadata {}",
        hypereffect::json!({
            "name": PIZZA,
            "description": "Wood-fired pizza, delivered hot",
            "icon": logo,
        })
    )];
    let mut el = |body: hypereffect::Value| lines.push(format!("element {body}"));
    use hypereffect::json;
    el(json!({"id": "root", "type": "column"}));

    el(
        json!({"id": "delivery", "type": "notice", "parent": "root", "variant": "info",
        "title": "Delivery to Maya · Via Roma 12",
        "text": "Today, 19:45–20:00 · Order #1042"}),
    );

    el(json!({"id": "order", "type": "card", "parent": "root", "title": "Your order"}));

    el(json!({"id": "item-1", "type": "row", "parent": "order", "align": "center"}));
    el(json!({"id": "item-1-text", "type": "column", "parent": "item-1", "gap": "none"}));
    el(
        json!({"id": "item-1-name", "type": "text", "parent": "item-1-text", "variant": "h3",
        "text": "Margherita"}),
    );
    el(
        json!({"id": "item-1-detail", "type": "text", "parent": "item-1-text", "variant": "caption",
        "text": "Large · tomato, mozzarella, basil"}),
    );
    el(
        json!({"id": "item-1-price", "type": "badge", "parent": "item-1",
        "text": "7,500 sats"}),
    );

    el(json!({"id": "line-1", "type": "divider", "parent": "order"}));

    el(json!({"id": "item-2", "type": "row", "parent": "order", "align": "center"}));
    el(json!({"id": "item-2-text", "type": "column", "parent": "item-2", "gap": "none"}));
    el(
        json!({"id": "item-2-name", "type": "text", "parent": "item-2-text", "variant": "h3",
        "text": "Diavola"}),
    );
    el(
        json!({"id": "item-2-detail", "type": "text", "parent": "item-2-text", "variant": "caption",
        "text": "Large · tomato, spicy salami, chili"}),
    );
    el(
        json!({"id": "item-2-price", "type": "badge", "parent": "item-2",
        "text": "7,500 sats"}),
    );

    el(json!({"id": "line-2", "type": "divider", "parent": "order"}));

    el(json!({"id": "item-3", "type": "row", "parent": "order", "align": "center"}));
    el(json!({"id": "item-3-text", "type": "column", "parent": "item-3", "gap": "none"}));
    el(
        json!({"id": "item-3-name", "type": "text", "parent": "item-3-text", "variant": "h3",
        "text": "Extra topping"}),
    );
    el(
        json!({"id": "item-3-detail", "type": "text", "parent": "item-3-text", "variant": "caption",
        "text": "Hot honey"}),
    );
    el(
        json!({"id": "item-3-price", "type": "badge", "parent": "item-3",
        "text": "1,500 sats"}),
    );

    el(json!({"id": "line-3", "type": "divider", "parent": "order"}));

    el(json!({"id": "item-4", "type": "row", "parent": "order", "align": "center"}));
    el(json!({"id": "item-4-text", "type": "column", "parent": "item-4", "gap": "none"}));
    el(
        json!({"id": "item-4-name", "type": "text", "parent": "item-4-text", "variant": "h3",
        "text": "San Pellegrino"}),
    );
    el(
        json!({"id": "item-4-detail", "type": "text", "parent": "item-4-text", "variant": "caption",
        "text": "Beverage · 500 ml"}),
    );
    el(
        json!({"id": "item-4-price", "type": "badge", "parent": "item-4",
        "text": "4,500 sats"}),
    );

    el(json!({"id": "total", "type": "card", "parent": "root", "title": "Total"}));
    el(
        json!({"id": "total-price", "type": "text", "parent": "total", "variant": "h1",
        "text": "21,000 sats"}),
    );
    el(
        json!({"id": "total-note", "type": "text", "parent": "total", "variant": "caption",
        "text": "2 pizzas · 1 extra topping · 1 drink · delivery included"}),
    );

    el(json!({"id": "act", "type": "row", "parent": "root"}));
    el(
        json!({"id": "act-back", "type": "button", "parent": "act", "variant": "plain",
        "label": "Back to menu"}),
    );
    el(
        json!({"id": "act-pay", "type": "button", "parent": "act", "variant": "primary",
        "label": "Place order · 21,000 sats"}),
    );
    lines.join("\n") + "\n"
}
