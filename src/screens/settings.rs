use freya::{icons::lucide, prelude::*};

use crate::{
    app::wallet_theme,
    engine::{Currency, Identity, normalize_relay},
    motion::Motion,
    picture,
    screens::{GatewaySettings, avatar},
    ui::*,
};

#[derive(PartialEq)]
pub struct SettingsScreen;

impl Component for SettingsScreen {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let mut show_phrase = use_state(|| false);
        let relays = use_state({
            let engine = engine.clone();
            move || engine.relays().join(", ")
        });
        let mut relay_message = use_state(|| None::<Result<String, String>>);
        let currency = use_state({
            let engine = engine.clone();
            move || engine.currency()
        });
        use_side_effect({
            let engine = engine.clone();
            move || {
                let chosen = currency();
                if engine.currency() != chosen
                    && let Err(e) = engine.set_currency(chosen)
                {
                    tracing::warn!("could not save the currency: {e}");
                }
            }
        });
        let mut theme = use_theme();
        let dark = use_state(|| theme.read().name == "dark");
        // The look follows the choice at once.
        use_side_effect(move || {
            let dark = dark();
            theme.set(wallet_theme(dark));
        });

        let phrase = if show_phrase() {
            engine.recovery_phrase()
        } else {
            "•••• •••• •••• •••• •••• •••• •••• •••• •••• •••• •••• ••••".to_owned()
        };
        let chain = engine.chain().clone();

        ScrollView::new()
            .width(Size::fill())
            .height(Size::fill())
            .child(page_header("Settings", false))
            .child(
                rect()
                    .width(Size::fill())
                    .padding((4., 16., 24., 16.))
                    .spacing(22.)
                    .child(
                        rect()
                            .width(Size::fill())
                            .spacing(10.)
                            .child(heading("Theme"))
                            .child(segmented(dark, &[(true, "Dark"), (false, "Light")])),
                    )
                    .child(section("Motion", MotionSettings))
                    .child(
                        rect()
                            .width(Size::fill())
                            .spacing(10.)
                            .child(heading("Fiat currency"))
                            .child(segmented(currency, &Currency::ALL.map(|c| (c, c.code())))),
                    )
                    .child(section("Identity", IdentitySettings))
                    .child(section("Get paid while closed", GatewaySettings))
                    .child(section(
                        "Recovery phrase",
                        rect()
                            .width(Size::fill())
                            .padding((12., 0.))
                            .spacing(10.)
                            .child(if show_phrase() {
                                SelectableText::new().span(phrase).into_element()
                            } else {
                                label().text(phrase).into_element()
                            })
                            .child(
                                button()
                                    .outline()
                                    .on_press(move |_| show_phrase.set(!show_phrase()))
                                    .child(if show_phrase() { "Hide" } else { "Show" }),
                            ),
                    ))
                    .child(section(
                        "Routing relays",
                        rect()
                            .width(Size::fill())
                            .padding((12., 0.))
                            .spacing(10.)
                            .child(
                                Input::new(relays)
                                    .width(Size::fill())
                                    .placeholder("nos.lol, relay.primal.net"),
                            )
                            .maybe_child(relay_message.read().clone().map(|m| match m {
                                Ok(text) => notice(text, POSITIVE),
                                Err(text) => notice(text, NEGATIVE),
                            }))
                            .child(
                                rect()
                                    .horizontal()
                                    .width(Size::fill())
                                    .content(Content::flex())
                                    .spacing(8.)
                                    .child(
                                        button()
                                            .width(Size::flex(1.))
                                            .filled()
                                            .on_press({
                                                let engine = engine.clone();
                                                move |_| {
                                                    let list: Vec<String> = relays
                                                        .read()
                                                        .split(|c: char| {
                                                            c == ',' || c.is_whitespace()
                                                        })
                                                        .filter_map(normalize_relay)
                                                        .collect();
                                                    relay_message.set(Some(
                                                        engine
                                                            .set_relays(list)
                                                            .map(|_| "Saved.".to_owned()),
                                                    ));
                                                }
                                            })
                                            .child("Save"),
                                    )
                                    .child(
                                        button()
                                            .width(Size::flex(1.))
                                            .outline()
                                            .on_press({
                                                let mut relays = relays;
                                                let defaults = chain.default_relays();
                                                move |_| {
                                                    relays.set(defaults.join(", "));
                                                    relay_message.set(None);
                                                }
                                            })
                                            .child("Defaults"),
                                    ),
                            ),
                    ))
                    .child(section(
                        "About",
                        rect()
                            .width(Size::fill())
                            .child(field("Network", format!("{} ({})", chain.name(), chain.id)))
                            .child(divider())
                            .child(field("Chain data", chain.esplora_url))
                            .child(divider())
                            .child(field("Wallet sync", chain.waterfalls_url))
                            .child(divider())
                            .child(field("Cassis node", engine.node_id()))
                            .child(divider())
                            .child(field("Data", engine.data_dir().display().to_string())),
                    ))
                    .child(
                        rect()
                            .width(Size::fill())
                            .padding((8., 0.))
                            .spacing(6.)
                            .center()
                            .child(logo(56.)),
                    ),
            )
    }
}

/// Whether the screens animate, kept for the next time the wallet opens.
#[derive(PartialEq)]
struct MotionSettings;

impl Component for MotionSettings {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let colors = palette();
        let Some(Motion(mut still)) = use_try_consume::<Motion>() else {
            return rect().into_element();
        };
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
                    .child(label().text("Reduce motion"))
                    .child(
                        label()
                            .font_size(12.)
                            .color(colors.text_secondary)
                            .text("Screens change without animating"),
                    ),
            )
            .child(
                Switch::new(WritableSetter::new(still(), move |on| {
                    if let Err(e) = engine.set_reduce_motion(on) {
                        tracing::warn!("could not save the motion setting: {e}");
                    }
                    still.set(on);
                }))
                .cursor(CursorIcon::Pointer),
            )
            .into_element()
    }
}

/// The name and picture the payment portal shows payers, for the links that include them.
#[derive(PartialEq)]
struct IdentitySettings;

impl Component for IdentitySettings {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let identity = use_state({
            let engine = engine.clone();
            move || engine.identity()
        });
        let name = use_state(|| identity.peek().name.clone().unwrap_or_default());
        let mut error = use_state(|| None::<String>);
        let mut busy = use_state(|| false);
        let colors = palette();

        // Kept as it changes.
        let save = {
            let engine = engine.clone();
            move |new: Identity, mut error: State<Option<String>>| {
                if let Err(e) = engine.set_identity(&new) {
                    error.set(Some(e));
                }
                let mut identity = identity;
                identity.set(new);
            }
        };

        use_side_effect({
            let save = save.clone();
            move || {
                let typed = name.read().trim().to_owned();
                let typed = (!typed.is_empty()).then_some(typed);
                if identity.peek().name != typed {
                    let new = Identity {
                        name: typed,
                        ..identity.peek().clone()
                    };
                    save(new, error);
                }
            }
        });

        let choose = {
            let (engine, save) = (engine.clone(), save.clone());
            // Under this component's scope: by default the task would belong to the button, which
            // the loader replaces as soon as `busy` is set, cancelling it.
            EventHandler::new_current(move |_| {
                if busy() {
                    return;
                }
                busy.set(true);
                let (engine, save) = (engine.clone(), save.clone());
                spawn(async move {
                    let compressed = match picture::pick().await {
                        Some(bytes) => Some(
                            engine
                                .run(async move {
                                    tokio::task::spawn_blocking(move || picture::compress(&bytes))
                                        .await
                                        .unwrap_or_else(|e| Err(e.to_string()))
                                })
                                .await,
                        ),
                        None => None,
                    };
                    busy.set(false);
                    match compressed {
                        Some(Ok(url)) => {
                            error.set(None);
                            let new = Identity {
                                picture: Some(url),
                                ..identity.peek().clone()
                            };
                            save(new, error);
                        }
                        Some(Err(e)) => error.set(Some(e)),
                        None => {}
                    }
                });
            })
        };

        let current = identity.read().clone();
        let shown_name = current.name.clone().unwrap_or_default();
        rect()
            .width(Size::fill())
            .child(
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .content(Content::flex())
                    .cross_align(Alignment::center())
                    .spacing(12.)
                    .padding((12., 0.))
                    .child(match current.picture_bytes() {
                        Some(bytes) => avatar(&shown_name, Some(&bytes), 56.),
                        None => icon_badge(
                            lucide::user_round(),
                            56.,
                            colors.text_secondary,
                            colors.border,
                        ),
                    })
                    .child(rect().width(Size::flex(1.)))
                    .child(if busy() {
                        CircularLoader::new().size(22.).into_element()
                    } else {
                        rect()
                            .horizontal()
                            .spacing(8.)
                            .maybe_child(current.picture.is_some().then(|| {
                                let save = save.clone();
                                button()
                                    .outline()
                                    .on_press(move |_| {
                                        let new = Identity {
                                            picture: None,
                                            ..identity.peek().clone()
                                        };
                                        save(new, error);
                                    })
                                    .child("Remove")
                            }))
                            .child(button().filled().on_press(choose).child(
                                if current.picture.is_some() {
                                    "Change"
                                } else {
                                    "Upload"
                                },
                            ))
                            .into_element()
                    }),
            )
            .maybe_child(error.read().clone().map(|e| {
                rect()
                    .width(Size::fill())
                    .padding((0., 0., 8., 0.))
                    .child(notice(e, NEGATIVE))
            }))
            .child(divider())
            .child(
                rect()
                    .width(Size::fill())
                    .spacing(8.)
                    .padding((12., 0.))
                    .child(label().text("Name"))
                    .child(
                        Input::new(name)
                            .width(Size::fill())
                            .placeholder("Your name or shop name"),
                    ),
            )
    }
}
