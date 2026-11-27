use freya::{icons::lucide, prelude::*, router::RouterContext};

use crate::{
    app::{Route, go},
    engine::WalletCoins,
    fmt,
    screens::{CoinPills, LockedPills},
    ui::*,
};

/// How many transactions the wallet screen shows.
const RECENT: usize = 4;

/// The home screen: the balance, what can be done with it, the coins that make it up and the
/// latest activity.
#[derive(PartialEq)]
pub struct WalletScreen;

impl Component for WalletScreen {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let refresh = use_refresh();
        let mut syncing = use_state(|| false);

        // The last coins loaded, kept while they load again so what shows them stays mounted.
        let mut last_held = use_state(|| None);
        let coins = use_future({
            let engine = engine.clone();
            move || {
                let _ = refresh();
                let engine = engine.clone();
                async move {
                    let held = engine.coins().await;
                    if let Ok(held) = &held {
                        last_held.set(Some(held.clone()));
                    }
                    held
                }
            }
        });
        let mut last_recent = use_state(|| None);
        let recent = use_future({
            let engine = engine.clone();
            move || {
                let _ = refresh();
                let engine = engine.clone();
                async move {
                    let list = engine.transactions().await;
                    if let Ok(list) = &list {
                        last_recent.set(Some(list.clone()));
                    }
                    list
                }
            }
        });

        let sync = {
            let engine = engine.clone();
            move |_| {
                if syncing() {
                    return;
                }
                syncing.set(true);
                let engine = engine.clone();
                spawn(async move {
                    let _ = engine.sync().await;
                    bump(refresh);
                    syncing.set(false);
                });
            }
        };

        let held = last_held.read().clone();
        let error = match &*coins.state().read() {
            FutureState::Fulfilled(Err(e)) => Some(e.clone()),
            _ => engine.sync_error(),
        };

        let colors = palette();
        let header = rect()
            .horizontal()
            .width(Size::fill())
            .content(Content::flex())
            .padding((16., 20., 8., 20.))
            .spacing(10.)
            .cross_align(Alignment::center())
            .child(logo(34.))
            .child(
                label()
                    .width(Size::flex(1.))
                    .font_size(24.)
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text("Crème"),
            )
            .child(pill(
                engine.chain().name(),
                if engine.chain().is_mainnet() {
                    ACCENT
                } else {
                    PENDING
                },
            ));

        ScrollView::new()
            .width(Size::fill())
            .height(Size::fill())
            .child(header)
            .child(
                rect()
                    .width(Size::fill())
                    .padding((8., 16., 24., 16.))
                    .spacing(22.)
                    .child(BalanceCard {
                        coins: held.clone(),
                        syncing: syncing(),
                        on_sync: EventHandler::new(sync),
                    })
                    .child(
                        rect()
                            .horizontal()
                            .width(Size::fill())
                            .content(Content::flex())
                            .child(round_action(
                                lucide::arrow_up_right(),
                                "Send",
                                false,
                                |_| {
                                    let _ = RouterContext::get().push(Route::Send);
                                },
                            ))
                            .child(round_action(lucide::scan_line(), "Scan", true, |_| {
                                go(Route::Pay)
                            }))
                            .child(round_action(
                                lucide::arrow_down_left(),
                                "Receive",
                                false,
                                |_| go(Route::Receive),
                            )),
                    )
                    .maybe_child(error.map(|e| notice(e, NEGATIVE)))
                    .maybe_child(held.as_ref().map(|held| {
                        rect()
                            .width(Size::fill())
                            .spacing(22.)
                            .child(CoinPills {
                                coins: held.coins.clone(),
                            })
                            .maybe(!held.locked.is_empty(), |el| {
                                el.child(LockedPills {
                                    htlcs: held.locked.clone(),
                                    link: true,
                                })
                            })
                    }))
                    .child(
                        rect()
                            .width(Size::fill())
                            .spacing(10.)
                            .child(
                                rect()
                                    .horizontal()
                                    .width(Size::fill())
                                    .content(Content::flex())
                                    .cross_align(Alignment::center())
                                    .child(rect().width(Size::flex(1.)).child(heading("Latest")))
                                    .child(
                                        label()
                                            .font_size(13.)
                                            .color(ACCENT)
                                            .text("All activity")
                                            .on_press(|_| go(Route::Transactions)),
                                    ),
                            )
                            .child(match (&*recent.state().read(), &*last_recent.read()) {
                                (FutureState::Fulfilled(Err(e)), _) => {
                                    notice(e.clone(), NEGATIVE).into_element()
                                }
                                (_, Some(list)) if list.is_empty() => {
                                    empty_state("Nothing yet. Receive some L-BTC to start.")
                                        .into_element()
                                }
                                (_, Some(list)) => rect()
                                    .width(Size::fill())
                                    .padding((2., 16.))
                                    .corner_radius(20.)
                                    .background(colors.surface_secondary)
                                    .child(tx_list(&list[..list.len().min(RECENT)]))
                                    .into_element(),
                                _ => loading().into_element(),
                            }),
                    ),
            )
    }
}

/// The balance on a cassis card.
#[derive(PartialEq)]
struct BalanceCard {
    coins: Option<WalletCoins>,
    syncing: bool,
    on_sync: EventHandler<Event<PressEventData>>,
}

impl Component for BalanceCard {
    fn render(&self) -> impl IntoElement {
        let colors = palette();
        let white = Color::WHITE;
        let soft = Color::WHITE.with_a(190);
        let (balance, locked, synced, count) = match &self.coins {
            Some(c) => (c.balance_sat, c.locked_sat(), c.synced, c.coins.len()),
            None => (0, 0, false, 0),
        };
        let status = if self.syncing {
            "Syncing…".to_owned()
        } else if !synced {
            "Not synced yet".to_owned()
        } else {
            format!("{count} coin{}", if count == 1 { "" } else { "s" })
        };
        let on_sync = self.on_sync.clone();

        rect()
            .width(Size::fill())
            .padding(22.)
            .spacing(16.)
            .corner_radius(28.)
            .background(colors.primary)
            .shadow(
                Shadow::new()
                    .y(10.)
                    .blur(30.)
                    .color(colors.primary.with_a(100)),
            )
            .child(
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .content(Content::flex())
                    .cross_align(Alignment::center())
                    .child(
                        label()
                            .width(Size::flex(1.))
                            .font_size(13.)
                            .font_weight(FontWeight::BOLD)
                            .color(soft)
                            .text("L-BTC BALANCE"),
                    )
                    .child(
                        rect()
                            .horizontal()
                            .spacing(6.)
                            .padding((5., 10.))
                            .corner_radius(99.)
                            .background(Color::WHITE.with_a(28))
                            .cross_align(Alignment::center())
                            .cursor(CursorIcon::Pointer)
                            .on_press(move |e| on_sync.call(e))
                            .child(icon(lucide::refresh_cw(), 13., white))
                            .child(label().font_size(12.).color(white).text(status)),
                    ),
            )
            .child(amount(balance, 42., white))
            .child(
                rect()
                    .horizontal()
                    .spacing(8.)
                    .cross_align(Alignment::center())
                    .child(icon(lucide::droplet(), 14., ACCENT_LIGHT))
                    .child(
                        label()
                            .font_size(13.)
                            .color(soft)
                            .text(format!("{:.8} L-BTC", balance as f64 / 1e8)),
                    )
                    .maybe(locked > 0, |el| {
                        el.child(icon(lucide::lock(), 14., ACCENT_LIGHT)).child(
                            label()
                                .font_size(13.)
                                .color(soft)
                                .text(format!("{} in HTLCs", fmt::sats(locked))),
                        )
                    }),
            )
    }
}
