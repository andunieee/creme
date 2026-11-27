//! The coins of the wallet and the HTLCs it locked, as pills that wrap, each opening to what
//! there is to know of it.

use freya::{icons::lucide, prelude::*, router::RouterContext};

use crate::{
    app::Route,
    engine::{CoinView, LockedHtlcView},
    fmt,
    state::SelectedTx,
    ui::*,
};

/// A pill: a mark, the amount, then `note` smaller. `open` marks the one whose details show.
fn coin_pill(mark: Rect, text: String, note: Option<String>, open: bool, tint: Color) -> Rect {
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
    rect()
        .width(Size::px(22.))
        .height(Size::px(22.))
        .corner_radius(11.)
        .center()
        .background(color.with_a(40))
        .child(icon(glyph, 13., color))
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

/// The unspent outputs of the wallet.
#[derive(PartialEq)]
pub struct CoinPills {
    pub coins: Vec<CoinView>,
}

impl Component for CoinPills {
    fn render(&self) -> impl IntoElement {
        // By outpoint, so the open one stays open when the list is loaded again.
        let mut open = use_state(|| None::<String>);
        let engine = use_engine();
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

        rect()
            .width(Size::fill())
            .spacing(10.)
            .child(heading("Coins"))
            .child(if self.coins.is_empty() {
                empty_state("No coins yet.").into_element()
            } else {
                pills(
                    self.coins
                        .iter()
                        .map(|c| {
                            let outpoint = c.outpoint.clone();
                            let (color, glyph) = match (c.height, c.change) {
                                (None, _) => (PENDING, lucide::hourglass()),
                                (Some(_), true) => (CASSIS_BRIGHT, lucide::refresh_cw()),
                                (Some(_), false) => (ACCENT, lucide::droplet()),
                            };
                            coin_pill(
                                drop_mark(color, glyph),
                                fmt::sats(c.amount_sat),
                                None,
                                current.as_ref() == Some(&c.outpoint),
                                color,
                            )
                            .key(outpoint.clone())
                            .on_press(move |_| {
                                let next = (open.read().as_ref() != Some(&outpoint))
                                    .then(|| outpoint.clone());
                                open.set(next);
                            })
                            .into_element()
                        })
                        .collect(),
                )
                .into_element()
            })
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
                            "Refundable from",
                            format!("block {}", fmt::group_thousands(h.refund_height.into())),
                        ),
                        kv_row("About", fmt::relative_and_when(h.refundable_at)),
                        field("Payment hash", h.payment_hash.clone()),
                        field("Lockup", h.lockup.clone()),
                    ]))
                    .maybe(link, |el| {
                        el.child(wide_button("Open the payment").outline().on_press({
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
