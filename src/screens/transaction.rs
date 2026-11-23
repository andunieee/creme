use freya::{prelude::*, router::RouterContext};

use crate::{
    app::Route,
    engine::{TxDetail, TxStatus},
    fmt,
    screens::LockedPills,
    state::{FlowRequest, PendingFlow, SelectedTx},
    ui::*,
};

/// One transaction, with all the wallet knows of it.
#[derive(PartialEq)]
pub struct TransactionScreen;

impl Component for TransactionScreen {
    fn render(&self) -> impl IntoElement {
        let Some(id) = use_consume::<SelectedTx>().0.read().clone() else {
            return rect()
                .expanded()
                .child(page_header("Transaction", true))
                .into_element();
        };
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

        let body: Element = match &*detail.state().read() {
            FutureState::Fulfilled(Ok(detail)) => details(detail, pending_flow).into_element(),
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

/// `pending_flow` takes the order the payment was made in, to reopen it.
fn details(detail: &TxDetail, mut pending_flow: State<Option<FlowRequest>>) -> Rect {
    let colors = palette();
    let tx = &detail.view;
    let (glyph, tint) = tx_look(tx.kind, tx.status);
    let amount_color = match tx.status {
        TxStatus::Failed => colors.text_secondary,
        _ if tx.kind.incoming() => POSITIVE,
        _ => colors.text_primary,
    };
    let status = match tx.status {
        TxStatus::Pending if tx.kind.cassis() => "Under way".to_owned(),
        TxStatus::Pending => "Unconfirmed".to_owned(),
        TxStatus::Done => match detail.height {
            Some(height) => format!("Confirmed in block {}", fmt::group_thousands(height.into())),
            None => "Done".to_owned(),
        },
        TxStatus::Failed => "Failed".to_owned(),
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
        .maybe_child(detail.error.clone().map(|e| notice(e, NEGATIVE)))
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
                                    label()
                                        .font_size(12.)
                                        .color(colors.text_secondary)
                                        .margin((0., 0., 10., 0.))
                                        .text(fmt::short(&step.txid)),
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
                .child(card(
                    detail
                        .route
                        .iter()
                        .enumerate()
                        .map(|(i, hop)| {
                            let failed = detail.failed_hop == u32::try_from(i).ok();
                            kv_row(
                                format!("{}. {} → {}", i + 1, hop.from, hop.to),
                                if failed {
                                    format!("failed · {}", fmt::short(&hop.node))
                                } else {
                                    fmt::short(&hop.node)
                                },
                            )
                        })
                        .collect(),
                ))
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
                    wide_button("Reopen the order")
                        .outline()
                        .on_press(move |_| {
                            pending_flow.set(Some(FlowRequest {
                                uri: uri.clone(),
                                session: Some(id.clone()),
                            }));
                            let _ = RouterContext::get().push(Route::Order);
                        })
                }))
        }))
}
