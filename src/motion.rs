//! What moves on screen: things appearing, the bottle filling while the wallet works, and the
//! mark of a payment on its way. All of it keeps still when the settings ask so, and where no one
//! asked (the screenshots).

use std::{
    cell::RefCell,
    collections::HashMap,
    f32::consts::PI,
    sync::atomic::{AtomicBool, Ordering},
};

use freya::{animation::*, prelude::*};

use crate::ui::*;

/// Whether the screens keep still, as the settings say.
#[derive(Clone, Copy, PartialEq)]
pub struct Motion(pub State<bool>);

/// Whether to keep still: what the settings say, or still where there are none.
pub fn use_still() -> bool {
    use_try_consume::<Motion>().is_none_or(|motion| (motion.0)())
}

/// `ms`, or no time at all when keeping still.
pub fn time(still: bool, ms: u64) -> u64 {
    if still { 0 } else { ms }
}

/// What an animation does as it is created: run, or be done at once when keeping still.
pub fn start(still: bool) -> OnCreation {
    if still {
        OnCreation::Finish
    } else {
        OnCreation::Run
    }
}

/// `t` from 0 to 1, fast then settling.
pub fn ease_out(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}

/// `t` from 0 to 1, going a little past 1 before settling on it.
pub fn back_out(t: f32) -> f32 {
    const C: f32 = 1.70158;
    let t = t.clamp(0., 1.) - 1.;
    1. + (C + 1.) * t.powi(3) + C * t.powi(2)
}

/// The part of `t` between `from` and `to`, from 0 to 1.
pub fn span(t: f32, from: f32, to: f32) -> f32 {
    ((t - from) / (to - from)).clamp(0., 1.)
}

/// A shake that dies down, in pixels, for `t` from 0 to 1.
pub fn shake(t: f32) -> f32 {
    if t <= 0. || t >= 1. {
        0.
    } else {
        (t * PI * 8.).sin() * (1. - t) * 9.
    }
}

/// `#RRGGBB` of `color`, for the SVGs drawn here.
fn hex(color: Color) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b())
}

static INTRO_SEEN: AtomicBool = AtomicBool::new(false);

/// Whether this is the first time the home screen shows since the wallet opened: its content
/// comes in one after the other then, and only then.
pub fn use_intro() -> bool {
    use_hook(|| !INTRO_SEEN.swap(true, Ordering::Relaxed))
}

/// How long [`Appear`] takes, past its delay.
const APPEAR_MS: u64 = 320;
/// Between one item of a list coming in and the next.
pub const STAGGER_MS: u64 = 35;

/// `child`, fading in and rising into place after `delay` ms when `run`, else there at once.
#[derive(PartialEq)]
pub struct Appear {
    pub child: Element,
    pub run: bool,
    pub delay: u64,
    /// Whether to fill the width, for rows; pills keep their own.
    pub fill: bool,
}

impl Component for Appear {
    fn render(&self) -> impl IntoElement {
        // Out of the `&&`, so the hook runs on every render.
        let still = use_still();
        let run = self.run && !still;
        let delay = self.delay;
        let total = delay + APPEAR_MS;
        let anim = use_animation(move |conf| {
            conf.on_creation(if run {
                OnCreation::Run
            } else {
                OnCreation::Finish
            });
            AnimNum::new(0., total as f32).time(total)
        });
        let p = ease_out(span(anim.get().value(), delay as f32, total as f32));

        rect()
            .maybe(self.fill, |el| el.width(Size::fill()))
            .opacity(p)
            .scale(0.94 + 0.06 * p)
            .offset_y((1. - p) * 10.)
            .child(self.child.clone())
    }
}

/// Steps the bottle's wave and level are drawn in, so its frames are few and cached.
const WAVE_STEPS: u8 = 22;
const LEVEL_STEPS: u8 = 28;

const LOGO_TEXT: &str = include_str!("../assets/logo.svg");
const LIQUEUR: &str =
    r##"<path d="M20 64 q11 -7 22 0 t22 0 t22 0 t22 0 V130 H20 z" fill="#6B1E5C"/>"##;
const SURFACE: &str = r##"<path d="M20 64 q11 -7 22 0 t22 0 t22 0 t22 0" fill="none" stroke="#7EE8DA" stroke-width="4" stroke-linecap="round"/>"##;
/// Eight crests of the wave: enough to cover the bottle wherever it is shifted to.
const WAVE: &str = "q11 -7 22 0 t22 0 t22 0 t22 0 t22 0 t22 0 t22 0 t22 0";

thread_local! {
    static BOTTLES: RefCell<HashMap<(u8, u8), Bytes>> = RefCell::new(HashMap::new());
}

/// The logo with its wave shifted `phase` steps along, the liqueur `level` steps up from empty.
fn bottle_svg(phase: u8, level: u8) -> Bytes {
    BOTTLES.with_borrow_mut(|cache| {
        cache
            .entry((phase, level))
            .or_insert_with(|| {
                // A crest is 44 wide, so shifting by up to one loops seamlessly.
                let dx = phase as f32 * 44. / WAVE_STEPS as f32 - 44.;
                let dy = (LEVEL_STEPS - level) as f32 * 56. / LEVEL_STEPS as f32;
                let svg = LOGO_TEXT
                    .replacen(
                        LIQUEUR,
                        &format!(
                            r##"<g transform="translate({dx} {dy})"><path d="M0 64 {WAVE} V200 H0 z" fill="#6B1E5C"/>"##
                        ),
                        1,
                    )
                    .replacen(
                        SURFACE,
                        &format!(
                            r##"<path d="M0 64 {WAVE}" fill="none" stroke="#7EE8DA" stroke-width="4" stroke-linecap="round"/></g>"##
                        ),
                        1,
                    );
                Bytes::from(svg)
            })
            .clone()
    })
}

/// The logo, its liqueur rising and its wave rolling while `busy`.
#[derive(PartialEq)]
pub struct Bottle {
    pub size: f32,
    pub busy: bool,
}

impl Component for Bottle {
    fn render(&self) -> impl IntoElement {
        let still = use_still();
        if self.busy && !still {
            WavingBottle { size: self.size }.into_element()
        } else {
            logo(self.size).into_element()
        }
    }
}

#[derive(PartialEq)]
struct WavingBottle {
    size: f32,
}

impl Component for WavingBottle {
    fn render(&self) -> impl IntoElement {
        let wave = use_animation(|conf| {
            conf.on_creation(OnCreation::Run);
            conf.on_finish(OnFinish::restart());
            AnimNum::new(0., 1.).time(1300)
        });
        let fill = use_animation(|conf| {
            conf.on_creation(OnCreation::Run);
            AnimNum::new(0.2, 1.)
                .time(1800)
                .ease(Ease::InOut)
                .function(Function::Sine)
        });
        let phase = (wave.get().value() * WAVE_STEPS as f32) as u8 % WAVE_STEPS;
        let level = (fill.get().value() * LEVEL_STEPS as f32).round() as u8;
        SvgViewer::new((format!("bottle-{phase}-{level}"), bottle_svg(phase, level)))
            .width(Size::px(self.size))
            .height(Size::px(self.size))
    }
}

/// How a payment's mark moves.
#[derive(Clone, Copy, PartialEq)]
pub enum Mood {
    /// On its way: an arc turns around it.
    Waiting,
    /// Through: the ring closes, then the mark pops in.
    Done,
    /// Failed: the mark shakes.
    Failed,
    /// Most likely failed: the mark dims.
    Faded,
}

const MARK: f32 = 72.;
const RING: f32 = 94.;
const RING_STEPS: f32 = 40.;

/// A ring of `color` around the mark, `sweep` of it drawn from the top, over a faint full one.
fn ring_svg(color: Color, sweep: f32) -> (String, Bytes) {
    let steps = (sweep.clamp(0., 1.) * RING_STEPS).round();
    let length = 2. * PI * 46. * steps / RING_STEPS;
    let color = hex(color);
    let arc = if steps > 0. {
        format!(
            r#"<circle cx="50" cy="50" r="46" fill="none" stroke="{color}" stroke-width="3.5" stroke-linecap="round" stroke-dasharray="{length} 400" transform="rotate(-90 50 50)"/>"#
        )
    } else {
        String::new()
    };
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><circle cx="50" cy="50" r="46" fill="none" stroke="{color}" stroke-opacity="0.18" stroke-width="3.5"/>{arc}</svg>"#
    );
    (format!("ring-{color}-{steps}"), Bytes::from(svg))
}

/// The large mark of a payment's state, moving as `mood` says.
#[derive(PartialEq)]
pub struct HeroMark {
    pub glyph: Bytes,
    pub color: Color,
    pub mood: Mood,
}

impl Component for HeroMark {
    fn render(&self) -> impl IntoElement {
        let still = use_still();
        let mood = self.mood;
        let waiting = mood == Mood::Waiting && !still;
        // Once around, again and again, while waiting.
        let spin = use_animation_with_dependencies(&waiting, |conf, &waiting| {
            if waiting {
                conf.on_creation(OnCreation::Run);
                conf.on_change(OnChange::Rerun);
                conf.on_finish(OnFinish::restart());
                AnimNum::new(0., 1.).time(1400)
            } else {
                conf.on_change(OnChange::Finish);
                AnimNum::new(0., 0.)
            }
        });
        // How far the mood has come in, from 0 to 1, each time it changes.
        let entry = use_animation_with_dependencies(&mood, move |conf, _| {
            conf.on_creation(start(still));
            conf.on_change(OnChange::Rerun);
            AnimNum::new(0., 1.).time(time(still, 900))
        });
        let turn = spin.get().value();
        let e = entry.get().value();

        let (sweep, rotation, scale, opacity, offset) = match mood {
            Mood::Waiting => (
                0.28,
                turn * 360.,
                1. + 0.04 * (turn * 2. * PI).sin(),
                1.,
                0.,
            ),
            Mood::Done => {
                let pop = 0.6 + 0.4 * back_out(span(e, 0.45, 1.));
                (ease_out(span(e, 0., 0.55)), 0., pop, 1., 0.)
            }
            Mood::Failed => (1., 0., 1., 1., shake(e)),
            Mood::Faded => (1., 0., 1., 1. - 0.45 * ease_out(e), 0.),
        };
        let (ring_key, ring) = ring_svg(self.color, sweep);

        rect()
            .width(Size::px(RING))
            .height(Size::px(RING))
            .center()
            .offset_x(offset)
            .child(
                rect()
                    .position(Position::new_absolute().top(0.).left(0.))
                    .width(Size::px(RING))
                    .height(Size::px(RING))
                    .rotate(rotation)
                    .opacity(opacity)
                    .child(
                        SvgViewer::new((ring_key, ring))
                            .width(Size::px(RING))
                            .height(Size::px(RING)),
                    ),
            )
            // Round like the ring, so the glyph needs no circle of its own.
            .child(
                rect()
                    .scale(scale)
                    .opacity(opacity)
                    .width(Size::px(MARK))
                    .height(Size::px(MARK))
                    .corner_radius(MARK / 2.)
                    .background(self.color.with_a(40))
                    .center()
                    .child(icon(self.glyph.clone(), MARK * 0.5, self.color)),
            )
    }
}
