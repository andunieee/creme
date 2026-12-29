use freya::{clipboard::Clipboard, icons::lucide, prelude::*, router::RouterContext};

use crate::{
    app::Route,
    back::OnBack,
    fmt,
    scan::{VIEWFINDER, Viewfinder},
    screens::{PayCard, Sheet, message_card, sheet_card},
    state::{FlowRequest, PendingFlow, PendingSend},
    ui::*,
};

/// Where payments start: scan or paste a Liquid address, a Cassis invoice or an order. Orders
/// opened before are listed to be reopened.
#[derive(PartialEq)]
pub struct PayScreen;

impl Component for PayScreen {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let refresh = use_refresh();
        let mut pending_flow = use_consume::<PendingFlow>().0;
        let mut pending_send = use_consume::<PendingSend>().0;
        let mut input = use_state(String::new);
        let mut busy = use_state(|| false);
        let mut message = use_state(|| None::<String>);
        let mut sheet = use_state(|| None::<Sheet>);

        let open = {
            let engine = engine.clone();
            move |raw: String, from_scan: bool| {
                let text = raw.trim().to_owned();
                if text.is_empty() || busy() {
                    rescan(from_scan);
                    return;
                }
                message.set(None);
                // A Liquid address or payment link: sent to straight from the wallet.
                match engine.payment_request(&text) {
                    Some(Ok(request)) => {
                        pending_send.set(Some(request));
                        input.set(String::new());
                        let _ = RouterContext::get().push(Route::Send);
                        return;
                    }
                    Some(Err(e)) => {
                        message.set(Some(e));
                        rescan(from_scan);
                        return;
                    }
                    None => {}
                }
                busy.set(true);
                let engine = engine.clone();
                // A Cassis invoice is JSON; anything else is an order (`cop://…` or a web address).
                if text.starts_with('{') {
                    spawn(async move {
                        let offer = match serde_json::from_str(&text) {
                            Ok(invoice) => engine.offer(invoice).await,
                            Err(e) => Err(format!("not a Cassis invoice: {e}")),
                        };
                        match offer {
                            Ok(offer) => {
                                input.set(String::new());
                                sheet.set(Some(Sheet::Pay { offer }));
                            }
                            Err(e) => {
                                message.set(Some(e));
                                rescan(from_scan);
                            }
                        }
                        busy.set(false);
                    });
                } else {
                    spawn(async move {
                        let resolved = engine
                            .run(async move {
                                freya_cop::resolve(&text).await.map_err(|e| e.to_string())
                            })
                            .await;
                        match resolved {
                            Ok(uri) => {
                                pending_flow.set(Some(FlowRequest { uri, session: None }));
                                input.set(String::new());
                                let _ = RouterContext::get().push(Route::Order);
                            }
                            Err(e) => {
                                message.set(Some(e));
                                rescan(from_scan);
                            }
                        }
                        busy.set(false);
                    });
                }
            }
        };

        #[cfg(target_os = "android")]
        {
            let mut scan = crate::scanner::use_scan_result();
            let mut open = open.clone();
            use_side_effect(move || {
                let scanned = scan.read().clone();
                if let Some(contents) = scanned {
                    scan.set(None);
                    open(contents, true);
                }
            });
            // A scanned invoice opens a sheet: scan again once it is closed.
            use_side_effect(move || {
                if sheet.read().is_none() {
                    crate::scanner::resume();
                }
            });
        }

        let recent = use_future({
            let engine = engine.clone();
            move || {
                let _ = refresh();
                let engine = engine.clone();
                async move {
                    let mut flows = engine
                        .db()
                        .cop_sessions()
                        .all()
                        .map_err(|e| e.to_string())?;
                    flows.sort_by_key(|f| std::cmp::Reverse(f.last_opened));
                    flows.truncate(8);
                    Ok::<_, String>(flows)
                }
            }
        });

        let colors = palette();
        let recent_rows: Vec<Element> = match &*recent.state().read() {
            FutureState::Fulfilled(Ok(flows)) => flows
                .iter()
                .filter_map(|flow| {
                    let uri = freya_cop::CopUri::parse(&flow.uri).ok()?;
                    let session = flow.id.0.clone();
                    let title = flow
                        .name
                        .clone()
                        .unwrap_or_else(|| fmt::short(&uri.endpoint));
                    Some(
                        rect()
                            .key(session.clone())
                            .horizontal()
                            .width(Size::fill())
                            .content(Content::flex())
                            .padding((10., 0.))
                            .spacing(12.)
                            .cross_align(Alignment::center())
                            .cursor(CursorIcon::Pointer)
                            .on_press(move |_| {
                                pending_flow.set(Some(FlowRequest {
                                    uri: uri.clone(),
                                    session: Some(session.clone()),
                                }));
                                let _ = RouterContext::get().push(Route::Order);
                            })
                            .child(icon_badge(
                                lucide::store(),
                                38.,
                                CASSIS_BRIGHT,
                                CASSIS_BRIGHT.with_a(32),
                            ))
                            .child(
                                rect()
                                    .width(Size::flex(1.))
                                    .child(label().font_size(15.).max_lines(1).text(title))
                                    .child(
                                        label()
                                            .font_size(12.)
                                            .color(colors.text_secondary)
                                            .text(fmt::relative(flow.last_opened)),
                                    ),
                            )
                            .child(icon(lucide::chevron_right(), 18., colors.text_secondary))
                            .into_element(),
                    )
                })
                .collect(),
            _ => Vec::new(),
        };

        ScrollView::new()
            .width(Size::fill())
            .height(Size::fill())
            .child(page_header("Scan & pay", false))
            .child(
                rect()
                    .width(Size::fill())
                    .padding((4., 16., 24., 16.))
                    .spacing(16.)
                    .cross_align(Alignment::center())
                    .child(
                        rect()
                            .padding(5.)
                            .corner_radius(33.)
                            .background(colors.primary)
                            .child(Viewfinder { size: VIEWFINDER }),
                    )
                    .child(
                        rect()
                            .horizontal()
                            .width(Size::fill())
                            .content(Content::flex())
                            .spacing(8.)
                            .cross_align(Alignment::center())
                            .child(
                                Input::new(input)
                                    .width(Size::flex(1.))
                                    .placeholder("Address, invoice, or order link")
                                    .on_submit({
                                        let mut open = open.clone();
                                        move |text: String| open(text, false)
                                    }),
                            )
                            .child(
                                rect()
                                    .padding(10.)
                                    .corner_radius(12.)
                                    .background(colors.surface_secondary)
                                    .cursor(CursorIcon::Pointer)
                                    .on_press({
                                        let open = open.clone();
                                        move |_| {
                                            let mut open = open.clone();
                                            spawn(async move {
                                                if let Ok(text) = Clipboard::get_text().await {
                                                    input.set(text.trim().to_owned());
                                                    open(text, false);
                                                }
                                            });
                                        }
                                    })
                                    .child(icon(lucide::clipboard_paste(), 20., ACCENT)),
                            ),
                    )
                    .child(
                        wide_button(if busy() { "Opening…" } else { "Open" })
                            .filled()
                            .enabled(!input.read().trim().is_empty() && !busy())
                            .on_press({
                                let mut open = open.clone();
                                move |_| open(input.read().clone(), false)
                            }),
                    )
                    .maybe_child(message.read().clone().map(|e| notice(e, NEGATIVE)))
                    .maybe(!recent_rows.is_empty(), |el| {
                        el.child(section(
                            "Recent orders",
                            rect().width(Size::fill()).children(recent_rows),
                        ))
                    }),
            )
            .maybe_child(sheet.read().clone().map(|s| {
                match s {
                    Sheet::Pay { offer } => overlay(sheet_card().child(PayCard {
                        offer,
                        state: sheet,
                        peer: None,
                        cop_session: None,
                    })),
                    Sheet::Message(result) => overlay(message_card(sheet_card(), &result, sheet)),
                    // Only a page offers money.
                    Sheet::Receive { .. } => rect(),
                }
                .child(OnBack::new(move || {
                    let mut sheet = sheet;
                    sheet.set(None)
                }))
            }))
    }
}

/// Starts the scanner again when a scanned code did not open anything.
fn rescan(from_scan: bool) {
    if from_scan {
        #[cfg(target_os = "android")]
        crate::scanner::resume();
    }
}
