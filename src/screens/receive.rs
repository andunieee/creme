use freya::{icons::lucide, prelude::*};

use crate::{
    engine::{ReceiveLink, store::CassisStatus},
    fmt,
    ui::*,
};

const PRESETS: &[u64] = &[1_000, 21_000, 100_000];

/// Which way to be paid.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Cassis,
    Address,
}

#[derive(Clone, PartialEq)]
enum Stage {
    Asking,
    /// The link, and the amount it asks for: `None` if the payer chooses it.
    Waiting(ReceiveLink, Option<u64>),
    Done(u64),
    Failed(String),
}

/// Money in: a Cassis link to the wallet's own payment portal, which gives whoever pays an
/// invoice on Liquid, or a plain Liquid address.
#[derive(PartialEq)]
pub struct ReceiveScreen;

impl Component for ReceiveScreen {
    fn render(&self) -> impl IntoElement {
        let way = use_state(|| Way::Cassis);
        let body: Element = match way() {
            Way::Cassis => CassisReceive.into_element(),
            Way::Address => AddressReceive.into_element(),
        };
        ScrollView::new()
            .width(Size::fill())
            .height(Size::fill())
            .child(page_header("Receive", false))
            .child(
                rect()
                    .width(Size::fill())
                    .padding((4., 16., 24., 16.))
                    .spacing(18.)
                    .child(segmented(
                        way,
                        &[
                            (Way::Cassis, "Cassis link"),
                            (Way::Address, "Liquid address"),
                        ],
                    ))
                    .child(body),
            )
    }
}

#[derive(PartialEq)]
struct CassisReceive;

impl Component for CassisReceive {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let refresh = use_refresh();
        let amount = use_state(|| 0u64);
        let memo = use_state(String::new);
        // Whether the payer chooses the amount, and the page of the link asks them for it.
        let payer_chooses = use_state(|| false);
        let mut stage = use_state(|| Stage::Asking);
        let mut busy = use_state(|| false);

        let create = {
            let engine = engine.clone();
            move |_| {
                let sats = (!payer_chooses()).then(|| amount());
                if sats == Some(0) || busy() {
                    return;
                }
                busy.set(true);
                let engine = engine.clone();
                let note = memo.read().trim().to_owned();
                let note = (!note.is_empty()).then_some(note);
                spawn(async move {
                    match engine.receive_link(sats, note).await {
                        Ok(link) => {
                            let request = link.request.clone();
                            stage.set(Stage::Waiting(link, sats));
                            busy.set(false);
                            // Each payer who opens the link gets an invoice of their own: the first
                            // one paid is what was received. A payment is recorded when the payer
                            // commits to it, and done once the wallet has claimed it, which
                            // the history tells of.
                            let mut changes = engine.watch_payments();
                            loop {
                                if !matches!(*stage.read(), Stage::Waiting(..)) {
                                    return;
                                }
                                let paid =
                                    engine.link_invoices(&request).into_iter().find(|invoice| {
                                        engine.payment_status(&invoice.payment_hash)
                                            == Some(CassisStatus::Done)
                                    });
                                if let Some(invoice) = paid {
                                    bump(refresh);
                                    stage.set(Stage::Done(invoice.amount_sat));
                                    return;
                                }
                                if changes.changed().await.is_err() {
                                    return;
                                }
                            }
                        }
                        Err(e) => {
                            stage.set(Stage::Failed(e));
                            busy.set(false);
                        }
                    }
                });
            }
        };

        match stage.read().clone() {
            Stage::Asking => rect()
                .width(Size::fill())
                .spacing(16.)
                .child(segmented(
                    payer_chooses,
                    &[(false, "Set the amount"), (true, "Payer chooses")],
                ))
                .maybe(!payer_chooses(), |el| {
                    el.child(AmountKeypad {
                        amount,
                        presets: PRESETS,
                        all: None,
                    })
                })
                .child(
                    Input::new(memo)
                        .width(Size::fill())
                        .placeholder("What it is for (optional)"),
                )
                .child(
                    wide_button(if busy() {
                        "Making the link…"
                    } else {
                        "Create link"
                    })
                    .filled()
                    .enabled((payer_chooses() || amount() > 0) && !busy())
                    .on_press(create),
                ),
            Stage::Waiting(link, sats) => rect()
                .width(Size::fill())
                .spacing(16.)
                .cross_align(Alignment::center())
                .child(match sats {
                    Some(sats) => amount_heading(sats).into_element(),
                    None => label()
                        .font_size(28.)
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .text("Any amount")
                        .into_element(),
                })
                .child(QrCard { data: link.uri })
                .child(
                    label()
                        .width(Size::fill())
                        .font_size(13.)
                        .color(palette().text_secondary)
                        .text_align(TextAlign::Center)
                        .text(
                            "Keep Crème open until you are paid: the link is answered from here.",
                        ),
                )
                .child(
                    wide_button("Cancel")
                        .flat()
                        .on_press(move |_| stage.set(Stage::Asking)),
                ),
            Stage::Done(received) => rect()
                .width(Size::fill())
                .padding((24., 0.))
                .spacing(16.)
                .center()
                .child(icon_badge(lucide::check(), 76., Color::WHITE, ACCENT))
                .child(
                    label()
                        .font_size(24.)
                        .font_weight(FontWeight::BOLD)
                        .text(format!("Received {}", fmt::sats(received))),
                )
                .child(
                    wide_button("Done")
                        .filled()
                        .on_press(move |_| stage.set(Stage::Asking)),
                ),
            Stage::Failed(error) => rect()
                .width(Size::fill())
                .spacing(12.)
                .child(notice(error, NEGATIVE))
                .child(
                    wide_button("Try again")
                        .outline()
                        .on_press(move |_| stage.set(Stage::Asking)),
                ),
        }
    }
}

fn amount_heading(sats: u64) -> Rect {
    amount(sats, 30., palette().text_primary)
}

/// A plain address: anyone with a Liquid wallet can pay it, and the wallet need not be open.
#[derive(PartialEq)]
struct AddressReceive;

impl Component for AddressReceive {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let refresh = use_refresh();
        let address = use_future({
            let engine = engine.clone();
            move || {
                let _ = refresh();
                let engine = engine.clone();
                async move { engine.address().await }
            }
        });
        let colors = palette();
        match &*address.state().read() {
            FutureState::Fulfilled(Ok((address, index))) => rect()
                .width(Size::fill())
                .spacing(16.)
                .cross_align(Alignment::center())
                .child(QrCard {
                    data: address.clone(),
                })
                .child(
                    rect()
                        .horizontal()
                        .spacing(8.)
                        .cross_align(Alignment::center())
                        .child(pill(format!("Address #{index}"), CASSIS_BRIGHT))
                        .child(pill("Confidential", ACCENT)),
                )
                .child(
                    label()
                        .width(Size::fill())
                        .font_size(13.)
                        .color(colors.text_secondary)
                        .text_align(TextAlign::Center)
                        .text(format!(
                            "Takes L-BTC on {}. A new address shows once this one is paid.",
                            engine.chain().name()
                        )),
                )
                .into_element(),
            FutureState::Fulfilled(Err(e)) => notice(e.clone(), NEGATIVE).into_element(),
            _ => loading().into_element(),
        }
    }
}
