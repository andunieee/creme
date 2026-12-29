use std::{cell::Cell, collections::HashSet, f32::consts::PI, rc::Rc, time::Duration};

use freya::{animation::*, icons::lucide, prelude::*, router::*};

use crate::{
    back::{BackLayers, is_back, leave},
    engine::{Chain, Engine, TxKind, TxStatus, TxView, store::unix_now},
    fmt,
    motion::{Motion, ease_out, start, time, use_still},
    screens::*,
    state::{FlowRequest, PendingFlow, PendingSend, Refresh, SelectedTx},
    ui::*,
};

/// Room under the dock. On Android the system bar insets are applied as padding on the root
/// element, so less is needed.
const BOTTOM_INSET: f32 = if cfg!(target_os = "android") { 6. } else { 14. };

/// The window width from which the dock becomes a sidebar.
const SIDEBAR_FROM: f32 = 720.;
const SIDEBAR_WIDTH: f32 = 220.;
/// The widest the screens get.
const CONTENT_WIDTH: f32 = 680.;
/// How long the toast for an incoming payment stays up.
const TOAST_DURATION: Duration = Duration::from_secs(6);
/// How long the toast takes to leave.
const TOAST_LEAVE: Duration = Duration::from_millis(220);
/// Older incoming payments turning up in the history are not news.
const TOAST_RECENT_SECS: u64 = 600;

pub fn wallet_theme(dark: bool) -> Theme {
    let mut theme = if dark { dark_theme() } else { light_theme() };
    theme.name = if dark { "dark" } else { "light" };
    let mut colors = ColorsSheet::from_theme(&theme);
    if dark {
        // In night mode the UI sits on deep cassis plum; primary controls are rich cassis
        // berry, and teal (`ACCENT`) is reserved for emphasis.
        colors.primary = CASSIS;
        colors.secondary = CASSIS_DEEP;
        colors.tertiary = Color::from_rgb(132, 42, 114);
        colors.text_inverse = Color::WHITE;
        colors.background = Color::from_rgb(18, 9, 20);
        colors.surface_primary = Color::from_rgb(66, 32, 66);
        colors.surface_secondary = Color::from_rgb(33, 18, 36);
        colors.surface_tertiary = Color::from_rgb(24, 12, 27);
        colors.border = Color::from_rgb(62, 34, 66);
        colors.border_focus = ACCENT;
        colors.text_primary = Color::from_rgb(246, 238, 248);
        colors.text_secondary = Color::from_rgb(174, 148, 180);
        colors.text_placeholder = Color::from_rgb(118, 94, 124);
        colors.text_highlight = ACCENT;
        colors.success = POSITIVE;
        colors.warning = PENDING;
        colors.error = NEGATIVE;
        colors.info = ACCENT;
    } else {
        // In day mode the surfaces are soft lilac-cream and the UI uses deep cassis purple
        // for primary controls and cards, inverted from night mode.
        colors.primary = CASSIS_DEEP;
        colors.secondary = CASSIS;
        colors.tertiary = Color::from_rgb(90, 26, 78);
        colors.text_inverse = Color::WHITE;
        colors.background = Color::from_rgb(247, 242, 248);
        colors.surface_primary = Color::from_rgb(225, 211, 229);
        colors.surface_secondary = Color::WHITE;
        colors.surface_tertiary = Color::from_rgb(238, 229, 241);
        colors.border = Color::from_rgb(221, 207, 226);
        colors.border_focus = ACCENT;
        colors.text_primary = Color::from_rgb(34, 12, 33);
        colors.text_secondary = Color::from_rgb(112, 84, 114);
        colors.text_placeholder = Color::from_rgb(156, 134, 158);
        colors.text_highlight = ACCENT;
        colors.success = Color::from_rgb(13, 148, 136);
        colors.warning = Color::from_rgb(217, 119, 6);
        colors.error = Color::from_rgb(225, 29, 72);
        colors.info = Color::from_rgb(13, 148, 136);
    }
    colors.apply_to(&mut theme);
    theme
}

/// Where the wallet keeps its files: a folder per network, each with its own recovery phrase.
pub(crate) fn data_dir(chain: &Chain) -> std::path::PathBuf {
    let base = base_dir();
    if chain.is_mainnet() {
        base
    } else {
        base.join("testnet")
    }
}

#[cfg(target_os = "android")]
fn base_dir() -> std::path::PathBuf {
    use freya::prelude::GlobalContexts;
    use winit::platform::android::activity::AndroidApp;
    GlobalContexts::get()
        .try_get_context::<AndroidApp>()
        .and_then(|app| app.internal_data_path())
        .unwrap_or_else(|| std::path::PathBuf::from("creme-data"))
}

#[cfg(not(target_os = "android"))]
fn base_dir() -> std::path::PathBuf {
    std::env::var_os("CREME_HOME")
        .map(Into::into)
        .or_else(|| {
            std::env::var_os("XDG_DATA_HOME").map(|d| std::path::PathBuf::from(d).join("creme"))
        })
        .or_else(|| {
            std::env::var_os("HOME").map(|d| std::path::PathBuf::from(d).join(".local/share/creme"))
        })
        .unwrap_or_else(|| std::path::PathBuf::from("creme-data"))
}

pub fn app() -> impl IntoElement {
    use_init_theme(|| wallet_theme(true));
    use_provide_context(BackLayers::default);
    let selected_tx = use_state(|| None::<String>);
    use_provide_context(move || SelectedTx(selected_tx));
    let flow = use_state(|| None);
    use_provide_context(move || PendingFlow(flow));
    let send = use_state(|| None);
    use_provide_context(move || PendingSend(send));
    let refresh = use_state(|| 0u64);
    use_provide_context(move || Refresh(refresh));

    // Opening the wallet takes the database and the node; it happens once, with the first frame.
    let engine = use_hook(|| {
        let chain = Chain::built();
        Engine::start(&data_dir(&chain), chain)
    });
    match engine {
        Ok(engine) => {
            let changes = engine.changes();
            let mut payments = engine.watch_payments();
            let still = use_state({
                let engine = engine.clone();
                move || engine.reduce_motion()
            });
            use_provide_context(move || Motion(still));
            use_provide_context(move || engine.clone());
            // What the wallet did on its own, like a sync finding a payment, shows.
            use_hook(move || {
                spawn(async move {
                    while changes.recv().await.is_ok() {
                        bump(refresh);
                    }
                })
            });
            // A payment the node claims shows right away.
            use_hook(move || {
                spawn(async move {
                    while payments.changed().await.is_ok() {
                        // Edits come in bursts, take them all at once.
                        async_io::Timer::after(Duration::from_millis(500)).await;
                        payments.borrow_and_update();
                        bump(refresh);
                    }
                })
            });
            Router::<Route>::new(RouterConfig::default).into_element()
        }
        Err(error) => rect()
            .expanded()
            .theme_background()
            .padding(24.)
            .spacing(20.)
            .center()
            .child(logo(96.))
            .child(notice(
                format!("The wallet could not start: {error}"),
                NEGATIVE,
            ))
            .into_element(),
    }
}

#[derive(Routable, Clone, PartialEq)]
#[rustfmt::skip]
pub enum Route {
    #[layout(Shell)]
        #[route("/", WalletScreen)]
        Wallet,
        #[route("/send", SendScreen)]
        Send,
        #[route("/receive", ReceiveScreen)]
        Receive,
        #[route("/scan", PayScreen)]
        Pay,
        #[route("/order", OrderScreen)]
        Order,
        #[route("/activity", TransactionsScreen)]
        Transactions,
        #[route("/transaction", TransactionScreen)]
        Transaction,
        #[route("/settings", SettingsScreen)]
        Settings,
}

impl Route {
    /// Whether the screen is opened over a tab, rather than being one.
    fn pushed(&self) -> bool {
        matches!(self, Route::Send | Route::Order | Route::Transaction)
    }

    /// The tab a screen belongs to.
    fn tab(&self) -> Route {
        match self {
            Route::Send => Route::Wallet,
            Route::Order => Route::Pay,
            Route::Transaction => Route::Transactions,
            other => other.clone(),
        }
    }
}

/// Go to a tab, unless there already.
pub fn go(route: Route) {
    if RouterContext::get().current::<Route>() != route {
        let _ = RouterContext::get().replace(route);
    }
}

/// Back to the screen this one was opened from, else to the first tab, else out of the app.
fn back_a_screen() {
    let router = RouterContext::get();
    if router.can_go_back() {
        router.go_back();
    } else if router.current::<Route>() != Route::Wallet {
        let _ = router.replace(Route::Wallet);
    } else {
        leave();
    }
}

#[derive(PartialEq)]
struct Shell;

impl Component for Shell {
    fn render(&self) -> impl IntoElement {
        let colors = palette();
        let insets = crate::insets::use_insets();
        // For the overlays, which cover the window past the padding they are kept clear by here.
        let mut shared_insets = use_provide_context(|| State::create(insets));
        shared_insets.set_if_modified(insets);
        let mut width = use_state(|| 0f32);
        let wide = width() >= SIDEBAR_FROM;
        let pan = crate::insets::use_keyboard_pan(insets);
        let route = use_route::<Route>();
        let layers = use_consume::<BackLayers>();
        let order = use_open_order_provider();
        // The order flow stays open while its page or one of its payments shows.
        use_side_effect(move || {
            let route = RouterContext::get().current::<Route>();
            if !matches!(route, Route::Order | Route::Transaction) {
                order.close();
            }
        });
        // A `cop://` link the app was opened with opens its order.
        let mut pending_order = use_consume::<PendingFlow>().0;
        use_future(move || async move {
            loop {
                let link = crate::links::next().await;
                let uri = match freya_cop::CopUri::parse(&link) {
                    Ok(uri) => uri,
                    Err(e) => {
                        log::warn!("Not opening {link}: {e}");
                        continue;
                    }
                };
                let router = RouterContext::get();
                if matches!(router.current::<Route>(), Route::Order) {
                    // The order screen opens the pending flow as it mounts: leave it first.
                    let _ = router.replace(Route::Pay);
                    async_io::Timer::after(Duration::from_millis(50)).await;
                }
                pending_order.set(Some(FlowRequest { uri, session: None }));
                let _ = router.push(Route::Order);
                #[cfg(not(target_os = "android"))]
                Platform::get().focus_window(Platform::window_id());
            }
        });

        // On wide windows the screens keep a readable width, centered.
        let outlet = rect()
            .key("outlet")
            .width(if wide { Size::flex(1.) } else { Size::fill() })
            .height(if wide { Size::fill() } else { Size::flex(1.) })
            .cross_align(Alignment::center())
            .offset_y(-pan)
            .child(
                rect()
                    .width(Size::fill())
                    .max_width(Size::px(CONTENT_WIDTH))
                    .height(Size::fill())
                    // A screen of its own each time the route changes, so it comes in.
                    .child(
                        rect()
                            .key(std::mem::discriminant(&route))
                            .expanded()
                            .child(Enter {
                                pushed: route.pushed(),
                                child: Outlet::<Route>::new().into_element(),
                            }),
                    )
                    .child(ArrivalToast),
            );

        let root = rect()
            .native_router()
            .expanded()
            .content(Content::flex())
            .theme_background()
            .theme_color()
            .padding((insets.top, insets.right, insets.bottom, insets.left))
            .on_sized(move |e: Event<SizedEventData>| width.set_if_modified(e.area.width()))
            .on_global_key_down(move |e: Event<KeyboardEventData>| {
                if is_back(&e) && !layers.close_top() {
                    back_a_screen();
                }
            });
        if wide {
            let sidebar = rect()
                .key("nav")
                .width(Size::px(SIDEBAR_WIDTH))
                .height(Size::fill())
                .padding((20., 14., 20., 14.))
                .spacing(4.)
                .background(colors.surface_tertiary)
                .border(
                    Border::new()
                        .fill(colors.border)
                        .width(BorderWidth {
                            right: 1.,
                            ..Default::default()
                        })
                        .alignment(BorderAlignment::Inner),
                )
                .child(
                    rect()
                        .horizontal()
                        .spacing(10.)
                        .cross_align(Alignment::center())
                        .margin((0., 6., 22., 6.))
                        .child(logo(40.))
                        .child(
                            label()
                                .font_size(24.)
                                .font_weight(FontWeight::EXTRA_BOLD)
                                .text("Crème"),
                        ),
                )
                .child(SideTab::new(Route::Wallet, "Wallet", lucide::wallet))
                .child(SideTab::new(Route::Pay, "Scan & pay", lucide::scan_line))
                .child(SideTab::new(
                    Route::Receive,
                    "Receive",
                    lucide::arrow_down_left,
                ))
                .child(SideTab::new(Route::Transactions, "Activity", lucide::list))
                .child(SideTab::new(Route::Settings, "Settings", lucide::settings));
            root.horizontal().child(sidebar).child(outlet)
        } else {
            root.child(outlet).child(Dock.into_element())
        }
    }
}

/// Whether `tx` brought money in: a Cassis payment once it is claimed, a chain one as soon as it
/// is seen.
fn counts(tx: &TxView) -> bool {
    match tx.kind {
        TxKind::CassisReceived => tx.status == TxStatus::Done,
        TxKind::Received => tx.status != TxStatus::Failed,
        _ => false,
    }
}

/// A screen coming in: pushed ones from the right, tabs fading up into place.
#[derive(PartialEq)]
struct Enter {
    pushed: bool,
    child: Element,
}

impl Component for Enter {
    fn render(&self) -> impl IntoElement {
        let still = use_still();
        let enter = use_animation(move |conf| {
            conf.on_creation(start(still));
            AnimNum::new(0., 1.).time(time(still, 240))
        });
        let p = ease_out(enter.get().value());
        rect()
            .expanded()
            .opacity(p)
            .offset_x(if self.pushed { (1. - p) * 36. } else { 0. })
            .offset_y(if self.pushed { 0. } else { (1. - p) * 8. })
            .child(self.child.clone())
    }
}

/// The incoming payments a toast tells about.
#[derive(Clone, PartialEq)]
struct Arrival {
    id: u64,
    txs: Vec<TxView>,
}

/// A toast for each payment that arrives, whatever screen is open and wherever it came from.
#[derive(PartialEq)]
struct ArrivalToast;

impl Component for ArrivalToast {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let refresh = use_refresh();
        let selected = use_consume::<SelectedTx>().0;
        // The incoming payments seen so far, none until the history is first read: the ones it
        // has are old news.
        let mut seen = use_state(|| None::<HashSet<String>>);
        let mut shown = use_state(|| None::<Arrival>);
        let mut leaving = use_state(|| false);
        let mut count = use_state(|| 0u64);

        use_side_effect(move || {
            let _ = refresh();
            let engine = engine.clone();
            spawn(async move {
                let Ok(txs) = engine.transactions().await else {
                    return;
                };
                let now = unix_now();
                let incoming: HashSet<String> = txs
                    .iter()
                    .filter(|tx| counts(tx))
                    .map(|tx| tx.id.clone())
                    .collect();
                let fresh: Vec<TxView> = match &*seen.peek() {
                    Some(seen) => txs
                        .into_iter()
                        .filter(|tx| {
                            counts(tx)
                                && !seen.contains(&tx.id)
                                && now.saturating_sub(tx.at) < TOAST_RECENT_SECS
                        })
                        .collect(),
                    None => Vec::new(),
                };
                if seen.peek().as_ref() != Some(&incoming) {
                    seen.set(Some(incoming));
                }
                if fresh.is_empty() {
                    return;
                }
                let id = *count.peek() + 1;
                count.set(id);
                leaving.set(false);
                shown.set(Some(Arrival { id, txs: fresh }));
                async_io::Timer::after(TOAST_DURATION).await;
                if shown.peek().as_ref().is_some_and(|a| a.id == id) {
                    leaving.set(true);
                    async_io::Timer::after(TOAST_LEAVE).await;
                    if shown.peek().as_ref().is_some_and(|a| a.id == id) {
                        shown.set(None);
                    }
                }
            });
        });

        let Some(arrival) = shown.read().clone() else {
            return rect().into_element();
        };
        rect()
            .key(arrival.id)
            .layer(Layer::Overlay)
            .position(Position::new_absolute().top(0.).left(0.))
            .width(Size::func(|ctx| Some(ctx.parent)))
            .child(ToastCard {
                arrival,
                leaving: leaving(),
                shown,
                selected,
            })
            .into_element()
    }
}

/// The toast of one arrival: it drops in, drains a bar along its bottom while it stays up, and
/// rises away as it goes.
#[derive(PartialEq)]
struct ToastCard {
    arrival: Arrival,
    leaving: bool,
    shown: State<Option<Arrival>>,
    selected: State<Option<String>>,
}

impl Component for ToastCard {
    fn render(&self) -> impl IntoElement {
        let colors = palette();
        let still = use_still();
        let enter = use_animation(move |conf| {
            conf.on_creation(start(still));
            AnimNum::new(0., 1.)
                .time(time(still, 420))
                .ease(Ease::Out)
                .function(Function::Back)
        });
        let drain = use_animation(|conf| {
            conf.on_creation(OnCreation::Run);
            AnimNum::new(1., 0.).duration(TOAST_DURATION)
        });
        let leave = use_animation_with_dependencies(&self.leaving, move |conf, &leaving| {
            conf.on_change(OnChange::Rerun);
            AnimNum::new(0., if leaving { 1. } else { 0. })
                .duration(if still { Duration::ZERO } else { TOAST_LEAVE })
                .ease(Ease::In)
                .function(Function::Quad)
        });
        let (enter, drain, leave) = (
            enter.get().value(),
            drain.get().value(),
            leave.get().value(),
        );

        let arrival = &self.arrival;
        let total: u64 = arrival.txs.iter().map(|tx| tx.amount_sat).sum();
        let detail = match arrival.txs.as_slice() {
            [tx] => match tx.kind {
                TxKind::CassisReceived => tx
                    .payer_note
                    .clone()
                    .unwrap_or_else(|| tx.description.clone()),
                _ if tx.status == TxStatus::Pending => {
                    format!("{} · unconfirmed", tx.description)
                }
                _ => tx.description.clone(),
            },
            txs => format!("{} payments", txs.len()),
        };
        let single = match arrival.txs.as_slice() {
            [tx] => Some(tx.id.clone()),
            _ => None,
        };
        let (mut shown, mut selected) = (self.shown, self.selected);

        rect()
            .width(Size::fill())
            .padding((12., 16.))
            .offset_y((enter - 1.) * 90. - leave * 90.)
            .opacity(enter.clamp(0., 1.) * (1. - leave))
            .child(
                rect()
                    .width(Size::fill())
                    .corner_radius(16.)
                    .overflow(Overflow::Clip)
                    .background(colors.surface_primary)
                    .shadow(float_shadow())
                    .cursor(CursorIcon::Pointer)
                    .on_press(move |_| {
                        shown.set(None);
                        if let Some(id) = single.clone() {
                            selected.set(Some(id));
                            let _ = RouterContext::get().push(Route::Transaction);
                        }
                    })
                    .child(
                        rect()
                            .horizontal()
                            .width(Size::fill())
                            .content(Content::flex())
                            .cross_align(Alignment::center())
                            .spacing(12.)
                            .padding((12., 14.))
                            .child(icon_badge(
                                lucide::arrow_down_left(),
                                36.,
                                POSITIVE,
                                POSITIVE.with_a(40),
                            ))
                            .child(
                                rect()
                                    .width(Size::flex(1.))
                                    .spacing(2.)
                                    .child(
                                        label()
                                            .font_weight(FontWeight::BOLD)
                                            .text(format!("Received {}", fmt::sats(total))),
                                    )
                                    .child(
                                        label()
                                            .font_size(12.)
                                            .color(colors.text_secondary)
                                            .max_lines(1)
                                            .text_overflow(TextOverflow::Ellipsis)
                                            .text(detail),
                                    ),
                            ),
                    )
                    // How long the toast stays up, running out.
                    .maybe(!still, |el| {
                        el.child(
                            rect()
                                .width(Size::percent(drain * 100.))
                                .height(Size::px(3.))
                                .background(POSITIVE.with_a(200)),
                        )
                    }),
            )
    }
}

/// The dock at the bottom of narrow windows: four tabs around a raised scan button.
#[derive(PartialEq)]
struct Dock;

impl Component for Dock {
    fn render(&self) -> impl IntoElement {
        // Where the mark under the active tab sits, from the dock's top.
        const MARK_TOP: f32 = 44.5;
        const MARK_WIDTH: f32 = 16.;
        let colors = palette();
        let current = use_route::<Route>().tab();
        let scanning = current == Route::Pay;
        let slot = DOCK_TABS
            .iter()
            .position(|tab| *tab == current)
            .unwrap_or(0);
        let still = use_still();

        // The mark slides from tab to tab, and shrinks away under the scan button.
        let mut width = use_state(|| 0f32);
        let at = use_hook(|| Rc::new(Cell::new((slot as f32, 0f32))));
        let mark = use_animation_with_dependencies(&slot, {
            let at = at.clone();
            move |conf, &slot| {
                conf.on_creation(OnCreation::Finish);
                conf.on_change(OnChange::Rerun);
                let (x, w) = at.get();
                let target = if DOCK_TABS[slot] == Route::Pay {
                    0.
                } else {
                    MARK_WIDTH
                };
                (
                    AnimNum::new(x, slot as f32)
                        .time(time(still, 300))
                        .ease(Ease::Out)
                        .function(Function::Cubic),
                    AnimNum::new(w, target)
                        .time(time(still, 300))
                        .ease(Ease::Out)
                        .function(Function::Cubic),
                )
            }
        });
        let (x, mark_width) = mark.get().value();
        at.set((x, mark_width));
        // The scan button breathes twice as the wallet shows, to say it is there.
        let breath =
            use_animation_with_dependencies(&(current == Route::Wallet), move |conf, &home| {
                conf.on_creation(if home {
                    start(still)
                } else {
                    OnCreation::Finish
                });
                conf.on_change(if home {
                    OnChange::Rerun
                } else {
                    OnChange::Finish
                });
                AnimNum::new(0., 1.).time(time(still, 2600))
            });
        let glow = (1. - (breath.get().value() * 4. * PI).cos()) / 2.;

        let tab = |route: Route, glyph: fn() -> Bytes| {
            let active = current == route;
            rect()
                .width(Size::flex(1.))
                .height(Size::fill())
                .center()
                .spacing(5.)
                .cursor(CursorIcon::Pointer)
                .on_press(move |_| go(route.clone()))
                .child(icon(
                    glyph(),
                    23.,
                    if active {
                        ACCENT
                    } else {
                        colors.text_secondary
                    },
                ))
                // Room for the mark, which slides over all of them.
                .child(rect().height(Size::px(3.)))
                .into_element()
        };
        let slot_width = (width() - 12.) / DOCK_TABS.len() as f32;
        let scan_color = if scanning { ACCENT } else { colors.primary };
        rect()
            .key("nav")
            .width(Size::fill())
            .padding((6., 14., BOTTOM_INSET, 14.))
            .child(
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .height(Size::px(64.))
                    .content(Content::flex())
                    .cross_align(Alignment::center())
                    .padding((0., 6.))
                    .corner_radius(32.)
                    .background(colors.surface_secondary)
                    .border(
                        Border::new()
                            .fill(colors.border)
                            .width(1.)
                            .alignment(BorderAlignment::Inner),
                    )
                    .shadow(float_shadow())
                    .on_sized(move |e: Event<SizedEventData>| width.set_if_modified(e.area.width()))
                    .maybe(width() > 0., |el| {
                        el.child(
                            rect()
                                .position(
                                    Position::new_absolute()
                                        .top(MARK_TOP)
                                        .left(slot_width * (x + 0.5) - mark_width / 2.),
                                )
                                .width(Size::px(mark_width))
                                .height(Size::px(3.))
                                .corner_radius(2.)
                                .background(ACCENT),
                        )
                    })
                    .child(tab(Route::Wallet, lucide::wallet))
                    .child(tab(Route::Transactions, lucide::list))
                    .child(
                        rect().width(Size::flex(1.)).center().child(
                            rect()
                                .width(Size::px(54.))
                                .height(Size::px(54.))
                                .corner_radius(27.)
                                .center()
                                .background(scan_color)
                                .shadow(
                                    Shadow::new()
                                        .y(4.)
                                        .blur(14. + 10. * glow)
                                        .spread(5. * glow)
                                        .color(scan_color.with_af32(0.35 + 0.3 * glow)),
                                )
                                .cursor(CursorIcon::Pointer)
                                .on_press(|_| go(Route::Pay))
                                .child(icon(lucide::scan_line(), 26., Color::WHITE)),
                        ),
                    )
                    .child(tab(Route::Receive, lucide::arrow_down_left))
                    .child(tab(Route::Settings, lucide::settings)),
            )
    }
}

/// The tabs of the dock, in order.
const DOCK_TABS: [Route; 5] = [
    Route::Wallet,
    Route::Transactions,
    Route::Pay,
    Route::Receive,
    Route::Settings,
];

#[derive(PartialEq)]
struct SideTab {
    route: Route,
    label: &'static str,
    icon: Bytes,
}

impl SideTab {
    fn new(route: Route, label: &'static str, icon: fn() -> Bytes) -> Self {
        Self {
            route,
            label,
            icon: icon(),
        }
    }
}

impl Component for SideTab {
    fn render(&self) -> impl IntoElement {
        let colors = palette();
        let active = use_route::<Route>().tab() == self.route;
        let color = if active {
            ACCENT
        } else {
            colors.text_secondary
        };
        let route = self.route.clone();
        rect()
            .horizontal()
            .width(Size::fill())
            .padding((11., 12.))
            .spacing(12.)
            .cross_align(Alignment::center())
            .corner_radius(14.)
            .maybe(active, |el| el.background(ACCENT.with_a(30)))
            .cursor(CursorIcon::Pointer)
            .on_press(move |_| go(route.clone()))
            .child(icon(self.icon.clone(), 20., color))
            .child(
                label()
                    .font_size(15.)
                    .font_weight(if active {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .color(if active {
                        colors.text_primary
                    } else {
                        colors.text_secondary
                    })
                    .text(self.label),
            )
    }
}
