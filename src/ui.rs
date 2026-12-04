use std::{cell::Cell, rc::Rc};

use freya::{animation::*, clipboard::Clipboard, icons::lucide, prelude::*, router::RouterContext};
use qrcode::{QrCode, render::svg};

use crate::{
    app::Route,
    engine::{Currency, Engine, TxKind, TxStatus, TxView},
    fmt,
    insets::Insets,
    motion::{
        Appear, Bottle, HeroMark, Mood, STAGGER_MS, ease_out, shake, span, start, time, use_still,
    },
    state::{Refresh, SelectedTx},
};

/// Liquid's teal: emphasis and money coming in.
pub const ACCENT: Color = Color::from_rgb(46, 196, 182);
/// A softer mint-teal for emphasis on dark cassis cards.
pub const ACCENT_LIGHT: Color = Color::from_rgb(126, 232, 218);
/// The purple of crème de cassis: dark plum, rich berry, and soft lavender-rose.
pub const CASSIS_DEEP: Color = Color::from_rgb(56, 16, 48);
pub const CASSIS: Color = Color::from_rgb(107, 30, 92);
pub const CASSIS_BRIGHT: Color = Color::from_rgb(189, 123, 178);
pub const POSITIVE: Color = ACCENT;
pub const NEGATIVE: Color = Color::from_rgb(242, 95, 118);
/// Money that left: told apart from [`NEGATIVE`], which is for what failed.
pub const OUTGOING: Color = CASSIS_BRIGHT;
/// What is not final yet.
pub const PENDING: Color = Color::from_rgb(240, 178, 84);

/// The logo: a bottle of crème de cassis whose liqueur makes a Liquid wave.
pub const LOGO: &[u8] = include_bytes!("../assets/logo.svg");

/// The colors the app paints with, read out of the active theme's [`ColorRole`] variables.
#[derive(Clone)]
pub struct ColorsSheet {
    pub primary: Color,
    pub secondary: Color,
    pub tertiary: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub info: Color,
    pub background: Color,
    pub surface_primary: Color,
    pub surface_secondary: Color,
    pub surface_tertiary: Color,
    pub surface_inverse: Color,
    pub surface_inverse_secondary: Color,
    pub surface_inverse_tertiary: Color,
    pub border: Color,
    pub border_focus: Color,
    pub border_disabled: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_placeholder: Color,
    pub text_inverse: Color,
    pub text_highlight: Color,
    pub focus: Color,
    pub active: Color,
    pub disabled: Color,
    pub overlay: Color,
    pub shadow: Color,
}

impl ColorsSheet {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            primary: theme.color(ColorRole::Primary),
            secondary: theme.color(ColorRole::Secondary),
            tertiary: theme.color(ColorRole::Tertiary),
            success: theme.color(ColorRole::Success),
            warning: theme.color(ColorRole::Warning),
            error: theme.color(ColorRole::Error),
            info: theme.color(ColorRole::Info),
            background: theme.color(ColorRole::Background),
            surface_primary: theme.color(ColorRole::SurfacePrimary),
            surface_secondary: theme.color(ColorRole::SurfaceSecondary),
            surface_tertiary: theme.color(ColorRole::SurfaceTertiary),
            surface_inverse: theme.color(ColorRole::SurfaceInverse),
            surface_inverse_secondary: theme.color(ColorRole::SurfaceInverseSecondary),
            surface_inverse_tertiary: theme.color(ColorRole::SurfaceInverseTertiary),
            border: theme.color(ColorRole::Border),
            border_focus: theme.color(ColorRole::BorderFocus),
            border_disabled: theme.color(ColorRole::BorderDisabled),
            text_primary: theme.color(ColorRole::TextPrimary),
            text_secondary: theme.color(ColorRole::TextSecondary),
            text_placeholder: theme.color(ColorRole::TextPlaceholder),
            text_inverse: theme.color(ColorRole::TextInverse),
            text_highlight: theme.color(ColorRole::TextHighlight),
            focus: theme.color(ColorRole::Focus),
            active: theme.color(ColorRole::Active),
            disabled: theme.color(ColorRole::Disabled),
            overlay: theme.color(ColorRole::Overlay),
            shadow: theme.color(ColorRole::Shadow),
        }
    }

    /// Writes every color back into the theme's variables.
    pub fn apply_to(&self, theme: &mut Theme) {
        let roles = [
            (ColorRole::Primary, self.primary),
            (ColorRole::Secondary, self.secondary),
            (ColorRole::Tertiary, self.tertiary),
            (ColorRole::Success, self.success),
            (ColorRole::Warning, self.warning),
            (ColorRole::Error, self.error),
            (ColorRole::Info, self.info),
            (ColorRole::Background, self.background),
            (ColorRole::SurfacePrimary, self.surface_primary),
            (ColorRole::SurfaceSecondary, self.surface_secondary),
            (ColorRole::SurfaceTertiary, self.surface_tertiary),
            (ColorRole::SurfaceInverse, self.surface_inverse),
            (
                ColorRole::SurfaceInverseSecondary,
                self.surface_inverse_secondary,
            ),
            (
                ColorRole::SurfaceInverseTertiary,
                self.surface_inverse_tertiary,
            ),
            (ColorRole::Border, self.border),
            (ColorRole::BorderFocus, self.border_focus),
            (ColorRole::BorderDisabled, self.border_disabled),
            (ColorRole::TextPrimary, self.text_primary),
            (ColorRole::TextSecondary, self.text_secondary),
            (ColorRole::TextPlaceholder, self.text_placeholder),
            (ColorRole::TextInverse, self.text_inverse),
            (ColorRole::TextHighlight, self.text_highlight),
            (ColorRole::Focus, self.focus),
            (ColorRole::Active, self.active),
            (ColorRole::Disabled, self.disabled),
            (ColorRole::Overlay, self.overlay),
            (ColorRole::Shadow, self.shadow),
        ];
        for (role, color) in roles {
            theme.set_var(role.key(), color);
        }
    }
}

pub fn palette() -> ColorsSheet {
    ColorsSheet::from_theme(&get_theme_or_default().read())
}

pub fn use_engine() -> Engine {
    use_consume::<Engine>()
}

pub fn use_refresh() -> State<u64> {
    use_consume::<Refresh>().0
}

/// Tell every screen the wallet's data changed.
pub fn bump(mut refresh: State<u64>) {
    let next = refresh() + 1;
    refresh.set(next);
}

pub fn icon(bytes: Bytes, size: f32, color: Color) -> SvgViewer {
    SvgViewer::new(bytes)
        .stroke(color)
        .width(Size::px(size))
        .height(Size::px(size))
}

pub fn logo(size: f32) -> SvgViewer {
    SvgViewer::new(Bytes::from_static(LOGO))
        .width(Size::px(size))
        .height(Size::px(size))
}

/// A soft shadow under what floats.
pub fn float_shadow() -> Shadow {
    Shadow::new().y(8.).blur(24.).color(Color::BLACK.with_a(90))
}

/// A rounded square badge with an icon, for list rows.
pub fn icon_badge(bytes: Bytes, size: f32, color: Color, background: Color) -> Rect {
    rect()
        .width(Size::px(size))
        .height(Size::px(size))
        .corner_radius(size * 0.32)
        .background(background)
        .center()
        .child(icon(bytes, size * 0.5, color))
}

/// Screen title row, with an optional back button and something on its right.
pub fn page_header(title: impl Into<String>, back: bool) -> Rect {
    let colors = palette();
    rect()
        .horizontal()
        .width(Size::fill())
        .padding((18., 20., 12., 20.))
        .spacing(12.)
        .cross_align(Alignment::center())
        .maybe(back, |el| {
            el.child(
                rect()
                    .width(Size::px(38.))
                    .height(Size::px(38.))
                    .center()
                    .corner_radius(12.)
                    .background(colors.surface_secondary)
                    .cursor(CursorIcon::Pointer)
                    .on_press(|_| RouterContext::get().go_back())
                    .child(icon(lucide::arrow_left(), 20., colors.text_primary)),
            )
        })
        .child(
            label()
                .font_size(26.)
                .font_weight(FontWeight::EXTRA_BOLD)
                .max_lines(1)
                .text_overflow(TextOverflow::Ellipsis)
                .text(title.into()),
        )
}

/// The title of a part of a screen, with a teal tick before it.
pub fn heading(text: impl Into<String>) -> Rect {
    rect()
        .horizontal()
        .spacing(8.)
        .cross_align(Alignment::center())
        .margin((0., 2.))
        .child(
            rect()
                .width(Size::px(4.))
                .height(Size::px(16.))
                .corner_radius(2.)
                .background(ACCENT),
        )
        .child(
            label()
                .font_size(16.)
                .font_weight(FontWeight::BOLD)
                .text(text.into()),
        )
}

/// A surface with `rows` under each other, divided.
pub fn card(rows: Vec<Rect>) -> Rect {
    let colors = palette();
    rect()
        .width(Size::fill())
        .padding((4., 16.))
        .corner_radius(20.)
        .background(colors.surface_secondary)
        .border(
            Border::new()
                .fill(colors.border)
                .width(1.)
                .alignment(BorderAlignment::Inner),
        )
        .children(rows.into_iter().enumerate().map(|(i, row)| {
            rect()
                .width(Size::fill())
                .maybe(i > 0, |el| el.child(divider()))
                .child(row)
                .into_element()
        }))
}

/// A titled group of content on a surface.
pub fn section(title: impl Into<String>, content: impl Into<Element>) -> Rect {
    let colors = palette();
    rect()
        .width(Size::fill())
        .spacing(10.)
        .child(heading(title))
        .child(
            rect()
                .width(Size::fill())
                .background(colors.surface_secondary)
                .corner_radius(20.)
                .padding((4., 16.))
                .border(
                    Border::new()
                        .fill(colors.border)
                        .width(1.)
                        .alignment(BorderAlignment::Inner),
                )
                .child(content),
        )
}

pub fn kv_row(key: impl Into<String>, value: impl Into<String>) -> Rect {
    let colors = palette();
    let value = value.into();
    rect()
        .horizontal()
        .width(Size::fill())
        .padding((11., 0.))
        .spacing(12.)
        .cross_align(Alignment::center())
        .child(
            label()
                .font_size(14.)
                .color(colors.text_secondary)
                .text(key.into()),
        )
        .child(
            SelectableText::new()
                .width(Size::flex(1.))
                .text_align(TextAlign::End)
                .max_lines(1)
                .text_overflow(TextOverflow::Ellipsis)
                .span(value),
        )
}

/// Opens `url` in the browser.
pub fn open_url(url: String) {
    #[cfg(target_os = "android")]
    crate::android::open_url(&url);
    #[cfg(not(target_os = "android"))]
    std::thread::spawn(move || {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(target_os = "windows") {
            "explorer"
        } else {
            "xdg-open"
        };
        if let Err(e) = std::process::Command::new(opener).arg(&url).status() {
            log::warn!("could not open {url}: {e}");
        }
    });
}

/// A long value under its name, wrapping rather than cut: hashes, addresses, txids.
pub fn field(key: impl Into<String>, value: impl Into<String>) -> Rect {
    let colors = palette();
    rect()
        .width(Size::fill())
        .padding((11., 0.))
        .spacing(4.)
        .child(
            label()
                .font_size(14.)
                .color(colors.text_secondary)
                .text(key.into()),
        )
        .child(
            SelectableText::new()
                .width(Size::fill())
                .font_size(13.)
                .span(value.into()),
        )
}

pub fn divider() -> Rect {
    rect()
        .width(Size::fill())
        .height(Size::px(1.))
        .background(palette().border)
}

/// A small tag.
pub fn pill(text: impl Into<String>, color: Color) -> Rect {
    rect()
        .padding((3., 9.))
        .corner_radius(8.)
        .background(color.with_a(36))
        .child(
            label()
                .font_size(11.)
                .font_weight(FontWeight::BOLD)
                .color(color)
                .text(text.into()),
        )
}

/// An amount with its unit set smaller: `12,345 sat`.
pub fn amount(sats: u64, size: f32, color: Color) -> Rect {
    amount_tinted(sats, size, color, color.with_a(170))
}

/// [`amount`] with the unit in a color of its own.
pub fn amount_tinted(sats: u64, size: f32, color: Color, unit: Color) -> Rect {
    with_unit(fmt::group_thousands(sats), "sat", size, color, unit, None)
}

/// A number with its unit after it, smaller. When `switch` is given, pressing the unit flips it.
fn with_unit(
    number: String,
    unit: &str,
    size: f32,
    color: Color,
    unit_color: Color,
    switch: Option<State<bool>>,
) -> Rect {
    rect()
        .horizontal()
        .spacing(size * 0.2)
        .cross_align(Alignment::end())
        .child(
            label()
                .font_size(size)
                .font_weight(FontWeight::EXTRA_BOLD)
                .color(color)
                .text(number),
        )
        .child(
            rect()
                .margin((0., 0., size * 0.12, 0.))
                .maybe(switch.is_some(), |el| el.cursor(CursorIcon::Pointer))
                .on_press(move |_| {
                    if let Some(mut switch) = switch {
                        switch.toggle();
                    }
                })
                .child(
                    label()
                        .font_size(size * 0.45)
                        .font_weight(FontWeight::BOLD)
                        .color(unit_color)
                        .text(unit.to_owned()),
                ),
        )
}

/// The bottle filling while something loads.
pub fn loading() -> Rect {
    rect()
        .width(Size::fill())
        .padding(28.)
        .spacing(8.)
        .center()
        .child(Bottle {
            size: 44.,
            busy: true,
        })
        .child(
            label()
                .font_size(13.)
                .color(palette().text_secondary)
                .text("Loading…"),
        )
}

/// A large, tinted mark at the top of a payment screen: its icon, moving as `mood` says, the
/// state the payment is in, and a line of detail. Pending payments pass [`PENDING`], failed ones
/// [`NEGATIVE`].
pub fn status_hero(
    bytes: Bytes,
    color: Color,
    mood: Mood,
    title: impl Into<String>,
    detail: Option<String>,
) -> Rect {
    rect()
        .width(Size::fill())
        .center()
        .spacing(8.)
        .padding((20., 16.))
        .corner_radius(20.)
        .background(color.with_a(24))
        .child(HeroMark {
            glyph: bytes,
            color,
            mood,
        })
        .child(
            label()
                .font_size(22.)
                .font_weight(FontWeight::BOLD)
                .color(color)
                .text(title.into()),
        )
        .maybe_child(detail.as_ref().map(|detail| {
            SelectableText::new()
                .width(Size::fill())
                .text_align(TextAlign::Center)
                .font_size(13.)
                .color(palette().text_secondary)
                .span(detail.clone())
        }))
        // A failure's detail is the error, worth copying into a bug report.
        .maybe_child(
            detail
                .filter(|_| color == NEGATIVE)
                .map(|text| CopyButton { text }),
        )
}

/// A tinted message. Its text can be selected, and errors ([`NEGATIVE`]) get a button to copy
/// them.
pub fn notice(text: impl Into<String>, color: Color) -> Rect {
    let text = text.into();
    rect()
        .horizontal()
        .width(Size::fill())
        .padding((12., 14.))
        .spacing(10.)
        .corner_radius(14.)
        .background(color.with_a(30))
        .border(
            Border::new()
                .fill(color.with_a(70))
                .width(1.)
                .alignment(BorderAlignment::Inner),
        )
        .cross_align(Alignment::center())
        .child(
            SelectableText::new()
                .width(Size::flex(1.))
                .font_size(14.)
                .color(color)
                .span(text.clone()),
        )
        .maybe_child((color == NEGATIVE).then(|| CopyButton { text }))
}

/// A small button that copies `text` and briefly shows a check mark.
#[derive(PartialEq)]
pub struct CopyButton {
    pub text: String,
}

impl Component for CopyButton {
    fn render(&self) -> impl IntoElement {
        let mut copied = use_state(|| false);
        let text = self.text.clone();
        rect()
            .padding(8.)
            .corner_radius(99.)
            .background(palette().surface_primary)
            .cursor(CursorIcon::Pointer)
            .on_press(move |_| {
                Clipboard::set_text_deferred(text.clone());
                copied.set(true);
            })
            .child(icon(
                if copied() {
                    lucide::check()
                } else {
                    lucide::copy()
                },
                16.,
                ACCENT,
            ))
    }
}

pub fn empty_state(text: impl Into<String>) -> Rect {
    let colors = palette();
    rect()
        .width(Size::fill())
        .padding((24., 12.))
        .spacing(10.)
        .center()
        .child(icon(
            lucide::droplet(),
            28.,
            colors.text_secondary.with_a(140),
        ))
        .child(
            label()
                .width(Size::fill())
                .color(colors.text_secondary)
                .text_align(TextAlign::Center)
                .text(text.into()),
        )
}

pub fn qr_svg(data: &str) -> Option<Bytes> {
    // Bech32 and blech32 read the same in capitals, which QR codes hold more compactly; anything
    // else, like a Cassis invoice or a `cop://` link, is case-sensitive.
    let lower = data.to_ascii_lowercase();
    let bech32 = [
        "lq1",
        "tlq1",
        "ex1",
        "tex1",
        "liquidnetwork:",
        "liquidtestnet:",
    ]
    .iter()
    .any(|p| lower.starts_with(p))
        && !lower.contains('?');
    let data = if bech32 {
        data.to_uppercase()
    } else {
        data.to_owned()
    };
    let code = QrCode::new(data.as_bytes()).ok()?;
    let image = code
        .render::<svg::Color>()
        .quiet_zone(true)
        .dark_color(svg::Color("#220C21"))
        .light_color(svg::Color("#ffffff"))
        .build();
    Some(Bytes::from(image))
}

/// A QR code of `data` with the logo over its middle, and a row that copies it.
#[derive(PartialEq)]
pub struct QrCard {
    pub data: String,
}

impl Component for QrCard {
    fn render(&self) -> impl IntoElement {
        let mut copied = use_state(|| false);
        let colors = palette();
        let data = self.data.clone();
        let qr = use_memo({
            let data = self.data.clone();
            move || qr_svg(&data)
        });
        let still = use_still();
        // Each new code grows into place, then a gleam crosses it once.
        let reveal = use_animation_with_dependencies(&self.data, move |conf, _| {
            conf.on_creation(start(still));
            conf.on_change(OnChange::Rerun);
            AnimNum::new(0., 1.).time(time(still, 1100))
        });
        let t = reveal.get().value();
        let grow = ease_out(span(t, 0., 0.35));
        let gleam = span(t, 0.3, 1.);

        rect()
            .width(Size::fill())
            .spacing(14.)
            .cross_align(Alignment::center())
            .child(
                rect()
                    .padding(6.)
                    .corner_radius(30.)
                    .background(colors.primary)
                    .opacity(grow)
                    .scale(0.88 + 0.12 * grow)
                    .child(
                        rect()
                            .padding(12.)
                            .corner_radius(24.)
                            .overflow(Overflow::Clip)
                            .background(Color::WHITE)
                            .map(qr.read().clone(), |el, bytes| {
                                el.child(
                                    SvgViewer::new((self.data.clone(), bytes))
                                        .width(Size::px(250.))
                                        .height(Size::px(250.)),
                                )
                            })
                            .maybe(gleam > 0. && gleam < 1., |el| {
                                el.child(
                                    rect()
                                        .position(
                                            Position::new_absolute()
                                                .top(-60.)
                                                .left(-120. + ease_out(gleam) * 434.),
                                        )
                                        .width(Size::px(56.))
                                        .height(Size::px(394.))
                                        .rotate(20.)
                                        .background(ACCENT_LIGHT.with_a(70)),
                                )
                            }),
                    ),
            )
            .child(
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .content(Content::flex())
                    .cross_align(Alignment::center())
                    .spacing(10.)
                    .padding((12., 14.))
                    .corner_radius(14.)
                    .background(colors.surface_secondary)
                    .cursor(CursorIcon::Pointer)
                    .on_press(move |_| {
                        Clipboard::set_text_deferred(data.clone());
                        copied.set(true);
                    })
                    // Whole, so it can be checked against what the payer sees.
                    .child(
                        label()
                            .width(Size::flex(1.))
                            .font_size(13.)
                            .text(self.data.clone()),
                    )
                    .child(icon(
                        if copied() {
                            lucide::check()
                        } else {
                            lucide::copy()
                        },
                        18.,
                        ACCENT,
                    )),
            )
    }
}

/// A button that shows a pointer cursor on hover.
pub fn button() -> Button {
    Button::new().cursor(CursorIcon::Pointer)
}

/// A wide button.
pub fn wide_button(text: impl Into<String>) -> Button {
    button().expanded().width(Size::fill()).child(text.into())
}

/// Actions laid out two to a line: a pair shares the line, and a third goes below them.
pub fn action_rows(actions: Vec<Element>) -> Rect {
    rect()
        .width(Size::fill())
        .spacing(8.)
        .children(actions.chunks(2).map(|row| {
            rect()
                .horizontal()
                .width(Size::fill())
                .content(Content::flex())
                .spacing(8.)
                .children(
                    row.iter()
                        .cloned()
                        .map(|action| rect().width(Size::flex(1.)).child(action).into_element()),
                )
        }))
}

/// Two or more choices side by side, one picked.
pub fn segmented<T: Clone + PartialEq + 'static>(
    state: State<T>,
    options: &[(T, &'static str)],
) -> Segmented<T> {
    Segmented {
        state,
        options: options.to_vec(),
    }
}

/// See [`segmented`]: the pill behind the picked choice slides to the next one.
#[derive(PartialEq)]
pub struct Segmented<T: Clone + PartialEq + 'static> {
    state: State<T>,
    options: Vec<(T, &'static str)>,
}

impl<T: Clone + PartialEq + 'static> Component for Segmented<T> {
    fn render(&self) -> impl IntoElement {
        const PAD: f32 = 4.;
        let colors = palette();
        let mut state = self.state;
        let picked = self
            .options
            .iter()
            .position(|(value, _)| *state.read() == *value)
            .unwrap_or(0);
        let mut size = use_state(|| (0f32, 0f32));
        // Where the pill shows now, in choices, so a new pick slides on from there.
        let at = use_hook(|| Rc::new(Cell::new(picked as f32)));
        let still = use_still();
        let slide = use_animation_with_dependencies(&picked, {
            let at = at.clone();
            move |conf, &picked| {
                conf.on_creation(OnCreation::Finish);
                conf.on_change(OnChange::Rerun);
                AnimNum::new(at.get(), picked as f32)
                    .time(time(still, 260))
                    .ease(Ease::Out)
                    .function(Function::Cubic)
            }
        });
        let x = slide.get().value();
        at.set(x);

        let count = self.options.len().max(1) as f32;
        let (width, height) = size();
        let slot = (width - PAD * 2. - PAD * (count - 1.)) / count;

        rect()
            .horizontal()
            .width(Size::fill())
            .content(Content::flex())
            .padding(PAD)
            .spacing(PAD)
            .corner_radius(16.)
            .background(colors.surface_tertiary)
            .on_sized(move |e: Event<SizedEventData>| {
                size.set_if_modified((e.area.width(), e.area.height()))
            })
            .maybe(width > 0., |el| {
                el.child(
                    rect()
                        .position(
                            // From inside the padding, as absolute children are.
                            Position::new_absolute().top(0.).left(x * (slot + PAD)),
                        )
                        .width(Size::px(slot))
                        .height(Size::px(height - PAD * 2.))
                        .corner_radius(12.)
                        .background(colors.primary)
                        .shadow(
                            Shadow::new()
                                .y(3.)
                                .blur(10.)
                                .color(colors.primary.with_a(90)),
                        ),
                )
            })
            .children(self.options.iter().enumerate().map(|(i, (value, text))| {
                let selected = i == picked;
                let value = value.clone();
                rect()
                    .width(Size::flex(1.))
                    .padding((9., 8.))
                    .corner_radius(12.)
                    .center()
                    // Until the row is measured the pill cannot be placed: the choice shows it.
                    .maybe(selected && width <= 0., |el| el.background(colors.primary))
                    .cursor(CursorIcon::Pointer)
                    .on_press(move |_| state.set(value.clone()))
                    .child(
                        label()
                            .font_size(14.)
                            .font_weight(if selected {
                                FontWeight::BOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .color(if selected {
                                Color::WHITE
                            } else {
                                colors.text_secondary
                            })
                            .max_lines(1)
                            .text(*text),
                    )
                    .into_element()
            }))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Key {
    Digit(u64),
    DoubleZero,
    Separator,
    Backspace,
}

const KEYPAD: [[Key; 3]; 4] = [
    [Key::Digit(1), Key::Digit(2), Key::Digit(3)],
    [Key::Digit(4), Key::Digit(5), Key::Digit(6)],
    [Key::Digit(7), Key::Digit(8), Key::Digit(9)],
    [Key::DoubleZero, Key::Digit(0), Key::Backspace],
];

/// The same keypad, with a decimal separator where `00` is: fiat amounts are typed with one
/// instead of in minor units.
const FIAT_KEYPAD: [[Key; 3]; 4] = [
    [Key::Digit(1), Key::Digit(2), Key::Digit(3)],
    [Key::Digit(4), Key::Digit(5), Key::Digit(6)],
    [Key::Digit(7), Key::Digit(8), Key::Digit(9)],
    [Key::Separator, Key::Digit(0), Key::Backspace],
];

const MAX_DIGITS: usize = 10;
const MAX_FIAT_DIGITS: usize = 9;

/// The amount in sats, typed on a keypad: the soft keyboard of Android is too limited to type
/// into fields there.
#[derive(PartialEq)]
pub struct AmountKeypad {
    pub amount: State<u64>,
    pub presets: &'static [u64],
    /// When given, "Send all" is offered as one more suggested amount: it empties the wallet
    /// instead of naming a number, so the exact sats are only known once the fee is worked out.
    pub all: Option<State<bool>>,
    /// When given, pressing the unit switches to typing the amount in fiat.
    pub in_fiat: Option<State<bool>>,
}

impl Component for AmountKeypad {
    fn render(&self) -> impl IntoElement {
        let mut amount = self.amount;
        let all = self.all;
        let colors = palette();
        let value = amount();
        let all_on = all.map(|state| state()).unwrap_or(false);
        let (nudge, mut refuse) = use_keypad_motion(&(value, all_on));
        let press_key = move |key: Key| {
            // Typing after "Send all" starts a new amount rather than extending the old one.
            if all_on {
                if let Some(mut state) = all {
                    state.set(false);
                }
                amount.set_if_modified(match key {
                    Key::Digit(d) => d,
                    Key::DoubleZero | Key::Separator | Key::Backspace => 0,
                });
                return;
            }
            let current = amount();
            let next = match key {
                Key::Digit(d) if current.to_string().len() < MAX_DIGITS => current * 10 + d,
                Key::DoubleZero if current.to_string().len() + 2 <= MAX_DIGITS => current * 100,
                Key::Backspace => current / 10,
                _ => current,
            };
            if next == current {
                refuse.start();
            }
            amount.set_if_modified(next);
        };

        rect()
            .width(Size::fill())
            .spacing(16.)
            .child(
                rect()
                    .width(Size::fill())
                    .padding((8., 0.))
                    .center()
                    .spacing(12.)
                    .child(typed_amount(
                        nudge,
                        refuse,
                        if all_on {
                            label()
                                .font_size(40.)
                                .font_weight(FontWeight::EXTRA_BOLD)
                                .color(colors.text_primary)
                                .text("Send all")
                                .into_element()
                        } else {
                            let color = if value == 0 {
                                colors.text_placeholder
                            } else {
                                colors.text_primary
                            };
                            with_unit(
                                fmt::group_thousands(value),
                                "sat",
                                44.,
                                color,
                                color.with_a(170),
                                self.in_fiat,
                            )
                            .into_element()
                        },
                    ))
                    .child(
                        rect()
                            .horizontal()
                            .spacing(8.)
                            .children(self.presets.iter().map(|&preset| {
                                let on = !all_on && value == preset;
                                rect()
                                    .padding((6., 12.))
                                    .corner_radius(10.)
                                    .background(if on {
                                        ACCENT.with_a(50)
                                    } else {
                                        colors.surface_secondary
                                    })
                                    .cursor(CursorIcon::Pointer)
                                    .on_press(move |_| {
                                        if let Some(mut state) = all {
                                            state.set(false);
                                        }
                                        amount.set(preset);
                                    })
                                    .child(
                                        label()
                                            .font_size(13.)
                                            .color(if on { ACCENT } else { colors.text_secondary })
                                            .text(fmt::group_thousands(preset)),
                                    )
                                    .into_element()
                            }))
                            .maybe_child(all.map(|mut state| {
                                rect()
                                    .padding((6., 12.))
                                    .corner_radius(10.)
                                    .background(if all_on {
                                        ACCENT.with_a(50)
                                    } else {
                                        colors.surface_secondary
                                    })
                                    .cursor(CursorIcon::Pointer)
                                    .on_press(move |_| state.set(true))
                                    .child(
                                        label()
                                            .font_size(13.)
                                            .color(if all_on {
                                                ACCENT
                                            } else {
                                                colors.text_secondary
                                            })
                                            .text("Send all"),
                                    )
                            })),
                    ),
            )
            .child(
                rect()
                    .width(Size::fill())
                    .spacing(6.)
                    .children(KEYPAD.map(|row| {
                        rect()
                            .horizontal()
                            .width(Size::fill())
                            .content(Content::flex())
                            .spacing(6.)
                            .children(row.map(|key| keypad_button(key, press_key)))
                    })),
            )
    }
}

/// A fiat amount, typed on a keypad: a decimal separator where a currency has decimals, `00`
/// where it has none. The text is kept as typed so a trailing separator survives.
#[derive(PartialEq)]
pub struct FiatKeypad {
    pub amount: State<String>,
    pub currency: Currency,
    pub presets: &'static [u64],
    /// When given, the currency code follows the amount, and pressing it switches to sats.
    pub in_fiat: Option<State<bool>>,
}

impl Component for FiatKeypad {
    fn render(&self) -> impl IntoElement {
        let mut amount = self.amount;
        let currency = self.currency;
        let colors = palette();
        let text = amount.read().clone();
        let shown = fmt::parse_fiat(&text, currency).unwrap_or(0.);
        let (nudge, mut refuse) = use_keypad_motion(&text);
        let press_key = move |key: Key| {
            let text = amount.read().clone();
            let next = match key {
                Key::Digit(digit) => fiat_digit(&text, digit, currency),
                Key::DoubleZero => {
                    fiat_digit(&text, 0, currency).and_then(|once| fiat_digit(&once, 0, currency))
                }
                Key::Separator => fiat_separator(&text, currency),
                Key::Backspace if !text.is_empty() => {
                    let mut next = text;
                    next.pop();
                    Some(next)
                }
                Key::Backspace => None,
            };
            match next {
                Some(next) => amount.set_if_modified(next),
                None => refuse.start(),
            }
        };
        let keys = if currency.decimals() == 0 {
            KEYPAD
        } else {
            FIAT_KEYPAD
        };

        rect()
            .width(Size::fill())
            .spacing(16.)
            .child(
                rect()
                    .width(Size::fill())
                    .padding((8., 0.))
                    .center()
                    .spacing(12.)
                    .child(typed_amount(nudge, refuse, {
                        let color = if text.is_empty() {
                            colors.text_placeholder
                        } else {
                            colors.text_primary
                        };
                        match self.in_fiat {
                            Some(switch) => with_unit(
                                fmt::fiat(shown, currency),
                                currency.code(),
                                44.,
                                color,
                                color.with_a(170),
                                Some(switch),
                            )
                            .into_element(),
                            None => label()
                                .font_size(44.)
                                .font_weight(FontWeight::EXTRA_BOLD)
                                .color(color)
                                .text(fmt::fiat(shown, currency))
                                .into_element(),
                        }
                    }))
                    .child(
                        rect()
                            .horizontal()
                            .spacing(8.)
                            .children(self.presets.iter().map(|&preset| {
                                let on = !text.is_empty()
                                    && fmt::parse_fiat(&text, currency) == Some(preset as f64);
                                rect()
                                    .padding((6., 12.))
                                    .corner_radius(10.)
                                    .background(if on {
                                        ACCENT.with_a(50)
                                    } else {
                                        colors.surface_secondary
                                    })
                                    .cursor(CursorIcon::Pointer)
                                    .on_press(move |_| amount.set(preset.to_string()))
                                    .child(
                                        label()
                                            .font_size(13.)
                                            .color(if on { ACCENT } else { colors.text_secondary })
                                            .text(fmt::fiat(preset as f64, currency)),
                                    )
                                    .into_element()
                            })),
                    ),
            )
            .child(
                rect()
                    .width(Size::fill())
                    .spacing(6.)
                    .children(keys.map(|row| {
                        rect()
                            .horizontal()
                            .width(Size::fill())
                            .content(Content::flex())
                            .spacing(6.)
                            .children(row.map(|key| keypad_button(key, press_key)))
                    })),
            )
    }
}

/// `text` with `digit` typed at its end, if the currency has room for it.
fn fiat_digit(text: &str, digit: u64, currency: Currency) -> Option<String> {
    let digit = char::from_digit(digit as u32, 10)?;
    let mut next = text.to_owned();
    match text.split_once('.') {
        Some((_, fraction)) => {
            if fraction.len() >= currency.decimals() {
                return None;
            }
        }
        None => {
            if text.len() >= MAX_FIAT_DIGITS {
                return None;
            }
            if text == "0" {
                next.clear();
            }
        }
    }
    next.push(digit);
    fmt::parse_fiat(&next, currency)?;
    Some(next)
}

/// `text` with a decimal separator at its end, once.
fn fiat_separator(text: &str, currency: Currency) -> Option<String> {
    if currency.decimals() == 0 || text.contains('.') {
        return None;
    }
    Some(if text.is_empty() {
        "0.".to_owned()
    } else {
        format!("{text}.")
    })
}

/// The amount above a keypad moves: up into place each time it changes, from side to side when a
/// key can do nothing to it. The second is started by the keypad.
fn use_keypad_motion<D: Clone + PartialEq + 'static>(
    typed: &D,
) -> (UseAnimation<AnimNum>, UseAnimation<AnimNum>) {
    let still = use_still();
    let nudge = use_animation_with_dependencies(typed, move |conf, _| {
        conf.on_creation(OnCreation::Finish);
        conf.on_change(OnChange::Rerun);
        AnimNum::new(1., 0.)
            .time(time(still, 160))
            .function(Function::Cubic)
    });
    let refuse = use_animation(move |conf| {
        conf.on_creation(OnCreation::Finish);
        AnimNum::new(0., 1.).time(time(still, 380))
    });
    (nudge, refuse)
}

/// The amount being typed, moving as [`use_keypad_motion`] says.
fn typed_amount(
    nudge: UseAnimation<AnimNum>,
    refuse: UseAnimation<AnimNum>,
    amount: Element,
) -> Rect {
    rect()
        .offset_y(nudge.get().value() * 8.)
        .offset_x(shake(refuse.get().value()))
        .child(amount)
}

fn keypad_button(key: Key, on_press: impl FnMut(Key) + 'static) -> KeypadKey {
    KeypadKey {
        key,
        on_press: EventHandler::new(on_press),
    }
}

/// A key of a keypad, which lights up as it is pressed.
#[derive(PartialEq)]
struct KeypadKey {
    key: Key,
    on_press: EventHandler<Key>,
}

impl Component for KeypadKey {
    fn render(&self) -> impl IntoElement {
        let colors = palette();
        let key = self.key;
        let on_press = self.on_press.clone();
        let still = use_still();
        let mut flash = use_animation(move |conf| {
            conf.on_creation(OnCreation::Finish);
            AnimNum::new(1., 0.)
                .time(time(still, 280))
                .function(Function::Quad)
        });
        let glow = flash.get().value();
        rect()
            .width(Size::flex(1.))
            .height(Size::px(50.))
            .center()
            .child(
                rect()
                    .width(Size::px(50.))
                    .height(Size::px(50.))
                    .center()
                    .corner_radius(25.)
                    .background(ACCENT.with_af32(0.22 * glow))
                    .scale(1. - 0.08 * glow)
                    .child(key_face(key, colors)),
            )
            .cursor(CursorIcon::Pointer)
            .on_press(move |_| {
                flash.start();
                on_press.call(key);
            })
    }
}

fn key_face(key: Key, colors: ColorsSheet) -> Element {
    match key {
        Key::Digit(d) => label()
            .font_size(24.)
            .font_weight(FontWeight::MEDIUM)
            .text(d.to_string())
            .into_element(),
        Key::DoubleZero => label()
            .font_size(24.)
            .font_weight(FontWeight::MEDIUM)
            .text("00")
            .into_element(),
        Key::Separator => label()
            .font_size(24.)
            .font_weight(FontWeight::MEDIUM)
            .text(".")
            .into_element(),
        Key::Backspace => icon(lucide::delete(), 24., colors.text_secondary).into_element(),
    }
}

/// The icon and color of a transaction of `kind` in `status`.
pub fn tx_look(kind: TxKind, status: TxStatus) -> (Bytes, Color) {
    match (status, kind) {
        (TxStatus::Failed, _) => (lucide::circle_x(), NEGATIVE),
        (_, TxKind::Received) => (lucide::arrow_down_left(), POSITIVE),
        (_, TxKind::Sent) => (lucide::arrow_up_right(), OUTGOING),
        (_, TxKind::CassisReceived) => (lucide::grape(), POSITIVE),
        (_, TxKind::CassisSent) => (lucide::grape(), OUTGOING),
    }
}

/// One transaction in a list.
#[derive(PartialEq)]
pub struct TxRow {
    pub tx: TxView,
}

impl Component for TxRow {
    fn render(&self) -> impl IntoElement {
        let colors = palette();
        let tx = &self.tx;
        let (glyph, tint) = tx_look(tx.kind, tx.status);
        let amount_color = match tx.status {
            TxStatus::Failed | TxStatus::Pending | TxStatus::LikelyFailed => colors.text_secondary,
            _ if tx.kind.incoming() => POSITIVE,
            _ => colors.text_primary,
        };
        let selected = use_consume::<SelectedTx>().0;
        let id = tx.id.clone();

        rect()
            .horizontal()
            .width(Size::fill())
            .content(Content::flex())
            .padding((12., 0.))
            .spacing(12.)
            .cross_align(Alignment::center())
            .cursor(CursorIcon::Pointer)
            .on_press({
                let mut selected = selected;
                move |_| {
                    selected.set(Some(id.clone()));
                    let _ = RouterContext::get().push(Route::Transaction);
                }
            })
            .child(match &tx.icon {
                Some(picture) => crate::screens::avatar(&tx.description, Some(picture), 42.),
                None => icon_badge(glyph, 42., tint, tint.with_a(32)),
            })
            .child(
                rect()
                    .width(Size::flex(1.))
                    .spacing(4.)
                    .child(
                        label()
                            .font_size(15.)
                            .font_weight(FontWeight::MEDIUM)
                            .max_lines(1)
                            .text_overflow(TextOverflow::Ellipsis)
                            .text(tx.description.clone()),
                    )
                    .maybe_child(tx.payer_note.as_ref().filter(|note| !note.is_empty()).map(
                        |note| {
                            label()
                                .font_size(13.)
                                .color(colors.text_secondary)
                                .max_lines(1)
                                .text_overflow(TextOverflow::Ellipsis)
                                .text(format!("“{note}”"))
                        },
                    ))
                    .child(
                        // Wraps, so on narrow screens the pill goes under the kind and time
                        // instead of crowding the amount.
                        rect()
                            .horizontal()
                            .width(Size::fill())
                            .content(Content::wrap_spacing(4.))
                            .spacing(6.)
                            .child(
                                // Padded like the pill, so the two line up without alignment,
                                // which wrapping content does not do.
                                rect().padding((3., 0.)).child(
                                    label()
                                        .font_size(12.)
                                        .color(colors.text_secondary)
                                        .max_lines(1)
                                        .text(format!(
                                            "{} · {}",
                                            tx.kind.label(),
                                            fmt::relative(tx.at)
                                        )),
                                ),
                            )
                            .maybe_child(tx_status_pill(tx.status)),
                    ),
            )
            .child(
                label()
                    .font_size(15.)
                    .font_weight(FontWeight::BOLD)
                    .color(amount_color)
                    .text(fmt::signed_sats(tx.amount_sat, tx.kind.incoming())),
            )
    }
}

/// What a transaction that is not done shows next to its kind.
pub fn tx_status_pill(status: TxStatus) -> Option<Rect> {
    match status {
        TxStatus::Pending => Some(pill("Pending", PENDING)),
        TxStatus::LikelyFailed => Some(pill("Likely failed", PENDING)),
        TxStatus::Failed => Some(pill("Failed", NEGATIVE)),
        TxStatus::Done => None,
    }
}

/// Rows for a list of transactions, with dividers between them. With `intro`, they come in one
/// after the other.
pub fn tx_list(txs: &[TxView], intro: bool) -> Rect {
    rect()
        .width(Size::fill())
        .children(txs.iter().enumerate().map(|(i, tx)| {
            rect()
                .key(tx.id.clone())
                .width(Size::fill())
                .maybe(i > 0, |el| el.child(divider()))
                .child(Appear {
                    child: TxRow { tx: tx.clone() }.into_element(),
                    run: intro,
                    delay: i as u64 * STAGGER_MS,
                    fill: true,
                })
                .into_element()
        }))
}

/// A dimmed overlay over the window with `content` near its bottom: the wallet's own screens that
/// a page cannot imitate (payments). Taps on the dim part do nothing.
pub fn overlay(content: impl Into<Element>) -> Rect {
    // It covers the whole window, system bars included, so it keeps its content clear of them.
    let insets = try_consume_context::<State<Insets>>()
        .map(|insets| *insets.read())
        .unwrap_or_default();
    rect()
        .layer(Layer::Overlay)
        .position(Position::new_global().top(0.).left(0.))
        .width(Size::window_percent(100.))
        .height(Size::window_percent(100.))
        .main_align(Alignment::end())
        .cross_align(Alignment::center())
        .padding((
            12. + insets.top,
            12. + insets.right,
            12. + insets.bottom,
            12. + insets.left,
        ))
        .background(CASSIS_DEEP.with_a(200))
        .child(content)
}
