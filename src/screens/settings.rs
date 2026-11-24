use freya::prelude::*;

use crate::{app::wallet_theme, engine::normalize_relay, ui::*};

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
                            .child(heading("Look"))
                            .child(segmented(dark, &[(true, "Night"), (false, "Day")])),
                    )
                    .child(section(
                        "Recovery phrase",
                        rect()
                            .width(Size::fill())
                            .padding((12., 0.))
                            .spacing(10.)
                            .child(
                                label()
                                    .font_size(13.)
                                    .color(palette().text_secondary)
                                    .text("It recovers your L-BTC and your Cassis identity. Write it down, and keep it to yourself."),
                            )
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
                        "Cassis routes source",
                        rect()
                            .width(Size::fill())
                            .padding((12., 0.))
                            .spacing(10.)
                            .child(Input::new(relays).width(Size::fill()).placeholder("nos.lol, relay.primal.net"))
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
                                                        .split(|c: char| c == ',' || c.is_whitespace())
                                                        .filter_map(normalize_relay)
                                                        .collect();
                                                    relay_message
                                                        .set(Some(engine.set_relays(list).map(|_| "Saved.".to_owned())));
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
                        "About this wallet",
                        rect()
                            .width(Size::fill())
                            .child(kv_row("Network", format!("{} ({})", chain.name(), chain.id)))
                            .child(divider())
                            .child(kv_row("Chain data", chain.esplora_url))
                            .child(divider())
                            .child(kv_row("Wallet sync", chain.waterfalls_url))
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
                            .child(logo(56.))
                            .child(
                                label()
                                    .font_size(12.)
                                    .color(palette().text_secondary)
                                    .text("Crème · Liquid, with a dash of Cassis"),
                            ),
                    ),
            )
    }
}
