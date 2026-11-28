//! The coins of the wallet and the HTLCs it locked, as pills that wrap, each opening to what
//! there is to know of it.

use std::{cell::RefCell, collections::HashSet, rc::Rc};

use freya::{animation::*, icons::lucide, prelude::*, router::RouterContext};

use crate::{
    app::Route,
    engine::{CoinView, LockedHtlcView},
    fmt,
    motion::{Appear, STAGGER_MS, back_out, time, use_still},
    state::SelectedTx,
    ui::*,
};

/// A pill: a mark, the amount, then `note` smaller. `open` marks the one whose details show.
fn coin_pill(
    mark: impl Into<Element>,
    text: String,
    note: Option<String>,
    open: bool,
    tint: Color,
) -> Rect {
    let colors = palette();
    rect()
        .horizontal()
        .spacing(7.)
        .cross_align(Alignment::center())
        .padding((7., 12., 7., 8.))
        .corner_radius(14.)
        .background(if open {
            tint.with_a(46)
        } else {
            colors.surface_secondary
        })
        .border(
            Border::new()
                .fill(if open { tint } else { colors.border })
                .width(1.)
                .alignment(BorderAlignment::Inner),
        )
        .cursor(CursorIcon::Pointer)
        .child(mark)
        .child(
            label()
                .font_size(14.)
                .font_weight(FontWeight::BOLD)
                .max_lines(1)
                .text(text),
        )
        .maybe_child(note.map(|note| {
            label()
                .font_size(12.)
                .color(colors.text_secondary)
                .max_lines(1)
                .text(note)
        }))
}

/// A drop of `color`, confirmed or not.
fn drop_mark(color: Color, glyph: Bytes) -> Rect {
    drop_mark_moving(color, glyph, 1., 0.)
}

/// [`drop_mark`], its glyph `scale`d and a ring of `glow` around it.
fn drop_mark_moving(color: Color, glyph: Bytes, scale: f32, glow: f32) -> Rect {
    rect()
        .width(Size::px(22.))
        .height(Size::px(22.))
        .corner_radius(11.)
        .center()
        .background(color.with_a(40))
        .shadow(
            Shadow::new()
                .spread(4. * glow)
                .color(color.with_af32(0.45 * glow)),
        )
        .child(rect().scale(scale).child(icon(glyph, 13., color)))
}

/// The drop of a coin, which pops and glows once as the coin gets confirmed.
#[derive(PartialEq)]
struct CoinMark {
    color: Color,
    glyph: Bytes,
    confirmed: bool,
}

impl Component for CoinMark {
    fn render(&self) -> impl IntoElement {
        let still = use_still();
        let pop = use_animation_with_dependencies(&self.confirmed, move |conf, _| {
            conf.on_creation(OnCreation::Finish);
            conf.on_change(OnChange::Rerun);
            AnimNum::new(0., 1.).time(time(still, 700))
        });
        let t = pop.get().value();
        drop_mark_moving(
            self.color,
            self.glyph.clone(),
            0.3 + 0.7 * back_out(t / 0.6),
            (t * std::f32::consts::PI).sin(),
        )
    }
}

/// Whether `coin` is confirmed, its block opening `explorer`, and how it came.
fn coin_state(coin: &CoinView, explorer: String) -> Rect {
    let colors = palette();
    let came_as = if coin.change {
        format!("Change, address #{}", coin.index)
    } else {
        format!("Payment, address #{}", coin.index)
    };
    let confirmation = match coin.height {
        Some(height) => rect()
            .horizontal()
            .child(label().font_size(14.).text("Confirmed in block "))
            .child(
                rect()
                    .cursor(CursorIcon::Pointer)
                    .on_press(move |_| open_url(explorer.clone()))
                    .child(
                        label()
                            .font_size(14.)
                            .font_weight(FontWeight::BOLD)
                            .color(ACCENT)
                            .text(fmt::group_thousands(height.into())),
                    ),
            ),
        None => rect().child(label().font_size(14.).text("Unconfirmed")),
    };
    rect()
        .horizontal()
        .width(Size::fill())
        .padding((11., 0.))
        .spacing(12.)
        .cross_align(Alignment::center())
        .child(
            label()
                .font_size(14.)
                .color(colors.text_secondary)
                .text("State"),
        )
        .child(
            rect()
                .width(Size::flex(1.))
                .spacing(2.)
                .cross_align(Alignment::end())
                .child(confirmation)
                .child(
                    label()
                        .font_size(12.)
                        .color(colors.text_secondary)
                        .text(came_as),
                ),
        )
}

/// Pills side by side, wrapping onto the next line at the edge.
fn pills(children: Vec<Element>) -> Rect {
    rect()
        .horizontal()
        .width(Size::fill())
        .content(Content::wrap_spacing(8.))
        .spacing(8.)
        .children(children)
}

/// The unspent outputs of the wallet. With `intro`, they come in one after the other; later
/// ones come in as they arrive.
#[derive(PartialEq)]
pub struct CoinPills {
    pub coins: Vec<CoinView>,
    pub intro: bool,
}

impl Component for CoinPills {
    fn render(&self) -> impl IntoElement {
        // By outpoint, so the open one stays open when the list is loaded again.
        let mut open = use_state(|| None::<String>);
        let engine = use_engine();
        // The coins shown before, none until the first ones are.
        let known = use_hook(|| Rc::new(RefCell::new(None::<HashSet<String>>)));
        let first = known.borrow().is_none();
        let intro = self.intro;
        let current = open.read().clone();
        let details = self
            .coins
            .iter()
            .find(|c| Some(&c.outpoint) == current.as_ref())
            .map(|c| {
                card(vec![
                    kv_row("Amount", fmt::sats(c.amount_sat)),
                    coin_state(c, engine.explorer_output_url(&c.outpoint)),
                ])
            });

        let shown = pills(
            self.coins
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let outpoint = c.outpoint.clone();
                    let (color, glyph) = match (c.height, c.change) {
                        (None, _) => (PENDING, lucide::hourglass()),
                        (Some(_), true) => (CASSIS_BRIGHT, lucide::refresh_cw()),
                        (Some(_), false) => (ACCENT, lucide::droplet()),
                    };
                    let fresh = !known
                        .borrow()
                        .as_ref()
                        .is_some_and(|known| known.contains(&c.outpoint));
                    let pill = coin_pill(
                        CoinMark {
                            color,
                            glyph,
                            confirmed: c.height.is_some(),
                        },
                        fmt::sats(c.amount_sat),
                        None,
                        current.as_ref() == Some(&c.outpoint),
                        color,
                    )
                    .on_press(move |_| {
                        let next =
                            (open.read().as_ref() != Some(&outpoint)).then(|| outpoint.clone());
                        open.set(next);
                    });
                    rect()
                        .key(c.outpoint.clone())
                        .child(Appear {
                            child: pill.into_element(),
                            run: if first { intro } else { fresh },
                            delay: if first { i as u64 * STAGGER_MS } else { 0 },
                            fill: false,
                        })
                        .into_element()
                })
                .collect(),
        );
        *known.borrow_mut() = Some(self.coins.iter().map(|c| c.outpoint.clone()).collect());

        rect()
            .width(Size::fill())
            .spacing(10.)
            .child(heading("Coins"))
            .child(shown)
            .maybe_child(details)
    }
}

/// HTLCs the wallet funded, waiting to be claimed or refunded. With `link`, the details of one
/// lead to the payment that locked it.
#[derive(PartialEq)]
pub struct LockedPills {
    pub htlcs: Vec<LockedHtlcView>,
    pub link: bool,
}

impl Component for LockedPills {
    fn render(&self) -> impl IntoElement {
        // By lockup outpoint, which no two share.
        let mut open = use_state(|| None::<String>);
        let selected_tx = use_consume::<SelectedTx>().0;
        let current = open.read().clone();
        let link = self.link;
        let details = self
            .htlcs
            .iter()
            .find(|h| Some(&h.lockup) == current.as_ref())
            .map(|h| {
                let hash = h.payment_hash.clone();
                rect()
                    .width(Size::fill())
                    .spacing(8.)
                    .child(card(vec![
                        kv_row("Amount", fmt::sats(h.amount_sat)),
                        kv_row("Network", h.network.clone()),
                        kv_row(
                            "Refundable",
                            format!(
                                "Block {} (~{})",
                                fmt::group_thousands(h.refund_height.into()),
                                fmt::relative(h.refundable_at)
                            ),
                        ),
                        field("Payment hash", h.payment_hash.clone()),
                        field("Lockup", h.lockup.clone()),
                    ]))
                    .maybe(link, |el| {
                        el.child(wide_button("View payment").outline().on_press({
                            let mut selected_tx = selected_tx;
                            move |_| {
                                selected_tx.set(Some(hash.clone()));
                                let _ = RouterContext::get().push(Route::Transaction);
                            }
                        }))
                    })
            });

        rect()
            .width(Size::fill())
            .spacing(10.)
            .child(heading("Locked in HTLCs"))
            .child(pills(
                self.htlcs
                    .iter()
                    .map(|h| {
                        let lockup = h.lockup.clone();
                        coin_pill(
                            drop_mark(CASSIS_BRIGHT, lucide::lock()),
                            fmt::sats(h.amount_sat),
                            Some(fmt::relative(h.refundable_at)),
                            current.as_ref() == Some(&h.lockup),
                            CASSIS_BRIGHT,
                        )
                        .key(lockup.clone())
                        .on_press(move |_| {
                            let next =
                                (open.read().as_ref() != Some(&lockup)).then(|| lockup.clone());
                            open.set(next);
                        })
                        .into_element()
                    })
                    .collect(),
            ))
            .maybe_child(details)
    }
}
