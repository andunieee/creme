use std::{cmp::Ordering, f32::consts::PI};

use freya::{animation::*, icons::lucide, prelude::*};

use crate::{
    app::{Route, go},
    engine::WalletCoins,
    fmt,
    motion::{Bottle, ease_out, span, time, use_intro, use_still},
    screens::{CoinPills, LockedPills, Services},
    ui::*,
};

/// How many transactions the wallet screen shows.
const RECENT: usize = 4;

/// The home screen: the balance, the services, the coins that make it up and the latest
/// activity.
#[derive(PartialEq)]
pub struct WalletScreen;

impl Component for WalletScreen {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let refresh = use_refresh();
        let mut syncing = use_state(|| false);
        let intro = use_intro();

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
        // The first sync fills the bottle.
        let busy = syncing() || held.as_ref().is_some_and(|held| !held.synced);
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
            .child(Bottle { size: 34., busy })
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
                    .child(Services { intro })
                    .maybe_child(error.map(|e| notice(e, NEGATIVE)))
                    .maybe_child(
                        held.as_ref()
                            .filter(|held| !held.coins.is_empty() || !held.locked.is_empty())
                            .map(|held| {
                                rect()
                                    .width(Size::fill())
                                    .spacing(22.)
                                    .maybe(!held.coins.is_empty(), |el| {
                                        el.child(CoinPills {
                                            coins: held.coins.clone(),
                                            intro,
                                        })
                                    })
                                    .maybe(!held.locked.is_empty(), |el| {
                                        el.child(LockedPills {
                                            htlcs: held.locked.clone(),
                                            link: true,
                                        })
                                    })
                            }),
                    )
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
                                    empty_state("No activity yet").into_element()
                                }
                                (_, Some(list)) => rect()
                                    .width(Size::fill())
                                    .padding((2., 16.))
                                    .corner_radius(20.)
                                    .background(colors.surface_secondary)
                                    .child(tx_list(&list[..list.len().min(RECENT)], intro))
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
        // Before the first load, or the first sync, the wallet knows of no coins: zero would be
        // a guess.
        let known = self.coins.as_ref().is_some_and(|c| c.synced);

        // A new balance counts to itself from the one before, unless it is the first one loaded.
        let still = use_still();
        let mut change = use_state(|| None::<(u64, u64)>);
        let loaded = self.coins.as_ref().map(|c| c.balance_sat);
        let counter = use_animation_with_dependencies(&loaded, move |conf, loaded| {
            conf.on_creation(OnCreation::Finish);
            conf.on_change(OnChange::Rerun);
            if let Some(to) = *loaded {
                let from = change.peek().map_or(to, |(_, last)| last);
                change.set(Some((from, to)));
            }
            AnimNum::new(0., 1.).time(time(still, 1400))
        });
        let t = counter.get().value();
        let (from, to) = change.peek().unwrap_or((balance, balance));
        let count = ease_out(span(t, 0., 0.5)) as f64;
        let shown = (from as f64 + (to as f64 - from as f64) * count).round() as u64;
        // The unit flashes teal for money in, rose for money out, then fades back.
        let flash = 1. - span(t, 0.35, 0.8);
        let unit = match to.cmp(&from) {
            Ordering::Greater => mix(soft, ACCENT_LIGHT, flash),
            Ordering::Less => mix(soft, NEGATIVE, flash),
            Ordering::Equal => soft,
        };

        rect()
            .width(Size::fill())
            .padding(22.)
            .spacing(16.)
            .corner_radius(28.)
            .overflow(Overflow::Clip)
            .background(colors.primary)
            .shadow(
                Shadow::new()
                    .y(10.)
                    .blur(30.)
                    .color(colors.primary.with_a(100)),
            )
            // Money coming in ripples out from the drop.
            .maybe(to > from && t < 1., |el| {
                el.child(ripple(span(t, 0., 1.)))
                    .child(ripple(span(t, 0.18, 1.)))
            })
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
            .child(if known {
                amount_tinted(shown, 42., white, unit)
            } else {
                rect().child(
                    label()
                        .font_size(42.)
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .color(white)
                        .text("Loading…"),
                )
            })
            .child(
                rect()
                    .horizontal()
                    .spacing(8.)
                    .cross_align(Alignment::center())
                    .maybe(known, |el| {
                        el.child(icon(lucide::droplet(), 14., ACCENT_LIGHT)).child(
                            label()
                                .font_size(13.)
                                .color(soft)
                                .text(format!("{:.8} L-BTC", shown as f64 / 1e8)),
                        )
                    })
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

/// Where the drop on the balance card is, from the bottom left corner inside its padding.
const DROP: (f32, f32) = (7., 8.);

/// A ring spreading from the drop on the balance card, `t` of the way out.
fn ripple(t: f32) -> Rect {
    let radius = 8. + ease_out(t) * 420.;
    let alpha = (1. - t) * (t * PI * 4.).min(1.);
    rect()
        .position(
            Position::new_absolute()
                .left(DROP.0 - radius)
                .bottom(DROP.1 - radius),
        )
        .width(Size::px(radius * 2.))
        .height(Size::px(radius * 2.))
        .corner_radius(radius)
        .background(ACCENT_LIGHT.with_af32(alpha * 0.08))
        .border(
            Border::new()
                .fill(ACCENT_LIGHT.with_af32(alpha * 0.5))
                .width(2.)
                .alignment(BorderAlignment::Inner),
        )
}

/// `a` turned `t` of the way into `b`.
fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0., 1.);
    let channel = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color::from_argb(
        channel(a.a(), b.a()),
        channel(a.r(), b.r()),
        channel(a.g(), b.g()),
        channel(a.b(), b.b()),
    )
}
