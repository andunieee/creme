use freya::{clipboard::Clipboard, icons::lucide, prelude::*};

use crate::{
    engine::{SendAmount, SendPreview},
    fmt,
    state::PendingSend,
    ui::*,
};

const PRESETS: &[u64] = &[1_000, 10_000, 100_000];

#[derive(Clone, PartialEq)]
enum Stage {
    Compose,
    Review(SendPreview),
    Sent { txid: String, sats: u64 },
}

/// L-BTC straight to a Liquid address: no Cassis, no route, one chain transaction.
#[derive(PartialEq)]
pub struct SendScreen;

impl Component for SendScreen {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let refresh = use_refresh();
        let mut pending = use_consume::<PendingSend>().0;
        // What was scanned fills the screen, once.
        let scanned = use_hook(move || pending.write().take());
        let mut address = use_state({
            let scanned = scanned.clone();
            move || {
                scanned
                    .as_ref()
                    .map(|r| r.address.clone())
                    .unwrap_or_default()
            }
        });
        let amount = use_state({
            let scanned = scanned.clone();
            move || scanned.as_ref().and_then(|r| r.amount_sat).unwrap_or(0)
        });
        let note = scanned.as_ref().and_then(|r| r.label.clone());
        let everything = use_state(|| false);
        let mut stage = use_state(|| Stage::Compose);
        let mut busy = use_state(|| false);
        let mut error = use_state(|| None::<String>);

        let wanted = move || {
            if everything() {
                SendAmount::All
            } else {
                SendAmount::Sats(amount())
            }
        };

        let review = {
            let engine = engine.clone();
            move |_| {
                if busy() {
                    return;
                }
                // A pasted payment link is read like a scanned one.
                let typed = address.read().trim().to_owned();
                let to = match engine.payment_request(&typed) {
                    Some(Ok(request)) => request.address,
                    Some(Err(e)) => return error.set(Some(e)),
                    None => return error.set(Some("That is not a Liquid address.".into())),
                };
                busy.set(true);
                error.set(None);
                let engine = engine.clone();
                spawn(async move {
                    match engine.preview_send(&to, wanted()).await {
                        Ok(preview) => stage.set(Stage::Review(preview)),
                        Err(e) => error.set(Some(e)),
                    }
                    busy.set(false);
                });
            }
        };

        let confirm = {
            let engine = engine.clone();
            move |preview: SendPreview| {
                busy.set(true);
                let engine = engine.clone();
                // What was reviewed is sent: all of it when the review said so.
                let sent = if everything() {
                    SendAmount::All
                } else {
                    SendAmount::Sats(preview.amount_sat)
                };
                spawn(async move {
                    match engine.send(&preview.address, sent).await {
                        Ok(txid) => {
                            bump(refresh);
                            stage.set(Stage::Sent {
                                txid,
                                sats: preview.amount_sat,
                            });
                        }
                        Err(e) => {
                            error.set(Some(e));
                            stage.set(Stage::Compose);
                        }
                    }
                    busy.set(false);
                });
            }
        };

        let colors = palette();
        let body: Element =
            match stage.read().clone() {
                Stage::Compose => rect()
                    .width(Size::fill())
                    .spacing(16.)
                    .child(
                        rect()
                            .horizontal()
                            .width(Size::fill())
                            .content(Content::flex())
                            .spacing(8.)
                            .cross_align(Alignment::center())
                            .child(
                                Input::new(address)
                                    .width(Size::flex(1.))
                                    .placeholder("lq1… or a liquidnetwork: link"),
                            )
                            .child(
                                rect()
                                    .padding(10.)
                                    .corner_radius(12.)
                                    .background(colors.surface_secondary)
                                    .cursor(CursorIcon::Pointer)
                                    .on_press(move |_| {
                                        if let Ok(text) = Clipboard::get() {
                                            address.set(text.trim().to_owned());
                                        }
                                    })
                                    .child(icon(lucide::clipboard_paste(), 20., ACCENT)),
                            ),
                    )
                    .maybe_child(note.map(|l| kv_row("For", l)))
                    .child(segmented(
                        everything,
                        &[(false, "An amount"), (true, "Everything")],
                    ))
                    .child(if everything() {
                        notice("The whole balance goes, less the fee.", ACCENT).into_element()
                    } else {
                        AmountKeypad {
                            amount,
                            presets: PRESETS,
                        }
                        .into_element()
                    })
                    .maybe_child(error.read().clone().map(|e| notice(e, NEGATIVE)))
                    .child(
                        wide_button(if busy() {
                            "Working out the fee…"
                        } else {
                            "Review"
                        })
                        .filled()
                        .enabled(
                            !address.read().trim().is_empty()
                                && (everything() || amount() > 0)
                                && !busy(),
                        )
                        .on_press(review),
                    )
                    .into_element(),
                Stage::Review(preview) => rect()
                    .width(Size::fill())
                    .spacing(18.)
                    .child(
                        rect()
                            .width(Size::fill())
                            .padding(22.)
                            .spacing(10.)
                            .corner_radius(26.)
                            .background(CASSIS)
                            .cross_align(Alignment::center())
                            .child(
                                label()
                                    .font_size(13.)
                                    .color(Color::WHITE.with_a(190))
                                    .text("YOU SEND"),
                            )
                            .child(amount_view(preview.amount_sat))
                            .child(label().font_size(13.).color(Color::WHITE.with_a(190)).text(
                                format!("plus a {} network fee", fmt::sats(preview.fee_sat)),
                            )),
                    )
                    .child(card(vec![
                        field("To", preview.address.clone()),
                        kv_row(
                            "Privacy",
                            if preview.confidential {
                                "Amount hidden on chain"
                            } else {
                                "Amount public on chain"
                            },
                        ),
                        kv_row("Total", fmt::sats(preview.amount_sat + preview.fee_sat)),
                    ]))
                    .maybe(!preview.confidential, |el| {
                        el.child(notice(
                            "This address is not confidential: everyone can see how much you send.",
                            PENDING,
                        ))
                    })
                    .child(
                        wide_button(if busy() { "Sending…" } else { "Send" })
                            .filled()
                            .enabled(!busy())
                            .on_press({
                                let (mut confirm, preview) = (confirm.clone(), preview.clone());
                                move |_| confirm(preview.clone())
                            }),
                    )
                    .child(
                        wide_button("Change something")
                            .flat()
                            .enabled(!busy())
                            .on_press(move |_| stage.set(Stage::Compose)),
                    )
                    .into_element(),
                Stage::Sent { txid, sats } => rect()
                    .width(Size::fill())
                    .padding((24., 0.))
                    .spacing(16.)
                    .center()
                    .child(icon_badge(lucide::send(), 76., Color::WHITE, ACCENT))
                    .child(
                        label()
                            .font_size(24.)
                            .font_weight(FontWeight::BOLD)
                            .text(format!("Sent {}", fmt::sats(sats))),
                    )
                    .child(card(vec![
                        field("Transaction", txid.clone()),
                        field("Explorer", engine.explorer_url(&txid)),
                    ]))
                    .child(wide_button("Done").filled().on_press(|_| {
                        freya::router::RouterContext::get().go_back();
                    }))
                    .into_element(),
            };

        ScrollView::new()
            .width(Size::fill())
            .height(Size::fill())
            .child(page_header("Send L-BTC", true))
            .child(
                rect()
                    .width(Size::fill())
                    .padding((4., 16., 24., 16.))
                    .child(body),
            )
    }
}

fn amount_view(sats: u64) -> Rect {
    amount(sats, 40., Color::WHITE)
}
