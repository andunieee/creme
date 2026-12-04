use freya::{icons::lucide, prelude::*, router::RouterContext};

use crate::{
    app::Route,
    engine::{
        TxDetail, TxStatus,
        store::{CassisDirection, RouteHop},
    },
    fmt,
    motion::Mood,
    screens::LockedPills,
    state::{FlowRequest, PendingFlow, SelectedTx},
    ui::*,
};

/// One transaction, with all the wallet knows of it.
#[derive(PartialEq)]
pub struct TransactionScreen;

impl Component for TransactionScreen {
    fn render(&self) -> impl IntoElement {
        // The detail's hooks live in a component of their own, so none are skipped while nothing
        // is selected.
        match use_consume::<SelectedTx>().0.read().clone() {
            Some(id) => TransactionDetail { id }.into_element(),
            None => rect()
                .expanded()
                .child(page_header("Transaction", true))
                .into_element(),
        }
    }
}

#[derive(PartialEq)]
struct TransactionDetail {
    id: String,
}

impl Component for TransactionDetail {
    fn render(&self) -> impl IntoElement {
        let id = self.id.clone();
        let engine = use_engine();
        let refresh = use_refresh();
        let pending_flow = use_consume::<PendingFlow>().0;

        let detail = use_future({
            let (engine, id) = (engine.clone(), id.clone());
            move || {
                let _ = refresh();
                let (engine, id) = (engine.clone(), id.clone());
                async move { engine.transaction(&id).await }
            }
        });

        // A payment seen waiting here that goes through closes its ring.
        let mut saw_waiting = use_state(|| false);
        if let FutureState::Fulfilled(Ok(detail)) = &*detail.state().read()
            && matches!(
                detail.view.status,
                TxStatus::Pending | TxStatus::LikelyFailed
            )
            && !*saw_waiting.peek()
        {
            saw_waiting.set(true);
        }

        let body: Element = match &*detail.state().read() {
            FutureState::Fulfilled(Ok(detail)) => {
                details(detail, pending_flow, *saw_waiting.peek()).into_element()
            }
            FutureState::Fulfilled(Err(error)) => notice(error.clone(), NEGATIVE).into_element(),
            _ => loading().into_element(),
        };

        ScrollView::new()
            .width(Size::fill())
            .height(Size::fill())
            .child(page_header("Transaction", true))
            .child(
                rect()
                    .width(Size::fill())
                    .padding((4., 16., 24., 16.))
                    .child(body),
            )
            .into_element()
    }
}

/// `pending_flow` takes the order the payment was made in, to reopen it. `saw_waiting` when the
/// payment was waiting while this screen showed it.
fn details(
    detail: &TxDetail,
    mut pending_flow: State<Option<FlowRequest>>,
    saw_waiting: bool,
) -> Rect {
    let colors = palette();
    let tx = &detail.view;
    let (glyph, tint) = tx_look(tx.kind, tx.status);
    let amount_color = match tx.status {
        TxStatus::Failed | TxStatus::Pending | TxStatus::LikelyFailed => colors.text_secondary,
        _ if tx.kind.incoming() => POSITIVE,
        _ => colors.text_primary,
    };
    let status = match tx.status {
        TxStatus::Pending if tx.kind.cassis() => "Pending".to_owned(),
        TxStatus::Pending => "Unconfirmed".to_owned(),
        TxStatus::LikelyFailed => "Pending, likely failed".to_owned(),
        TxStatus::Done => match detail.height {
            Some(height) => format!("Confirmed in block {}", fmt::group_thousands(height.into())),
            None => "Done".to_owned(),
        },
        TxStatus::Failed => "Failed".to_owned(),
    };

    let received = detail.direction == Some(CassisDirection::Received);
    // What state the payment is in, large enough to see before the amount.
    let hero = match (tx.status, detail.direction) {
        (TxStatus::Failed, Some(_)) => {
            let detail_text = if let Some(htlc) = detail.pending_htlcs.first() {
                Some(format!(
                    "Unclaimed by payee. Refundable {}.",
                    fmt::relative(htlc.refundable_at)
                ))
            } else if received {
                Some("The invoice expired before it was paid.".to_owned())
            } else {
                detail
                    .error
                    .as_ref()
                    .filter(|e| e.as_str() != "expired")
                    .cloned()
            };
            Some(status_hero(
                lucide::circle_alert(),
                NEGATIVE,
                Mood::Failed,
                if received {
                    "Payment not received"
                } else {
                    "Payment failed"
                },
                detail_text,
            ))
        }
        (TxStatus::LikelyFailed, _) => {
            let refund = detail.pending_htlcs.first().map(|htlc| {
                format!(
                    "Coins locked in HTLC: the payee can still claim them, or they are refundable {}.",
                    fmt::relative(htlc.refundable_at)
                )
            });
            let detail_text = match (detail.error.clone(), refund) {
                (Some(error), Some(refund)) => Some(format!("{error}\n{refund}")),
                (error, refund) => error.or(refund),
            };
            Some(status_hero(
                lucide::circle_alert(),
                PENDING,
                Mood::Faded,
                "Payment likely failed",
                detail_text,
            ))
        }
        (TxStatus::Pending, Some(direction)) => {
            let (title, detail_text) = match direction {
                CassisDirection::Received => (
                    "Unpaid invoice",
                    detail
                        .expires_at
                        .map(|at| format!("Expires {}.", fmt::relative(at))),
                ),
                CassisDirection::Sent if !detail.pending_htlcs.is_empty() => (
                    "Waiting for the payee",
                    Some("Coins locked in HTLC awaiting claim.".to_owned()),
                ),
                CassisDirection::Sent => ("Waiting for the payee", None),
            };
            Some(status_hero(
                lucide::clock(),
                PENDING,
                Mood::Waiting,
                title,
                detail_text,
            ))
        }
        (TxStatus::Done, _) if saw_waiting => Some(status_hero(
            lucide::circle_check(),
            POSITIVE,
            Mood::Done,
            match (tx.kind.incoming(), tx.kind.cassis()) {
                (_, false) => "Confirmed",
                (true, true) => "Payment received",
                (false, true) => "Payment sent",
            },
            None,
        )),
        _ => None,
    };

    let mut rows = vec![
        kv_row("Status", status),
        kv_row("When", fmt::relative_and_when(tx.at)),
    ];
    if tx.fee_sat > 0 || !tx.kind.incoming() {
        rows.push(kv_row("Fee", fmt::sats(tx.fee_sat)));
    }
    if let Some(peer) = &detail.peer {
        rows.push(kv_row(
            if tx.kind.incoming() { "From" } else { "To" },
            peer.clone(),
        ));
    }
    if let Some(note) = &tx.payer_note {
        // A note can be long: it wraps under its title.
        rows.push(
            rect()
                .width(Size::fill())
                .spacing(4.)
                .padding((10., 0.))
                .child(label().color(colors.text_secondary).text("Payer's note"))
                .child(SelectableText::new().width(Size::fill()).span(note.clone())),
        );
    }
    if let (Some(expires_at), TxStatus::Pending) = (detail.expires_at, tx.status) {
        rows.push(kv_row("Expires", fmt::relative_and_when(expires_at)));
    }
    if let Some(address) = &detail.address {
        rows.push(field("Paid to", address.clone()));
    }
    match &detail.txid {
        Some(txid) => rows.push(field("Transaction", txid.clone())),
        None => rows.push(field("Payment hash", tx.id.clone())),
    }
    if let Some(url) = &detail.explorer {
        rows.push(field("Explorer", url.clone()));
    }

    rect()
        .width(Size::fill())
        .spacing(20.)
        .maybe_child(hero)
        .child(
            rect()
                .width(Size::fill())
                .padding((8., 0.))
                .spacing(10.)
                .center()
                .child(icon_badge(glyph, 60., tint, tint.with_a(32)))
                .child(
                    rect()
                        .horizontal()
                        .spacing(8.)
                        .cross_align(Alignment::center())
                        .child(
                            label()
                                .font_size(13.)
                                .font_weight(FontWeight::BOLD)
                                .color(tint)
                                .text(tx.kind.label()),
                        )
                        .maybe_child(tx_status_pill(tx.status)),
                )
                .child(
                    label()
                        .font_size(36.)
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .color(amount_color)
                        .text(fmt::signed_sats(tx.amount_sat, tx.kind.incoming())),
                )
                .child(
                    label()
                        .width(Size::fill())
                        .font_size(15.)
                        .text_align(TextAlign::Center)
                        .text(tx.description.clone()),
                ),
        )
        // A failed payment says why above.
        .maybe_child(
            detail
                .error
                .clone()
                .filter(|_| !matches!(tx.status, TxStatus::Failed | TxStatus::LikelyFailed))
                .map(|e| notice(e, NEGATIVE)),
        )
        .child(card(rows))
        .maybe_child((!detail.chain.is_empty()).then(|| {
            rect()
                .width(Size::fill())
                .spacing(10.)
                .child(heading("On chain"))
                .child(card(
                    detail
                        .chain
                        .iter()
                        .map(|step| {
                            let explorer = step.explorer.clone();
                            rect()
                                .width(Size::fill())
                                .child(kv_row(
                                    format!(
                                        "{}{}",
                                        step.step,
                                        if step.confirmed {
                                            ""
                                        } else {
                                            " · unconfirmed"
                                        }
                                    ),
                                    format!(
                                        "{}{}",
                                        if step.net_sat > 0 { "+" } else { "" },
                                        if step.net_sat < 0 {
                                            format!("-{}", fmt::sats(step.net_sat.unsigned_abs()))
                                        } else {
                                            fmt::sats(step.net_sat.unsigned_abs())
                                        }
                                    ),
                                ))
                                .child(
                                    rect()
                                        .horizontal()
                                        .spacing(4.)
                                        .cross_align(Alignment::center())
                                        .margin((0., 0., 10., 0.))
                                        .cursor(CursorIcon::Pointer)
                                        .on_press(move |_| open_url(explorer.clone()))
                                        .child(
                                            label()
                                                .font_size(12.)
                                                .color(ACCENT)
                                                .text(fmt::short(&step.txid)),
                                        )
                                        .child(icon(lucide::external_link(), 12., ACCENT)),
                                )
                        })
                        .collect(),
                ))
        }))
        .maybe_child((!detail.pending_htlcs.is_empty()).then(|| LockedPills {
            htlcs: detail.pending_htlcs.clone(),
            link: false,
        }))
        .maybe_child((!detail.route.is_empty()).then(|| {
            rect()
                .width(Size::fill())
                .spacing(10.)
                .child(heading("Route"))
                .child(card(route_rows(
                    &detail.route,
                    &detail.hop_fees_msat,
                    detail.failed_hop,
                )))
        }))
        .maybe_child(detail.cop_session.clone().map(|session| {
            let uri = freya_cop::CopUri::parse(&session.uri).ok();
            let title = session
                .name
                .clone()
                .or_else(|| uri.as_ref().map(|u| fmt::short(&u.endpoint)))
                .unwrap_or_else(|| fmt::short(&session.uri));
            rect()
                .width(Size::fill())
                .spacing(10.)
                .child(heading("Order"))
                .child(card(vec![
                    kv_row("Name", title),
                    kv_row("Last opened", fmt::relative_and_when(session.last_opened)),
                    field("Address", session.uri.clone()),
                    field("Session", session.id.0.clone()),
                ]))
                .maybe_child(uri.map(|uri| {
                    let id = session.id.0.clone();
                    wide_button("Open order").outline().on_press(move |_| {
                        pending_flow.set(Some(FlowRequest {
                            uri: uri.clone(),
                            session: Some(id.clone()),
                        }));
                        let _ = RouterContext::get().push(Route::Order);
                    })
                }))
        }))
}

/// The hops a sent payment was routed over, what each charged, and the one it failed at.
pub fn route_rows(route: &[RouteHop], fees_msat: &[u64], failed_hop: Option<u32>) -> Vec<Rect> {
    let colors = palette();
    route
        .iter()
        .zip(fees_msat)
        .enumerate()
        .map(|(i, (hop, fee_msat))| {
            let (outcome, color) = if failed_hop == u32::try_from(i).ok() {
                ("Failed".to_owned(), NEGATIVE)
            } else {
                (fmt::msat(*fee_msat), colors.text_primary)
            };
            rect()
                .width(Size::fill())
                .padding((10., 0.))
                .spacing(2.)
                .child(
                    rect()
                        .horizontal()
                        .width(Size::fill())
                        .content(Content::flex())
                        .spacing(12.)
                        .cross_align(Alignment::center())
                        .child(
                            label()
                                .width(Size::flex(1.))
                                .max_lines(1)
                                .text_overflow(TextOverflow::Ellipsis)
                                .text(hop.router_name()),
                        )
                        .child(label().max_lines(1).color(color).text(outcome)),
                )
                .child(
                    label()
                        .font_size(12.)
                        .color(colors.text_secondary)
                        .max_lines(1)
                        .text_overflow(TextOverflow::Ellipsis)
                        .text(format!(
                            "{} → {}",
                            fmt::network_name(&hop.from),
                            fmt::network_name(&hop.to)
                        )),
                )
        })
        .collect()
}
