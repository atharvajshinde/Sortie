use crate::color::Rgba8;
use crate::font::{Face, FontAtlas};
use crate::ui_overlay::{Place, UiItem, UiPage};

use super::layout::{paginate, picture_rect};
use super::{Hit, Rect, Theme, UiMetrics, fit_text, hud_scale, layout_page, wrap_text};

fn font() -> FontAtlas {
    FontAtlas::load().expect("embedded atlas decodes")
}

fn page(place: Place, n: usize, focus: usize) -> UiPage {
    UiPage {
        path: vec!["Settings".to_owned()],
        title: "Controls".to_owned(),
        items: (0..n).map(|i| UiItem::link(format!("Item {i}"))).collect(),
        focus,
        help: "What this item does, in one plain sentence that may wrap.".to_owned(),
        keys: vec![
            ("Enter".to_owned(), "Open".to_owned()),
            ("Esc".to_owned(), "Back".to_owned()),
        ],
        place,
        ..UiPage::default()
    }
}

const VIEWPORTS: [(u32, u32); 5] = [
    (960, 540),
    (1280, 720),
    (1280, 800),
    (1920, 1080),
    (3840, 2160),
];

#[test]
fn every_page_fits_and_shows_its_focus() {
    let f = font();
    for place in [Place::Left, Place::Wide, Place::Centre] {
        for n in [1, 3, 8, 29, 60] {
            for (w, h) in VIEWPORTS {
                for focus in [0, n / 2, n - 1] {
                    let p = page(place, n, focus);
                    let l = layout_page(&f, w, h, &p);
                    let what = format!("{place:?} {w}x{h} n={n} focus={focus}");
                    let screen = Rect::new(0.0, 0.0, w as f32, h as f32);
                    assert!(screen.encloses(&l.card), "{what}");
                    let floor = l.pager.map_or(l.help.y, |(r, ..)| r.y);
                    for (_, r) in &l.rows {
                        assert!(l.card.encloses(r), "{what}");
                        assert!(r.bottom() <= floor + 0.5, "{what}");
                    }
                    for pair in l.rows.windows(2) {
                        assert!(pair[0].1.bottom() <= pair[1].1.y + 0.01, "{what}");
                    }
                    assert!(l.rows.iter().any(|(i, _)| *i == focus), "{what}");
                }
            }
        }
    }
}

#[test]
fn turning_pages_reaches_every_item() {
    let f = font();
    let mut p = page(Place::Left, 40, 0);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..10 {
        let l = layout_page(&f, 1280, 720, &p);
        seen.extend(l.rows.iter().map(|(i, _)| *i));
        p.focus = l.next_first;
    }
    assert_eq!(seen.len(), 40);
}

#[test]
fn the_edge_between_two_pictures_is_dragged_on_the_picture() {
    let f = font();
    let mut p = page(Place::Wide, 2, 0);
    p.items[0] = UiItem::Compare {
        pair: Default::default(),
        tags: Default::default(),
        label: "Edge".to_owned(),
        permille: 500,
    };
    let l = layout_page(&f, 1280, 720, &p);
    let at = picture_rect(&UiMetrics::new(1280, 720), l.rows[0].1);
    assert!(l.rows[0].1.encloses(&at));
    let y = at.y + at.h * 0.5;
    assert_eq!(l.hit(&p, at.x + at.w * 0.25, y), Some(Hit::Track(0, 0.25)));
    assert_eq!(l.track_fraction(0, at.right() + 50.0), Some(1.0));
    // Its label is a row like any other.
    assert_eq!(l.hit(&p, at.x, at.bottom() + 9.0), Some(Hit::Item(0)));
}

#[test]
fn a_heading_stays_with_its_first_row() {
    let items: Vec<UiItem> = (0..15)
        .map(|i| {
            if i % 4 == 3 {
                UiItem::Heading("Group".to_owned())
            } else {
                UiItem::link("Row")
            }
        })
        .collect();
    for (_, end) in paginate(&items, &[10.0; 15], 40.0) {
        assert!(!matches!(items[end - 1], UiItem::Heading(_)));
    }
}

#[test]
fn the_mouse_hits_rows_tracks_and_the_way_back() {
    let f = font();
    let mut p = page(Place::Wide, 3, 0);
    p.items[1] = UiItem::Slider {
        label: "Volume".to_owned(),
        value: "50%".to_owned(),
        permille: 500,
    };
    p.items[2] = UiItem::fact("Read", "only");
    let l = layout_page(&f, 1280, 720, &p);
    let mid = |r: Rect| (r.x + r.w * 0.5, r.y + r.h * 0.5);
    let (x, y) = mid(l.rows[0].1);
    assert_eq!(l.hit(&p, x, y), Some(Hit::Item(0)));
    let track = l.tracks[0].1;
    let (x, y) = mid(track);
    assert_eq!(l.hit(&p, x, y), Some(Hit::Track(1, 0.5)));
    assert_eq!(l.hit(&p, track.x - 1.0, y), Some(Hit::Track(1, 0.0)));
    let (x, y) = mid(l.rows[2].1);
    assert_eq!(l.hit(&p, x, y), Some(Hit::Card));
    assert_eq!(l.hit(&p, l.path.x + 2.0, l.path.y + 2.0), Some(Hit::Back));
    assert_eq!(l.hit(&p, 1270.0, 360.0), None);
}

/// WCAG relative luminance contrast.
fn contrast(a: Rgba8, b: Rgba8) -> f64 {
    let lum = |c: Rgba8| {
        let ch = |v: u8| {
            let s = f64::from(v) / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.0[0]) + 0.7152 * ch(c.0[1]) + 0.0722 * ch(c.0[2])
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[test]
fn text_contrast_is_at_least_4_5_in_both_themes() {
    for t in [Theme::DAY, Theme::NIGHT] {
        for (what, fg, bg) in [
            ("ink", t.ink, t.paper),
            ("dim", t.dim, t.paper),
            ("accent", t.accent, t.paper),
            ("on accent", t.on_accent, t.accent),
            ("caution", t.caution, t.paper),
        ] {
            let c = contrast(fg, bg);
            assert!(c >= 4.5, "{what} is {c:.2}");
        }
    }
}

#[test]
fn scaled_sizes_grow_with_the_viewport() {
    assert_eq!(UiMetrics::new(1280, 720).body, 15.0);
    assert_eq!(UiMetrics::new(1280, 800).body, 15.0);
    assert_eq!(UiMetrics::new(3840, 2160).body, 45.0);
}

#[test]
fn a_scrolled_list_reaches_every_item_and_stays_in_its_window() {
    let f = font();
    let mut p = page(Place::Left, 30, 0);
    let mut seen = std::collections::BTreeSet::new();
    for at in (0..2000).step_by(40) {
        p.scroll = Some(at as f32);
        let l = layout_page(&f, 1280, 720, &p);
        let w = l.window.expect("too long to fit");
        assert!(l.pager.is_none() && l.card.encloses(&w));
        assert_eq!(l.scroll[1], (at as f32).min(l.scroll[0]).round());
        for (i, r) in &l.rows {
            if w.encloses(r) {
                seen.insert(*i);
                let hit = l.hit(&p, r.x + 9.0, r.y + r.h * 0.5);
                assert_eq!(hit, Some(Hit::Item(*i)));
            }
        }
        // A row under the help cannot be hit through it.
        assert_eq!(l.hit(&p, w.x + 9.0, w.bottom() + 1.0), Some(Hit::Card));
    }
    assert_eq!(seen.len(), 30);
    // A short list has nothing to scroll.
    let mut short = page(Place::Left, 3, 0);
    short.scroll = Some(500.0);
    assert!(layout_page(&f, 1280, 720, &short).window.is_none());
}

#[test]
fn touch_screens_get_text_by_the_inch() {
    // In dp, 160 to the inch: about the size phones use themselves.
    for (w, h, dpi) in [(2400, 1080, 420.0), (1600, 720, 320.0), (2560, 1600, 320.0)] {
        let m = UiMetrics::sized(w, h, Some(dpi));
        let dp = dpi / 160.0;
        assert!(m.body / dp >= 11.0, "{w}x{h}: {}", m.body / dp);
        assert!(m.row / dp >= 33.0, "{w}x{h}: {}", m.row / dp);
        let plain = UiMetrics::sized(w, h, None);
        assert!(m.scale >= plain.scale);
    }
    assert_eq!(hud_scale(1080.0, None), 1.5);
    assert!(hud_scale(1080.0, Some(420.0)) > 1.8);
}

#[test]
fn fit_text_adds_an_ellipsis_only_when_needed() {
    let f = font();
    assert_eq!(fit_text(&f, Face::Ui, 16.0, "Short", 200.0), "Short");
    let cut = fit_text(&f, Face::Ui, 16.0, "A very long line of menu text", 80.0);
    assert!(cut.ends_with('…'));
    assert!(f.text_width(Face::Ui, 16.0, &cut) <= 80.0);
}

#[test]
fn wrap_text_respects_width_and_keeps_every_word() {
    let f = font();
    let text = "Take off from runway 34, fly through the north gate, return and land";
    let lines = wrap_text(&f, Face::Ui, 16.0, text, 200.0);
    assert!(lines.len() > 1);
    for l in &lines {
        assert!(f.text_width(Face::Ui, 16.0, l) <= 200.0, "{l}");
    }
    assert_eq!(lines.join(" "), text);
}
