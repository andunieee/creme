use freya::prelude::*;

use crate::{
    engine::{Amount, Currency, LinkTerms},
    fmt,
    screens::avatar,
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
    /// The link, the amount it asks for (`None` if the payer chooses it) and the currency the
    /// payer types it in.
    Waiting(String, Option<Amount>, Option<Currency>),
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
        let colors = palette();
        let amount = use_state(|| 0u64);
        // An amount of fiat instead, turned into sats when the payer asks for the invoice. When the
        // payer chooses, they type it in the currency.
        let in_fiat = use_state(|| false);
        let fiat_text = use_state(String::new);
        let memo = use_state(String::new);
        // Whether the payer chooses the amount, and the page of the link asks them for it.
        let payer_chooses = use_state(|| false);
        // Whether the link shows the payer the name and picture of the settings.
        let mut with_identity = use_state(|| false);
        // Whether the page lets the payer leave a note.
        let mut with_note = use_state(|| false);
        // Whether the link may start any number of flows. Unset until switched: it then follows
        // what the link asks for.
        let mut reuse = use_state(|| None::<bool>);
        let identity = use_state({
            let engine = engine.clone();
            move || engine.identity()
        });
        let currency = use_state({
            let engine = engine.clone();
            move || engine.currency()
        });
        let has_identity = !identity.read().is_empty();
        // A link that shows who is paid and lets the payer choose suits being printed and shared.
        let reusable = reuse().unwrap_or(payer_chooses() && has_identity);
        let mut stage = use_state(|| Stage::Asking);
        let mut busy = use_state(|| false);

        // The price, to say what the fiat amount is in sats now.
        let price = use_future({
            let engine = engine.clone();
            move || {
                let (engine, wanted) = (engine.clone(), in_fiat());
                async move {
                    match wanted {
                        true => Some(engine.price(currency()).await),
                        false => None,
                    }
                }
            }
        });

        let typed = fiat_text.read().trim().to_owned();
        let (link_amount, amount_error) = match (payer_chooses(), in_fiat()) {
            (true, _) => (None, None),
            (false, false) => ((amount() > 0).then(|| Amount::Sats(amount())), None),
            (false, true) => match fmt::parse_fiat(&typed, currency()) {
                Some(value) => ((value > 0.).then(|| Amount::Fiat(value, currency())), None),
                None if currency().decimals() == 0 => (None, Some("Enter a whole number of yen")),
                None => (None, Some("Enter an amount, up to 2 decimals")),
            },
        };
        let valid = payer_chooses() || link_amount.is_some();

        let create = {
            let engine = engine.clone();
            move |_| {
                if !valid || busy() {
                    return;
                }
                let description = memo.read().trim().to_owned();
                let typed_in = (payer_chooses() && in_fiat()).then(|| currency());
                let terms = LinkTerms {
                    amount: link_amount,
                    currency: typed_in,
                    description: (!description.is_empty()).then_some(description),
                    identity: payer_chooses() && has_identity && with_identity(),
                    note: payer_chooses() && with_note(),
                    reuse: reusable,
                };
                busy.set(true);
                let engine = engine.clone();
                spawn(async move {
                    // Payments that come in show wherever the app is, see the shell's toast.
                    match engine.receive_link(terms).await {
                        Ok(uri) => stage.set(Stage::Waiting(uri, link_amount, typed_in)),
                        Err(e) => stage.set(Stage::Failed(e)),
                    }
                    busy.set(false);
                });
            }
        };

        match stage.read().clone() {
            Stage::Asking => {
                let fiat_hint = match (amount_error, link_amount, &*price.state().read()) {
                    (Some(error), _, _) => Some((error.to_owned(), NEGATIVE)),
                    (None, Some(Amount::Fiat(value, currency)), FutureState::Fulfilled(Some(Ok(price)))) => Some((
                        format!(
                            "1 BTC = {} now, so {} is {}. The rate is taken again when the payer asks for the invoice.",
                            fmt::fiat(*price, currency),
                            fmt::fiat(value, currency),
                            fmt::sats((value / price * 100_000_000.).round() as u64),
                        ),
                        colors.text_secondary,
                    )),
                    (None, Some(Amount::Fiat(..)), FutureState::Fulfilled(Some(Err(e)))) => Some((
                        format!("No exchange rate right now: {e}"),
                        NEGATIVE,
                    )),
                    (None, Some(Amount::Fiat(..)), _) => {
                        Some(("Waiting for the exchange rate…".to_owned(), colors.text_secondary))
                    }
                    _ => None,
                };
                rect()
                    .width(Size::fill())
                    .spacing(16.)
                    .child(segmented(
                        payer_chooses,
                        &[(false, "Set the amount"), (true, "Payer chooses")],
                    ))
                    .child(segmented(
                        in_fiat,
                        &[(false, "sat"), (true, currency().code())],
                    ))
                    .maybe(payer_chooses() && in_fiat(), |el| {
                        el.child(
                            paragraph()
                                .width(Size::fill())
                                .font_size(12.)
                                .color(colors.text_secondary)
                                .span(format!(
                                    "The payer types an amount in {}, and sees it in sats at the rate of the moment.",
                                    currency()
                                )),
                        )
                    })
                    .maybe(!payer_chooses() && !in_fiat(), |el| {
                        el.child(AmountKeypad {
                            amount,
                            presets: PRESETS,
                            all: None,
                        })
                    })
                    .maybe(!payer_chooses() && in_fiat(), |el| {
                        el.child(
                            Input::new(fiat_text)
                                .width(Size::fill())
                                .placeholder(if currency().decimals() == 0 {
                                    "e.g. 1500"
                                } else {
                                    "e.g. 12.50"
                                }),
                        )
                        .maybe_child(fiat_hint.map(|(text, color)| {
                            paragraph()
                                .width(Size::fill())
                                .font_size(12.)
                                .color(color)
                                .span(text)
                        }))
                    })
                    .child(
                        Input::new(memo)
                            .width(Size::fill())
                            .placeholder("What it is for (optional)"),
                    )
                    .child({
                        let identity = identity.read().clone();
                        rect()
                            .width(Size::fill())
                            .background(colors.surface_secondary)
                            .corner_radius(16.)
                            .padding((4., 14.))
                            .maybe_child(payer_chooses().then(|| option_row(
                                    "Include identity",
                                    if has_identity {
                                        "Show the payer your name and picture"
                                    } else {
                                        "Set up a name or picture in Settings first"
                                    },
                                    Switch::new(WritableSetter::new(
                                        has_identity && with_identity(),
                                        move |on| with_identity.set(on),
                                    ))
                                    .enabled(has_identity)
                                    .cursor(CursorIcon::Pointer),
                                )))
                            .maybe_child((payer_chooses() && has_identity && with_identity()).then(|| {
                                identity_sample(&identity.name, identity.picture_bytes())
                            }))
                            .maybe_child(payer_chooses().then(divider))
                            .maybe_child(payer_chooses().then(|| option_row(
                                "Let the payer leave a note",
                                "Kept with the payment, not in the invoice",
                                Switch::new(WritableSetter::new(with_note(), move |on| {
                                    with_note.set(on)
                                }))
                                .cursor(CursorIcon::Pointer),
                            )))
                            .maybe_child(payer_chooses().then(divider))
                            .child(option_row(
                                "Allow reuse",
                                if reusable {
                                    "Each scan starts a new payment"
                                } else {
                                    "Scanning it again goes back to the same payment"
                                },
                                Switch::new(WritableSetter::new(reusable, move |on| {
                                    reuse.set(Some(on))
                                }))
                                .cursor(CursorIcon::Pointer),
                            ))
                    })
                    .child(
                        wide_button(if busy() {
                            "Making the link…"
                        } else {
                            "Create link"
                        })
                        .filled()
                        .enabled(valid && !busy())
                        .on_press(create),
                    )
                    .into_element()
            }
            Stage::Waiting(uri, asked, typed_in) => rect()
                .width(Size::fill())
                .spacing(16.)
                .cross_align(Alignment::center())
                .child(match asked {
                    Some(Amount::Sats(sats)) => amount_heading(sats).into_element(),
                    Some(Amount::Fiat(value, currency)) => label()
                        .font_size(28.)
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .text(fmt::fiat(value, currency))
                        .into_element(),
                    None => label()
                        .font_size(28.)
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .text(match typed_in {
                            Some(currency) => format!("Any amount in {currency}"),
                            None => "Any amount".to_owned(),
                        })
                        .into_element(),
                })
                .child(QrCard { data: uri })
                .child(
                    label()
                        .width(Size::fill())
                        .font_size(13.)
                        .color(colors.text_secondary)
                        .text_align(TextAlign::Center)
                        .text(
                            "Keep Crème open until you are paid: the link is answered from here. Each payment shows as it arrives.",
                        ),
                )
                .child(
                    wide_button("New link")
                        .flat()
                        .on_press(move |_| stage.set(Stage::Asking)),
                )
                .into_element(),
            Stage::Failed(error) => rect()
                .width(Size::fill())
                .spacing(12.)
                .child(notice(error, NEGATIVE))
                .child(
                    wide_button("Try again")
                        .outline()
                        .on_press(move |_| stage.set(Stage::Asking)),
                )
                .into_element(),
        }
    }
}

/// A switch, with what it does.
fn option_row(title: &'static str, subtitle: &'static str, switch: Switch) -> Rect {
    let colors = palette();
    rect()
        .horizontal()
        .width(Size::fill())
        .content(Content::flex())
        .cross_align(Alignment::center())
        .spacing(12.)
        .padding((12., 0.))
        .child(
            rect()
                .width(Size::flex(1.))
                .spacing(2.)
                .child(label().text(title))
                .child(
                    paragraph()
                        .width(Size::fill())
                        .font_size(12.)
                        .color(colors.text_secondary)
                        .span(subtitle),
                ),
        )
        .child(switch)
}

/// What the payer will see of the identity.
fn identity_sample(name: &Option<String>, picture: Option<Vec<u8>>) -> Rect {
    let colors = palette();
    let name = name.clone().unwrap_or_default();
    rect()
        .horizontal()
        .width(Size::fill())
        .cross_align(Alignment::center())
        .spacing(10.)
        .padding((0., 0., 12., 0.))
        .child(avatar(&name, picture.as_deref(), 36.))
        .child(
            rect()
                .spacing(2.)
                .child(
                    label()
                        .font_size(11.)
                        .color(colors.text_secondary)
                        .text("The payer sees"),
                )
                .child(label().text(if name.is_empty() {
                    "Pay".to_owned()
                } else {
                    format!("Pay {name}")
                })),
        )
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
