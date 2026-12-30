//! What goes on each lane, computed once per change of the document.

use crate::editor::desk::{gaps, Gap, Sel};
use crate::editor::doc::{number, overlay_name, Doc};
use crate::editor::text::*;
use crate::icons::regular as ic;
use crate::theme::Tokens;
use egui::Color32;
use takeo_core::model::*;
use takeo_core::time::{TimeRange, Us};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Element,
    Zoom,
    Full,
    Camera,
    Main,
    Caption,
    Music,
}
impl Kind {
    pub fn color(self) -> Color32 {
        match self {
            Kind::Element => Tokens::OVERLAY,
            Kind::Zoom => Tokens::ZOOM,
            // The same family as the recording: it is the recording that grows.
            Kind::Full => Color32::from_rgb(0x6E, 0x7F, 0xF0),
            Kind::Camera => Tokens::AUDIO,
            Kind::Main => Tokens::VIDEO,
            Kind::Caption => Tokens::CAPTION,
            Kind::Music => Tokens::MUSIC,
        }
    }
    pub fn height(self) -> f32 {
        match self {
            Kind::Main => 58.0,
            Kind::Caption => 22.0,
            _ => 26.0,
        }
    }
    pub fn label(self) -> &'static str {
        t(match self {
            Kind::Element => K::LaneElements,
            Kind::Zoom => K::LaneZoom,
            Kind::Full => K::LaneFull,
            Kind::Camera => K::LaneCamera,
            Kind::Main => K::LaneVideo,
            Kind::Caption => K::LaneCaptions,
            Kind::Music => K::LaneMusic,
        })
    }
    pub fn icon(self) -> &'static str {
        match self {
            Kind::Element => ic::TEXTBOX,
            Kind::Zoom => ic::MAGNIFYING_GLASS_PLUS,
            Kind::Full => ic::CORNERS_OUT,
            Kind::Camera => ic::WEBCAM,
            Kind::Main => ic::FILM_STRIP,
            Kind::Caption => ic::SUBTITLES,
            Kind::Music => ic::MUSIC_NOTES,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub sel: Sel,
    pub range: TimeRange,
    pub icon: &'static str,
    pub label: String,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Lane {
    pub kind: Kind,
    /// Sorted by start; never overlapping.
    pub items: Vec<Item>,
}
#[derive(Debug, Clone, Default)]
pub struct Lanes {
    pub rev: u64,
    pub lanes: Vec<Lane>,
    pub gaps: Vec<Gap>,
    /// Chapters: where, name, id.
    pub flags: Vec<(Us, String, Id)>,
    /// Moments worth snapping to, sorted.
    pub edges: Vec<Us>,
}

pub fn overlay_icon(k: &OverlayKind) -> &'static str {
    match k {
        OverlayKind::Text { .. } => ic::TEXT_T,
        OverlayKind::LowerThird { .. } => ic::IDENTIFICATION_CARD,
        OverlayKind::Callout { .. } => ic::CHAT_CIRCLE_DOTS,
        OverlayKind::Arrow { .. } => ic::ARROW_UP_RIGHT,
        OverlayKind::Outline { .. } => ic::RECTANGLE,
        OverlayKind::Spotlight { .. } => ic::LIGHTBULB,
        OverlayKind::Redact { .. } => ic::EYE_SLASH,
        OverlayKind::Image { .. } => ic::IMAGE,
        OverlayKind::Step { .. } => ic::NUMBER_CIRCLE_ONE,
        OverlayKind::ProgressBar { .. } => ic::GAUGE,
        OverlayKind::Ink { .. } => ic::PEN_NIB,
        OverlayKind::Board { .. } => ic::CHALKBOARD,
        OverlayKind::Motion { .. } => ic::SPARKLE,
        OverlayKind::Highlight(_) => ic::MEGAPHONE,
    }
}
/// What the person wrote on it, or what it is.
pub fn overlay_label(k: &OverlayKind) -> String {
    let own = match k {
        OverlayKind::Text { text, .. } | OverlayKind::Callout { text, .. } => text.replace('\n', " "),
        OverlayKind::LowerThird { title, .. } => title.clone(),
        // Its lines are different things, and the `*` only give a colour.
        OverlayKind::Highlight(h) => {
            let said = [&h.text, &h.kicker, &h.detail].map(|s| s.replace('*', ""));
            let lines = |s: String| {
                let l: Vec<&str> = s.split('\n').map(str::trim).filter(|l| !l.is_empty()).collect();
                l.join(" · ")
            };
            said.map(lines)
                .into_iter()
                .find(|s| !s.is_empty())
                .unwrap_or_default()
        }
        _ => String::new(),
    };
    match own.trim() {
        "" => overlay_name(k).to_owned(),
        own => own.to_owned(),
    }
}
/// Of a moment. Most are short, and the whole name of a camera that takes the screen would not fit.
pub fn layout_label(l: &CameraLayout) -> &'static str {
    t(match l {
        CameraLayout::Hidden => K::LayoutHidden,
        CameraLayout::Corner { .. } => K::LayoutCorner,
        CameraLayout::Free { .. } => K::LayoutFree,
        CameraLayout::Full => K::CameraFull,
        CameraLayout::Split { .. } => K::LayoutSplit,
    })
}
pub fn music_label(path: &str) -> String {
    match path {
        "builtin:calm" => t(K::BedCalm).into(),
        "builtin:focus" => t(K::BedFocus).into(),
        "builtin:upbeat" => t(K::BedUpbeat).into(),
        p => {
            let file = p.rsplit(['/', '\\', ':']).next().unwrap_or(p);
            file.rsplit_once('.').map_or(file, |f| f.0).to_owned()
        }
    }
}

/// Puts what overlaps on different rows, the first that has room.
fn pack(mut items: Vec<Item>, kind: Kind) -> Vec<Lane> {
    items.sort_by_key(|i| (i.range.start, i.range.end));
    let mut rows: Vec<Lane> = vec![];
    for i in items {
        let row = rows
            .iter_mut()
            .find(|r| r.items.last().is_none_or(|l| l.range.end <= i.range.start));
        match row {
            Some(r) => r.items.push(i),
            None => rows.push(Lane { kind, items: vec![i] }),
        }
    }
    rows
}

impl Lanes {
    pub fn new(doc: &Doc) -> Self {
        let (p, map) = (doc.p(), doc.map());
        let item = |sel: Sel, at: Vec<TimeRange>, icon, label: String| {
            at.into_iter()
                .map(|range| Item {
                    sel: sel.clone(),
                    range,
                    icon,
                    label: label.clone(),
                })
                .collect::<Vec<_>>()
        };
        let overlays: Vec<Item> = p
            .overlays
            .iter()
            .flat_map(|o| {
                item(
                    Sel::Overlay(o.id.clone()),
                    map.shown(o),
                    overlay_icon(&o.kind),
                    overlay_label(&o.kind),
                )
            })
            .collect();
        let zooms: Vec<Item> = p
            .zooms
            .iter()
            .flat_map(|z| {
                let icon = match z.focus {
                    ZoomFocus::Fixed { .. } => ic::CROSSHAIR,
                    ZoomFocus::FollowCursor => ic::MAGNIFYING_GLASS_PLUS,
                };
                item(
                    Sel::Zoom(z.id.clone()),
                    map.resolve(&z.span),
                    icon,
                    format!("{}×", number(z.scale as f64, 1)),
                )
            })
            .collect();
        let full: Vec<Item> = p
            .full_spans
            .iter()
            .flat_map(|f| {
                item(
                    Sel::Full(f.id.clone()),
                    map.resolve(&f.span),
                    ic::CORNERS_OUT,
                    t(if f.camera {
                        K::FullWithCamera
                    } else {
                        K::FullScreenOnly
                    })
                    .into(),
                )
            })
            .collect();
        let camera: Vec<Item> = p
            .camera_spans
            .iter()
            .flat_map(|c| {
                item(
                    Sel::Camera(c.id.clone()),
                    map.resolve(&c.span),
                    ic::USER_RECTANGLE,
                    layout_label(&c.layout).into(),
                )
            })
            .collect();
        let main = p
            .clips
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                let (icon, label) = match &c.source {
                    ClipSource::Take { take } => (
                        ic::MONITOR,
                        p.take(take)
                            .map(|t| t.name.clone())
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| t(K::Recording).into()),
                    ),
                    ClipSource::Card { card } => (
                        ic::CARDS,
                        if card.title.trim().is_empty() {
                            t(K::Card).into()
                        } else {
                            card.title.replace('\n', " ")
                        },
                    ),
                };
                Some(Item {
                    sel: Sel::Clip(c.id.clone()),
                    range: map.clip_range(i)?,
                    icon,
                    label,
                })
            })
            .collect();
        let mut captions: Vec<Item> = vec![];
        if p.captions.enabled {
            for c in doc.cues().iter() {
                let start = captions.last().map_or(c.start, |l| l.range.end.max(c.start));
                if c.end > start {
                    captions.push(Item {
                        sel: Sel::None,
                        range: TimeRange::new(start, c.end),
                        icon: "",
                        label: c.text().replace('\n', " "),
                    });
                }
            }
        }
        let music: Vec<Item> = p
            .music
            .iter()
            .flat_map(|m| {
                item(
                    Sel::Music(m.id.clone()),
                    map.resolve(&m.span),
                    ic::MUSIC_NOTES,
                    music_label(&m.path),
                )
            })
            .collect();

        // The recording comes first, so it is in sight however many elements there are.
        let mut lanes = vec![Lane {
            kind: Kind::Main,
            items: main,
        }];
        let mut zooms = pack(zooms, Kind::Zoom);
        if zooms.is_empty() {
            zooms.push(Lane {
                kind: Kind::Zoom,
                items: vec![],
            });
        }
        lanes.append(&mut zooms);
        lanes.append(&mut pack(full, Kind::Full));
        lanes.append(&mut pack(camera, Kind::Camera));
        lanes.append(&mut pack(overlays, Kind::Element));
        if !captions.is_empty() {
            lanes.push(Lane {
                kind: Kind::Caption,
                items: captions,
            });
        }
        lanes.append(&mut pack(music, Kind::Music));

        let mut flags: Vec<_> = p
            .chapters
            .iter()
            .filter_map(|c| {
                let at = match &c.at.anchor {
                    Anchor::Timeline => Some(c.at.start),
                    Anchor::Take { take } | Anchor::TakePoint { take } => {
                        map.source_to_timeline_or_next(take, c.at.start)
                    }
                }?;
                (at < map.duration).then(|| (at, c.title.clone(), c.id.clone()))
            })
            .collect();
        flags.sort_by_key(|f| f.0);
        let mut edges: Vec<Us> = lanes
            .iter()
            .filter(|l| l.kind != Kind::Caption)
            .flat_map(|l| &l.items)
            .flat_map(|i| [i.range.start, i.range.end])
            .chain([0, map.duration])
            .chain(flags.iter().map(|f| f.0))
            .collect();
        edges.sort_unstable();
        edges.dedup();
        Self {
            rev: doc.rev(),
            lanes,
            gaps: gaps(p, map),
            flags,
            edges,
        }
    }
    /// Space available around `range` on the lane that holds `sel`, so that two zooms never fight.
    pub fn room(&self, sel: &Sel, range: TimeRange, end: Us) -> TimeRange {
        let mut room = TimeRange::new(0, end);
        // Texts and music may overlap: they move to another row.
        if matches!(sel, Sel::Overlay(_) | Sel::Music(_) | Sel::Chapter(_)) {
            return room;
        }
        for i in self.lanes.iter().flat_map(|l| &l.items) {
            let same = std::mem::discriminant(&i.sel) == std::mem::discriminant(sel) && i.sel != *sel;
            if !same {
                continue;
            }
            if i.range.end <= range.start {
                room.start = room.start.max(i.range.end);
            } else if i.range.start >= range.end {
                room.end = room.end.min(i.range.start);
            }
        }
        room
    }
}
