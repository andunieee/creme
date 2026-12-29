//! The services on the home screen: the servers the wallet opened reusable flows with, each a
//! round icon that reopens its latest flow.

use freya::{icons::lucide, prelude::*, router::RouterContext};
use freya_cop::CopUri;

use crate::{
    app::Route,
    back::OnBack,
    engine::ServiceView,
    fmt,
    motion::{Appear, STAGGER_MS},
    screens::sheet_card,
    state::{FlowRequest, PendingFlow},
    ui::*,
};

/// How many services show when none is pinned.
const SHOWN: usize = 6;

/// Behind a letter avatar, picked by the name.
const AVATAR_COLORS: [Color; 6] = [
    ACCENT,
    CASSIS_BRIGHT,
    PENDING,
    NEGATIVE,
    Color::from_rgb(110, 142, 251),
    Color::from_rgb(132, 204, 98),
];

/// What a service is called: what it said, else its key.
fn title(service: &ServiceView) -> String {
    service.name.clone().unwrap_or_else(|| {
        CopUri::parse(&service.uri)
            .map(|uri| fmt::short(&uri.endpoint))
            .unwrap_or_default()
    })
}

/// The service's icon in a circle, or the first letter of its name on a color of its own.
pub(crate) fn avatar(name: &str, icon: Option<&[u8]>, size: f32) -> Rect {
    let circle = rect()
        .width(Size::px(size))
        .height(Size::px(size))
        .corner_radius(size / 2.)
        .overflow(Overflow::Clip)
        .center();
    match icon {
        Some(bytes) if bytes.trim_ascii_start().starts_with(b"<") => {
            circle.background(Color::WHITE).child(
                SvgViewer::new(Bytes::copy_from_slice(bytes))
                    .width(Size::fill())
                    .height(Size::fill()),
            )
        }
        Some(bytes) => circle.child(
            ImageViewer::new(Bytes::copy_from_slice(bytes))
                .width(Size::fill())
                .height(Size::fill())
                .aspect_ratio(AspectRatio::Max)
                .image_cover(ImageCover::Center),
        ),
        None => {
            let hash = name
                .bytes()
                .fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize));
            let color = AVATAR_COLORS[hash % AVATAR_COLORS.len()];
            let letter = name
                .chars()
                .find(|c| c.is_alphanumeric())
                .map_or("?".to_owned(), |c| c.to_uppercase().collect());
            circle.background(color.with_a(56)).child(
                label()
                    .font_size(size * 0.42)
                    .font_weight(FontWeight::BOLD)
                    .color(color)
                    .text(letter),
            )
        }
    }
}

/// Reopen the latest flow with `service`.
fn open(mut pending_flow: State<Option<FlowRequest>>, service: &ServiceView) {
    let Ok(uri) = CopUri::parse(&service.uri) else {
        return;
    };
    pending_flow.set(Some(FlowRequest {
        uri,
        session: Some(service.session.clone()),
    }));
    let _ = RouterContext::get().push(Route::Order);
}

/// The pinned services, or the latest ones when none is, and a way to pin them. With `intro`,
/// they come in one after the other.
#[derive(PartialEq)]
pub struct Services {
    pub intro: bool,
}

impl Component for Services {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let refresh = use_refresh();
        let pending_flow = use_consume::<PendingFlow>().0;
        let mut editing = use_state(|| false);

        // The last ones loaded, kept while they load again.
        let mut services = use_state(Vec::<ServiceView>::new);
        use_future({
            let engine = engine.clone();
            move || {
                let _ = refresh();
                let engine = engine.clone();
                async move {
                    if let Ok(list) = engine.services() {
                        services.set(list);
                    }
                }
            }
        });

        let all = services.read().clone();
        if all.is_empty() {
            return rect().into_element();
        }
        let pinned: Vec<&ServiceView> = all.iter().filter(|s| s.pinned).collect();
        let shown: Vec<&ServiceView> = if pinned.is_empty() {
            all.iter().take(SHOWN).collect()
        } else {
            pinned
        };
        let colors = palette();

        let intro = self.intro;
        let tiles = shown.into_iter().enumerate().map(|(i, service)| {
            let name = title(service);
            let picture = avatar(&name, service.icon.as_deref(), 52.);
            let service = service.clone();
            let key = service.uri.clone();
            let tile = rect()
                .width(Size::px(68.))
                .spacing(6.)
                .cross_align(Alignment::center())
                .cursor(CursorIcon::Pointer)
                .on_press(move |_| open(pending_flow, &service))
                .child(picture)
                .child(
                    label()
                        .width(Size::fill())
                        .font_size(12.)
                        .color(colors.text_secondary)
                        .text_align(TextAlign::Center)
                        .max_lines(1)
                        .text_overflow(TextOverflow::Ellipsis)
                        .text(name),
                );
            rect()
                .key(key)
                .child(Appear {
                    child: tile.into_element(),
                    run: intro,
                    delay: i as u64 * STAGGER_MS,
                    fill: false,
                })
                .into_element()
        });

        rect()
            .width(Size::fill())
            .spacing(10.)
            .child(
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .content(Content::flex())
                    .cross_align(Alignment::center())
                    .child(rect().width(Size::flex(1.)).child(heading("Contacts")))
                    .child(
                        label()
                            .font_size(13.)
                            .color(ACCENT)
                            .text("Edit")
                            .on_press(move |_| editing.set(true)),
                    ),
            )
            .child(
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .content(Content::wrap_spacing(10.))
                    .spacing(8.)
                    .children(tiles),
            )
            .maybe(editing(), |el| {
                el.child(
                    overlay(PinSheet {
                        services: all.clone(),
                        editing,
                    })
                    .child(OnBack::new(move || {
                        let mut editing = editing;
                        editing.set(false)
                    })),
                )
            })
            .into_element()
    }
}

/// Every service, each pinned to the home screen or not, and a way to delete it.
#[derive(PartialEq)]
struct PinSheet {
    services: Vec<ServiceView>,
    editing: State<bool>,
}

impl Component for PinSheet {
    fn render(&self) -> impl IntoElement {
        let engine = use_engine();
        let refresh = use_refresh();
        let mut editing = self.editing;
        let colors = palette();

        let rows = self.services.iter().map(|service| {
            let name = title(service);
            let pinned = service.pinned;
            let pin_uri = service.uri.clone();
            let delete_uri = service.uri.clone();
            let pin_engine = engine.clone();
            let delete_engine = engine.clone();
            rect()
                .key(service.uri.clone())
                .horizontal()
                .width(Size::fill())
                .content(Content::flex())
                .padding((8., 0.))
                .spacing(12.)
                .cross_align(Alignment::center())
                .child(avatar(&name, service.icon.as_deref(), 36.))
                .child(
                    label()
                        .width(Size::flex(1.))
                        .font_size(15.)
                        .max_lines(1)
                        .text_overflow(TextOverflow::Ellipsis)
                        .text(name),
                )
                .child(
                    rect()
                        .padding(6.)
                        .cursor(CursorIcon::Pointer)
                        .on_press(move |_| {
                            if pin_engine.pin_service(&pin_uri, !pinned).is_ok() {
                                bump(refresh);
                            }
                        })
                        .child(if pinned {
                            icon(lucide::pin(), 20., ACCENT)
                        } else {
                            icon(lucide::pin_off(), 20., colors.text_secondary)
                        }),
                )
                .child(
                    rect()
                        .padding(6.)
                        .cursor(CursorIcon::Pointer)
                        .on_press(move |_| {
                            if delete_engine.delete_service(&delete_uri).is_ok() {
                                bump(refresh);
                            }
                        })
                        .child(icon(lucide::trash_2(), 20., NEGATIVE)),
                )
                .into_element()
        });

        sheet_card()
            .child(
                label()
                    .font_size(18.)
                    .font_weight(FontWeight::BOLD)
                    .text("Edit contacts"),
            )
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::window_percent(50.))
                    .child(rect().width(Size::fill()).children(rows)),
            )
            .child(
                wide_button("Done")
                    .filled()
                    .on_press(move |_| editing.set(false)),
            )
    }
}
