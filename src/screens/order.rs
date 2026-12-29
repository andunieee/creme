use std::{cell::RefCell, pin::pin, rc::Rc, time::Duration};

use crate::skin::CremeSkin;
use freya::{icons::lucide, prelude::*, router::RouterContext};
use freya_cop::{CopEvent, CopSession, CopUri, CopView, InvoiceOffer, InvoiceRequest, Mode};
use futures::future::{Either, select};

use crate::{
    app::Route,
    back::OnBack,
    engine::{
        Engine, PaidInvoice, PaymentNotes, PaymentOffer, RouteOption, Routes,
        store::{CassisStatus, CopSession as StoredSession, CopSessionId, hop_fees_msat, unix_now},
    },
    fmt,
    motion::{HeroMark, Mood},
    screens::route_rows,
    state::{FlowRequest, PendingFlow, SelectedTx},
    ui::*,
};

/// What the wallet asks the payer, over the page.
#[derive(Clone)]
pub(crate) enum Sheet {
    Pay {
        offer: PaymentOffer,
    },
    /// The server offers money.
    Receive {
        request: InvoiceRequest,
    },
    Message(Result<String, String>),
}

/// What the order screen shows in place of a flow, for screenshots: a page drawn from a host
/// that never talks to anyone.
#[cfg(test)]
#[derive(Clone)]
pub struct DemoOrder {
    pub name: String,
    pub endpoint: String,
    pub host: freya_hypereffect::SharedHost,
}

/// An invoice the wallet sent for what the server offers, followed until it is paid.
#[derive(Clone, PartialEq)]
struct Receiving {
    payment_hash: String,
    amount_sat: u64,
    expires_at: u64,
    status: ReceivingStatus,
}

#[derive(Clone, Copy, PartialEq)]
enum ReceivingStatus {
    Waiting,
    Paid,
    Expired,
}

/// The order flow open now, with what the wallet shows over its page. The shell holds it so the
/// flow stays open while a payment made in it is looked at.
#[derive(Clone, Copy)]
pub struct OpenOrder {
    session: State<Option<Rc<RefCell<CopSession>>>>,
    sheet: State<Option<Sheet>>,
    receiving: State<Option<Receiving>>,
}

impl OpenOrder {
    /// Opens the flow of `request` in place of the one held, unless it is that one.
    fn open(mut self, request: FlowRequest, engine: &Engine) {
        let held = self
            .session
            .peek()
            .as_ref()
            .map(|s| s.borrow().session().to_owned());
        if request.session.is_some() && request.session == held {
            return;
        }
        self.close();
        // Back in a flow, the invoice it still waits to be paid.
        let receiving = request
            .session
            .as_deref()
            .and_then(|session| engine.awaited_in(session))
            .map(|t| Receiving {
                payment_hash: t.payment_hash.0,
                amount_sat: t.amount_sat,
                expires_at: t.expires_at,
                status: ReceivingStatus::Waiting,
            });
        let endpoint = engine.peer_endpoint(&request.uri.endpoint);
        let session =
            CopSession::open_from(&engine.handle(), request.uri, request.session, endpoint);
        remember(engine, &session);
        self.receiving.set(receiving);
        self.session.set(Some(Rc::new(RefCell::new(session))));
    }

    /// Ends the flow held, if there is one.
    pub fn close(mut self) {
        if self.session.peek().is_none() {
            return;
        }
        self.session.set(None);
        self.sheet.set(None);
        self.receiving.set(None);
    }
}

/// Holds the open order flow for the screens below.
pub fn use_open_order_provider() -> OpenOrder {
    let order = OpenOrder {
        session: use_state(|| None),
        sheet: use_state(|| None),
        receiving: use_state(|| None),
    };
    use_provide_context(move || order);
    order
}

/// An order flow: the server's page, and the wallet's own screens for what it asks to be paid.
#[derive(PartialEq)]
pub struct OrderScreen;

impl Component for OrderScreen {
    fn render(&self) -> impl IntoElement {
        #[cfg(test)]
        if let Some(demo) = try_consume_context::<DemoOrder>() {
            let rev = use_state(|| 0u64);
            let page = freya_hypereffect::HyperView::new(demo.host, rev).skin(CremeSkin::shared());
            return rect()
                .expanded()
                .child(order_page(Some(demo.name), &demo.endpoint, page))
                .into_element();
        }
        let engine = use_engine();
        let refresh = use_refresh();
        let mut pending = use_consume::<PendingFlow>().0;
        let order = use_consume::<OpenOrder>();
        let OpenOrder {
            sheet,
            mut receiving,
            ..
        } = order;

        // The shell holds the flow, which outlives this screen: it ends it once neither its page
        // nor one of its payments shows.
        use_hook({
            let engine = engine.clone();
            move || {
                if let Some(request) = pending.write().take() {
                    order.open(request, &engine);
                }
            }
        });
        // The invoice the wallet sent is paid once the node has claimed the payment, which the
        // history tells of. Reading the invoice here starts the wait over for each one sent.
        use_future({
            let engine = engine.clone();
            move || {
                let waiting = receiving
                    .read()
                    .clone()
                    .filter(|r| r.status == ReceivingStatus::Waiting);
                let engine = engine.clone();
                async move {
                    let Some(r) = waiting else {
                        return;
                    };
                    let mut changes = engine.watch_payments();
                    let left = r.expires_at.saturating_sub(unix_now());
                    let mut expired = async_io::Timer::after(Duration::from_secs(left));
                    let status = loop {
                        if engine.payment_status(&r.payment_hash) == Some(CassisStatus::Done) {
                            break ReceivingStatus::Paid;
                        }
                        match select(pin!(changes.changed()), &mut expired).await {
                            Either::Left((Ok(()), _)) => {}
                            Either::Left((Err(_), _)) => return,
                            Either::Right(_) => break ReceivingStatus::Expired,
                        }
                    };
                    if let Some(now) = receiving
                        .write()
                        .as_mut()
                        .filter(|now| now.payment_hash == r.payment_hash)
                    {
                        now.status = status;
                    }
                    if status == ReceivingStatus::Paid {
                        bump(refresh);
                    }
                }
            }
        });

        // What the server says of itself comes with its first messages: once it has, it is kept
        // for the services on the home screen.
        use_future({
            let engine = engine.clone();
            move || {
                let session = order.session.read().clone();
                let engine = engine.clone();
                async move {
                    let Some(session) = session else {
                        return;
                    };
                    let metadata = loop {
                        let found = {
                            let mut s = session.borrow_mut();
                            s.metadata().map(|m| (m, s.mode(), s.uri().to_string()))
                        };
                        if let Some(found) = found {
                            break found;
                        }
                        async_io::Timer::after(Duration::from_secs(1)).await;
                    };
                    let (metadata, mode, uri) = metadata;
                    let single_use = mode == Mode::SingleUse;
                    if engine
                        .note_server(uri, metadata.name, metadata.icon, single_use)
                        .await
                        .is_ok()
                    {
                        bump(refresh);
                    }
                }
            }
        });

        let Some(session) = order.session.read().clone() else {
            return rect()
                .expanded()
                .child(page_header("Order", true))
                .child(
                    rect()
                        .padding(16.)
                        .child(notice("No active order.", NEGATIVE)),
                )
                .into_element();
        };

        let on_event = {
            let (engine, session) = (engine.clone(), session.clone());
            move |event: CopEvent| {
                remember(&engine, &session.borrow());
                let uri = session.borrow().uri().clone();
                handle_event(&engine, sheet, uri, event);
            }
        };

        let (name, endpoint) = {
            let mut s = session.borrow_mut();
            (s.name(), s.uri().endpoint.clone())
        };

        rect()
            .expanded()
            .child(order_page(
                name.clone(),
                &endpoint,
                CopView::new(session.clone(), on_event).skin(CremeSkin::shared()),
            ))
            .maybe_child(
                receiving
                    .read()
                    .clone()
                    .filter(|_| sheet.read().is_none())
                    .map(|r| {
                        rect()
                            .layer(Layer::Overlay)
                            .position(Position::new_absolute().bottom(16.).left(16.).right(16.))
                            .width(Size::func(|ctx| Some(ctx.parent - 32.)))
                            .child(ReceivingBar {
                                receiving: r,
                                dismiss: receiving,
                            })
                    }),
            )
            .maybe_child(sheet.read().clone().map(|s| {
                SheetView {
                    sheet: s,
                    state: sheet,
                    receiving,
                    session: session.clone(),
                    peer: name,
                }
                .into_element()
            }))
            .into_element()
    }
}

/// The server's `page`, under its name and key.
fn order_page(name: Option<String>, endpoint: &str, page: impl Into<Element>) -> ScrollView {
    let server = fmt::short(endpoint);
    let colors = palette();
    ScrollView::new()
        .width(Size::fill())
        .height(Size::fill())
        .child(page_header(
            name.unwrap_or_else(|| "Order".to_owned()),
            true,
        ))
        .child(
            rect()
                .width(Size::fill())
                .padding((0., 16., 24., 16.))
                .spacing(14.)
                .child(
                    rect()
                        .horizontal()
                        .width(Size::fill())
                        .spacing(8.)
                        .cross_align(Alignment::center())
                        .child(icon(lucide::shield_check(), 16., colors.text_secondary))
                        .child(
                            label()
                                .font_size(12.)
                                .color(colors.text_secondary)
                                .max_lines(1)
                                .text(server),
                        ),
                )
                .child(page),
        )
}

/// Keep the flow in the list of orders, so it can be reopened with the same session.
fn remember(engine: &Engine, session: &CopSession) {
    let stored = StoredSession {
        id: CopSessionId(session.session().to_owned()),
        uri: session.uri().to_string(),
        name: session.uri().name().map(str::to_owned),
        last_opened: unix_now(),
    };
    let _ = engine.db().cop_sessions().upsert(&stored);
}

fn handle_event(engine: &Engine, mut sheet: State<Option<Sheet>>, uri: CopUri, event: CopEvent) {
    match event {
        CopEvent::Invoice(InvoiceOffer { invoice }) => {
            let engine = engine.clone();
            spawn(async move {
                let offer = engine.offer(invoice).await;
                match offer.and_then(|offer| offer.check_payee(&uri).map(|()| offer)) {
                    Ok(offer) => sheet.set(Some(Sheet::Pay { offer })),
                    Err(e) => sheet.set(Some(Sheet::Message(Err(e)))),
                }
            });
        }
        // The wallet takes it on Liquid; Cassis routes a payment from any other network.
        CopEvent::InvoiceRequest(request) => sheet.set(Some(Sheet::Receive { request })),
        CopEvent::Closed(_) => {}
    }
}

/// The invoice the wallet sent for what the server offers: whether it is paid yet, and the way
/// to its payment.
#[derive(PartialEq)]
struct ReceivingBar {
    receiving: Receiving,
    dismiss: State<Option<Receiving>>,
}

impl Component for ReceivingBar {
    fn render(&self) -> impl IntoElement {
        let colors = palette();
        let mut dismiss = self.dismiss;
        let mut selected = use_consume::<SelectedTx>().0;
        let Receiving {
            payment_hash,
            amount_sat,
            status,
            ..
        } = self.receiving.clone();
        let amount = fmt::sats(amount_sat);
        let (glyph, color, text) = match status {
            ReceivingStatus::Waiting => {
                (lucide::loader(), PENDING, format!("Waiting for {amount}"))
            }
            ReceivingStatus::Paid => (
                lucide::circle_check(),
                POSITIVE,
                format!("{amount} received"),
            ),
            ReceivingStatus::Expired => (
                lucide::circle_alert(),
                NEGATIVE,
                format!("Invoice for {amount} expired"),
            ),
        };
        rect()
            .width(Size::fill())
            .horizontal()
            .content(Content::flex())
            .cross_align(Alignment::center())
            .padding((12., 16.))
            .spacing(12.)
            .corner_radius(20.)
            .background(colors.surface_secondary)
            .border(
                Border::new()
                    .fill(colors.border)
                    .width(1.)
                    .alignment(BorderAlignment::Inner),
            )
            .shadow(float_shadow())
            .child(icon(glyph, 20., color))
            .child(
                label()
                    .width(Size::flex(1.))
                    .max_lines(1)
                    .text_overflow(TextOverflow::Ellipsis)
                    .text(text),
            )
            .child(
                Button::new()
                    .cursor(CursorIcon::Pointer)
                    .filled()
                    .on_press(move |_| {
                        selected.set(Some(payment_hash.clone()));
                        let _ = RouterContext::get().push(Route::Transaction);
                    })
                    .child("View"),
            )
            .child(
                rect()
                    .padding(6.)
                    .corner_radius(99.)
                    .background(colors.surface_tertiary)
                    .cursor(CursorIcon::Pointer)
                    .on_press(move |_| dismiss.set(None))
                    .child(icon(lucide::x(), 18., colors.text_primary)),
            )
    }
}

struct SheetView {
    sheet: Sheet,
    state: State<Option<Sheet>>,
    receiving: State<Option<Receiving>>,
    session: Rc<RefCell<CopSession>>,
    peer: Option<String>,
}

impl PartialEq for SheetView {
    fn eq(&self, other: &Self) -> bool {
        self.sheet == other.sheet
            && self.state == other.state
            && self.receiving == other.receiving
            && Rc::ptr_eq(&self.session, &other.session)
            && self.peer == other.peer
    }
}

impl PartialEq for Sheet {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Sheet::Pay { offer: a }, Sheet::Pay { offer: b }) => a == b,
            (Sheet::Receive { request: a }, Sheet::Receive { request: b }) => a == b,
            (Sheet::Message(a), Sheet::Message(b)) => a == b,
            _ => false,
        }
    }
}

impl Component for SheetView {
    fn render(&self) -> impl IntoElement {
        let state = self.state;
        let card = sheet_card();

        let sheet = match &self.sheet {
            Sheet::Pay { offer } => overlay(card.child(PayCard {
                offer: offer.clone(),
                state,
                peer: self.peer.clone(),
                cop_session: Some(self.session.borrow().session().to_owned()),
            })),
            Sheet::Receive { request } => overlay(card.child(ReceiveCard {
                request: request.clone(),
                state,
                receiving: self.receiving,
                session: self.session.clone(),
                peer: self.peer.clone(),
            })),
            Sheet::Message(result) => overlay(message_card(card, result, state)),
        };
        sheet.child(OnBack::new(move || {
            let mut state = state;
            state.set(None)
        }))
    }
}

/// The card a sheet's contents sit on.
pub(crate) fn sheet_card() -> Rect {
    rect()
        .vertical()
        .width(Size::fill())
        .max_width(Size::px(640.))
        .padding(20.)
        .spacing(14.)
        .corner_radius(28.)
        .background(palette().surface_secondary)
        .border(
            Border::new()
                .fill(palette().border)
                .width(1.)
                .alignment(BorderAlignment::Inner),
        )
        .shadow(float_shadow())
}

/// How it went, and a way out.
pub(crate) fn message_card(
    card: Rect,
    result: &Result<String, String>,
    mut state: State<Option<Sheet>>,
) -> Rect {
    let (text, color) = match result {
        Ok(t) => (t.clone(), POSITIVE),
        Err(e) => (e.clone(), NEGATIVE),
    };
    card.child(notice(text, color)).child(
        wide_button("Close")
            .outline()
            .on_press(move |_| state.set(None)),
    )
}

/// The wallet's payment screen: amount and payee from the invoice, never from the page.
#[derive(PartialEq)]
pub(crate) struct PayCard {
    pub offer: PaymentOffer,
    pub state: State<Option<Sheet>>,
    pub peer: Option<String>,
    /// The COP session it is paid in, when a page asked for it.
    pub cop_session: Option<String>,
}

impl Component for PayCard {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let refresh = use_refresh();
        let colors = palette();
        let mut busy = use_state(|| false);
        let mut outcome = use_state(|| None::<Result<PaidInvoice, String>>);
        // The ways to pay the invoice, the ones found so far, and the one to pay over: the direct
        // one, when there is one, until it fails and the others are offered.
        let routes = use_state({
            let (engine, offer) = (engine.clone(), self.offer.clone());
            move || engine.routes(&offer)
        });
        let mut options = use_state(Vec::<RouteOption>::new);
        let mut chosen = use_state(|| None::<RouteOption>);
        // The routes attempts went over.
        let mut tried = use_state(Vec::<RouteOption>::new);
        use_future({
            let (engine, offer) = (engine.clone(), self.offer.clone());
            move || {
                let (engine, offer) = (engine.clone(), offer.clone());
                async move {
                    if offer.direct
                        && let Ok(direct) = engine.more_routes(&routes.peek(), &offer, 1).await
                    {
                        chosen.set(direct.first().cloned());
                        options.set(direct);
                    }
                }
            }
        });
        // A label of the payer's own for the payment, kept in the history.
        let note = use_state(String::new);
        let mut show_invoice = use_state(|| false);
        let mut state = self.state;
        let offer = self.offer.clone();

        let failure = match &*outcome.read() {
            Some(Err(error)) => Some(error.clone()),
            _ => None,
        };
        let failed = failure.is_some();
        // An attempt that locked coins cannot be followed by another: the payee could still claim
        // the first one.
        let locked = failed && engine.locked_for(&offer.payment_hash());

        if let Some(Ok(paid)) = outcome.read().clone() {
            return rect()
                .width(Size::fill())
                .spacing(14.)
                .center()
                .child(HeroMark {
                    glyph: lucide::check(),
                    color: POSITIVE,
                    mood: Mood::Done,
                })
                .child(
                    label()
                        .font_size(22.)
                        .font_weight(FontWeight::BOLD)
                        .text("Payment sent"),
                )
                .child(amount(paid.amount_sat, 38., colors.text_primary))
                .maybe_child((paid.fee_sat > 0).then(|| {
                    label()
                        .color(colors.text_secondary)
                        .text(format!("Fees {}", fmt::sats(paid.fee_sat)))
                }))
                .child(PaymentRoute {
                    payment_hash: offer.payment_hash(),
                })
                .child(
                    wide_button("Done")
                        .filled()
                        .on_press(move |_| state.set(None)),
                )
                .into_element();
        }

        let pay = {
            let (engine, offer) = (engine.clone(), offer.clone());
            let peer = self.peer.clone();
            let cop_session = self.cop_session.clone();
            move |_| {
                let typed = note.read().trim().to_owned();
                let notes = PaymentNotes {
                    peer: peer.clone(),
                    memo: (!typed.is_empty()).then_some(typed),
                    cop_session: cop_session.clone(),
                };
                busy.set(true);
                outcome.set(None);
                let (engine, offer, notes) = (engine.clone(), offer.clone(), notes);
                let route = chosen.peek().clone();
                tried.write().extend(route.clone());
                let routes = routes.peek().clone();
                // The sheet can be closed while it pays: the payment goes on, and the wallet
                // shows how it went.
                spawn_in_window(async move {
                    let paid = engine.pay(&offer, notes, &routes, route).await;
                    bump(refresh);
                    if let Some(mut busy) = busy.try_write() {
                        *busy = false;
                    }
                    if let Some(mut outcome) = outcome.try_write() {
                        *outcome = Some(paid);
                    }
                });
            }
        };

        // The state of the payment, large enough to see before the amount.
        let status = if busy() {
            Some(status_hero(
                lucide::loader(),
                PENDING,
                Mood::Waiting,
                "Payment pending",
                Some("Paying invoice… You can safely close this sheet.".to_owned()),
            ))
        } else {
            failure.map(|error| {
                status_hero(
                    lucide::x(),
                    NEGATIVE,
                    Mood::Failed,
                    "Payment failed",
                    Some(error),
                )
            })
        };

        rect()
            .width(Size::fill())
            .spacing(14.)
            .maybe_child(status)
            .maybe_child(failed.then(|| PaymentRoute {
                payment_hash: offer.payment_hash(),
            }))
            .maybe_child(
                (failed && !locked && offer.routed && !busy()).then(|| RouteChoice {
                    offer: offer.clone(),
                    routes: routes.read().clone(),
                    options,
                    chosen,
                    tried,
                    retry: true,
                }),
            )
            .maybe_child(self.peer.clone().map(|peer| {
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .content(Content::flex())
                    .spacing(10.)
                    .cross_align(Alignment::center())
                    .child(icon_badge(
                        lucide::grape(),
                        38.,
                        Color::WHITE,
                        colors.primary,
                    ))
                    .child(
                        label()
                            .width(Size::flex(1.))
                            .font_size(14.)
                            .color(colors.text_secondary)
                            .text(peer),
                    )
            }))
            .child(amount(offer.amount_sat, 38., colors.text_primary))
            .child(
                rect()
                    .width(Size::fill())
                    .child(kv_row("To", fmt::short(&offer.payee)))
                    .maybe_child(
                        offer
                            .description
                            .clone()
                            .map(|d| kv_row("Description", d).into_element()),
                    )
                    .child(kv_row("Expires", fmt::relative(offer.expires_at))),
            )
            .child(
                Input::new(note)
                    .width(Size::fill())
                    .placeholder("Note (optional)"),
            )
            .child(
                wide_button(if show_invoice() {
                    "Hide invoice details"
                } else {
                    "Show invoice details"
                })
                .flat()
                .on_press(move |_| show_invoice.toggle()),
            )
            .maybe_child(show_invoice().then(|| invoice_details(&offer)))
            .maybe_child((!offer.direct && !failed && !busy()).then(|| RouteChoice {
                offer: offer.clone(),
                routes: routes.read().clone(),
                options,
                chosen,
                tried,
                retry: false,
            }))
            .child(
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .content(Content::flex())
                    .padding((10., 12.))
                    .corner_radius(14.)
                    .background(colors.surface_tertiary)
                    .child(
                        label()
                            .width(Size::flex(1.))
                            .color(colors.text_secondary)
                            .text("Balance"),
                    )
                    .child(
                        label()
                            .color(if offer.enough {
                                colors.text_primary
                            } else {
                                NEGATIVE
                            })
                            .text(if offer.enough {
                                fmt::sats(offer.balance_sat)
                            } else {
                                format!("{} (insufficient)", fmt::sats(offer.balance_sat))
                            }),
                    ),
            )
            .child(action_rows(vec![
                wide_button(if busy() {
                    "Paying…"
                } else if failed {
                    "Retry"
                } else {
                    "Pay"
                })
                .filled()
                // With no route to pay over there is nothing to pay or retry.
                .enabled(offer.enough && !busy() && !locked && chosen.read().is_some())
                .on_press(pay)
                .into_element(),
                wide_button(if busy() { "Close" } else { "Cancel" })
                    .flat()
                    .on_press(move |_| state.set(None))
                    .into_element(),
            ]))
            .into_element()
    }
}

/// Everything the invoice says, and the invoice itself, to check or copy.
fn invoice_details(offer: &PaymentOffer) -> Rect {
    let mut rows: Vec<Rect> = offer
        .fields()
        .into_iter()
        .map(|(name, value)| field(name, value))
        .collect();
    rows.push(field("Invoice", offer.json()));
    card(rows)
}

/// Routes the choice offers besides the direct one.
const ROUTES_OFFERED: usize = 3;

/// The routes an invoice can be paid over, to pick one from; after a failed attempt, the ones
/// around the hops it failed at, with more found for the ones gone. The best route not tried yet
/// is picked to start with.
#[derive(PartialEq)]
struct RouteChoice {
    offer: PaymentOffer,
    routes: Routes,
    /// The routes found so far, best first.
    options: State<Vec<RouteOption>>,
    chosen: State<Option<RouteOption>>,
    tried: State<Vec<RouteOption>>,
    /// An earlier attempt failed.
    retry: bool,
}

impl Component for RouteChoice {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let colors = palette();
        let (mut options, mut chosen, tried) = (self.options, self.chosen, self.tried);
        let mut searching = use_state(|| true);
        let mut error = use_state(|| None::<String>);
        use_future({
            let (engine, offer, routes) = (engine.clone(), self.offer.clone(), self.routes.clone());
            move || {
                let (engine, offer, routes) = (engine.clone(), offer.clone(), routes.clone());
                async move {
                    // Routes over a hop an attempt just failed at are gone.
                    let mut found = engine.around_failed_hops(&offer, options.peek().clone());
                    let routed = found.iter().filter(|o| !o.hops.is_empty()).count();
                    if routed < ROUTES_OFFERED {
                        match engine
                            .more_routes(&routes, &offer, ROUTES_OFFERED - routed)
                            .await
                        {
                            Ok(more) => found.extend(more),
                            Err(e) => error.set(Some(e)),
                        }
                    }
                    let tried = tried.peek();
                    chosen.set(
                        found
                            .iter()
                            .find(|o| !tried.contains(o))
                            .or(found.first())
                            .cloned(),
                    );
                    options.set(found);
                    searching.set(false);
                }
            }
        });

        let shown = options.read();
        let content: Element = match (shown.as_slice(), &*error.read()) {
            ([], _) if searching() => label()
                .color(colors.text_secondary)
                .text(if self.retry {
                    "Looking for other routes…"
                } else {
                    "Looking for routes…"
                })
                .into(),
            // Selectable, to copy the reason out.
            ([], Some(error)) => SelectableText::new()
                .width(Size::fill())
                .color(colors.text_secondary)
                .span(if self.retry {
                    format!("No other route: {error}")
                } else {
                    format!("No route: {error}")
                })
                .into(),
            (routes, _) => {
                let mut list = rect().width(Size::fill()).spacing(4.);
                for option in routes {
                    let selected = chosen.read().as_ref() == Some(option);
                    let (routers, networks) = if option.hops.is_empty() {
                        ("Direct".to_owned(), "Within Liquid".to_owned())
                    } else {
                        (
                            option
                                .hops
                                .iter()
                                .map(|hop| hop.router_name())
                                .collect::<Vec<_>>()
                                .join(" → "),
                            option
                                .hops
                                .first()
                                .map(|hop| fmt::network_name(&hop.from))
                                .into_iter()
                                .chain(option.hops.iter().map(|hop| fmt::network_name(&hop.to)))
                                .collect::<Vec<_>>()
                                .join(" → "),
                        )
                    };
                    let pick = option.clone();
                    list = list.child(
                        rect()
                            .width(Size::fill())
                            .padding((8., 10.))
                            .spacing(2.)
                            .corner_radius(12.)
                            .background(if selected {
                                ACCENT.with_a(40)
                            } else {
                                Color::TRANSPARENT
                            })
                            .cursor(CursorIcon::Pointer)
                            .on_press(move |_| chosen.set(Some(pick.clone())))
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
                                            .text(routers),
                                    )
                                    .child(label().max_lines(1).text(fmt::msat(option.fee_msat))),
                            )
                            .child(
                                label()
                                    .font_size(12.)
                                    .color(colors.text_secondary)
                                    .max_lines(1)
                                    .text_overflow(TextOverflow::Ellipsis)
                                    .text(networks),
                            ),
                    );
                }
                list.into()
            }
        };
        // Only the direct route is listed so far: say how the search for the others goes.
        let others = (!shown.is_empty() && shown.iter().all(|o| o.hops.is_empty()))
            .then(|| match (searching(), &*error.read()) {
                (true, _) => Some("Looking for other routes…".to_owned()),
                (false, Some(error)) => Some(format!("No other route: {error}")),
                (false, None) => None,
            })
            .flatten()
            .map(|text| label().color(colors.text_secondary).text(text));
        rect()
            .width(Size::fill())
            .spacing(4.)
            .child(
                label()
                    .font_size(13.)
                    .color(colors.text_secondary)
                    .text("Route"),
            )
            .child(content)
            .maybe_child(others)
    }
}

/// The route a payment of the sheet went over, once it has one. The routers' names come in after
/// the payment.
#[derive(PartialEq)]
struct PaymentRoute {
    payment_hash: String,
}

impl Component for PaymentRoute {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let colors = palette();
        let mut changed = use_state(|| 0u64);
        use_future({
            let engine = engine.clone();
            move || {
                let mut changes = engine.watch_payments();
                async move {
                    while changes.changed().await.is_ok() {
                        *changed.write() += 1;
                    }
                }
            }
        });
        let _ = changed.read();
        let payment = engine
            .payment(&self.payment_hash)
            .filter(|t| !t.route.is_empty());
        rect().width(Size::fill()).maybe_child(payment.map(|t| {
            let fees = hop_fees_msat(
                &t.route,
                t.invoice
                    .as_ref()
                    .map_or(t.amount_sat * 1000, |i| i.0.body.amount_msat),
            );
            rect()
                .width(Size::fill())
                .spacing(4.)
                .child(
                    label()
                        .font_size(13.)
                        .color(colors.text_secondary)
                        .text("Route"),
                )
                .children(
                    route_rows(&t.route, &fees, t.failed_hop)
                        .into_iter()
                        .map(Rect::into_element),
                )
        }))
    }
}

/// The server offers money: the wallet makes an invoice for it, if the payer accepts.
struct ReceiveCard {
    request: InvoiceRequest,
    state: State<Option<Sheet>>,
    receiving: State<Option<Receiving>>,
    session: Rc<RefCell<CopSession>>,
    peer: Option<String>,
}

impl PartialEq for ReceiveCard {
    fn eq(&self, other: &Self) -> bool {
        self.request == other.request
            && self.state == other.state
            && self.receiving == other.receiving
            && Rc::ptr_eq(&self.session, &other.session)
            && self.peer == other.peer
    }
}

impl Component for ReceiveCard {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let refresh = use_refresh();
        let colors = palette();
        let mut busy = use_state(|| false);
        let mut state = self.state;
        let mut receiving = self.receiving;
        let request = self.request.clone();

        let accept = {
            let (engine, request, session, peer) = (
                engine.clone(),
                request.clone(),
                self.session.clone(),
                self.peer.clone(),
            );
            move |_| {
                busy.set(true);
                let (engine, request, session, peer) = (
                    engine.clone(),
                    request.clone(),
                    session.clone(),
                    peer.clone(),
                );
                let cop_session = session.borrow().session().to_owned();
                spawn(async move {
                    let outcome = engine
                        .invoice_for_offer(
                            request.amount_sat,
                            request.description.clone(),
                            None,
                            peer,
                            Some(cop_session),
                        )
                        .await;
                    bump(refresh);
                    busy.set(false);
                    match outcome {
                        Ok((invoice, payment_hash)) => {
                            session.borrow_mut().send_invoice(invoice);
                            state.set(None);
                            let expires_at = engine
                                .payment(&payment_hash)
                                .map_or(u64::MAX, |t| t.expires_at);
                            receiving.set(Some(Receiving {
                                payment_hash,
                                amount_sat: request.amount_sat,
                                expires_at,
                                status: ReceivingStatus::Waiting,
                            }));
                        }
                        Err(error) => state.set(Some(Sheet::Message(Err(error)))),
                    }
                });
            }
        };

        rect()
            .width(Size::fill())
            .spacing(14.)
            .child(
                label()
                    .font_size(14.)
                    .color(colors.text_secondary)
                    .text(match &self.peer {
                        Some(name) => format!("{name} wants to send you"),
                        None => "Incoming payment offer".to_owned(),
                    }),
            )
            .child(amount(request.amount_sat, 38., POSITIVE))
            .maybe_child(
                request
                    .description
                    .clone()
                    .filter(|d| !d.trim().is_empty())
                    .map(|d| kv_row("Description", d).into_element()),
            )
            .child(
                wide_button(if busy() {
                    "Creating invoice…"
                } else {
                    "Accept"
                })
                .filled()
                .enabled(!busy())
                .on_press(accept),
            )
            .child(
                wide_button("Decline")
                    .flat()
                    .enabled(!busy())
                    .on_press(move |_| state.set(None)),
            )
    }
}
