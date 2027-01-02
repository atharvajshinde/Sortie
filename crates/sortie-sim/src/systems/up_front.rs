//! The keys below the HUD and the pages of their display.
//!
//! Every jet has other keys, but they lead to the same pages: a key opens a
//! page, digits fill the field that is marked, and ENTER takes them over.

use super::navigation::{Navigation, Source};
use super::panel::{Panel, Switch};
use super::radios::CHANNELS;

/// Feet in a metre, and metres in a nautical mile.
const FT_PER_M: f64 = 3.280_84;
const M_PER_NM: f64 = 1852.0;
/// Lines of the display, and the digits that a field takes.
pub const LINES: usize = 5;
const MOST_DIGITS: usize = 6;
/// A key that the pilot holds may drop out for this long, s.
const HELD_S: f64 = 0.15;

/// A page of the display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    /// Flight data, as long as no key has been pressed.
    #[default]
    Home,
    /// Steerpoint: number, place, height, time.
    Steer,
    /// Way to the steerpoint, and fuel on arrival.
    Cruise,
    /// Clock and stopwatch.
    Time,
    /// Keeps the place below the jet.
    Mark,
    /// Corrects the platform over a known place.
    Fix,
    /// Pressure for the altimeter.
    Altimeter,
    /// Height of the low warning.
    Low,
    /// TACAN, landing system and course.
    Beacons,
    /// All steerpoints.
    List,
    /// First and second radio.
    Radio(usize),
    /// Identification.
    Identity,
    /// The other jets of the flight.
    Datalink,
    /// Faults of the jet.
    Faults,
    /// Wind and clouds.
    Weather,
}

/// Pages that MENU goes through.
const ROUND: [Page; 9] = [
    Page::Home,
    Page::Steer,
    Page::Cruise,
    Page::Time,
    Page::Mark,
    Page::Fix,
    Page::Altimeter,
    Page::Low,
    Page::List,
];

/// Keys, and what they mean.
const KEYS: [(Switch, Key); 40] = {
    use Key::*;
    [
        (Switch::Key0, Digit(0)),
        (Switch::Key1, Digit(1)),
        (Switch::Key2, Digit(2)),
        (Switch::Key3, Digit(3)),
        (Switch::Key4, Digit(4)),
        (Switch::Key5, Digit(5)),
        (Switch::Key6, Digit(6)),
        (Switch::Key7, Digit(7)),
        (Switch::Key8, Digit(8)),
        (Switch::Key9, Digit(9)),
        (Switch::KeyClear, Clear),
        (Switch::KeyEnter, Enter),
        (Switch::KeyMenu, Menu),
        (Switch::KeyRecall, Clear),
        (Switch::KeyShift, Shift),
        (Switch::NavigationEnter, Enter),
        (Switch::PageNavigation, Open(Page::Steer, 0)),
        (Switch::PageTacan, Open(Page::Beacons, 0)),
        (Switch::PageLanding, Open(Page::Beacons, 1)),
        (Switch::PageBeacon, Open(Page::Beacons, 2)),
        (Switch::PageDatalink, Open(Page::Datalink, 0)),
        (Switch::PageRadio1, Open(Page::Radio(0), 0)),
        (Switch::PageRadio2, Open(Page::Radio(1), 0)),
        (Switch::PageIdentity, Open(Page::Identity, 0)),
        (Switch::PageList, Open(Page::List, 0)),
        (Switch::SideLeft1, Open(Page::Steer, 0)),
        (Switch::SideLeft2, Open(Page::Beacons, 0)),
        (Switch::SideLeft3, Open(Page::Beacons, 1)),
        (Switch::SideRight1, Open(Page::Radio(0), 0)),
        (Switch::SideRight2, Open(Page::Radio(1), 0)),
        (Switch::SideRight3, Open(Page::Identity, 0)),
        (Switch::Option1, Field(0)),
        (Switch::Option2, Field(1)),
        (Switch::Option3, Field(2)),
        (Switch::Option4, Field(3)),
        (Switch::Option5, Field(4)),
        (Switch::DataControl, Sequence),
        (Switch::FaultAcknowledge, Open(Page::Faults, 0)),
        (Switch::EmergencyKey, Emergency),
        (Switch::PageWeather, Open(Page::Weather, 0)),
    ]
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Digit(u8),
    Clear,
    Enter,
    Menu,
    Shift,
    Open(Page, usize),
    Field(usize),
    /// On to the next field, or back to the flight data.
    Sequence,
    /// Emergency frequency and code.
    Emergency,
}

/// The keys and what they have led to.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct UpFront {
    /// The page that is open.
    pub page: Page,
    /// The field that digits go to.
    pub field: usize,
    digits: [u8; MOST_DIGITS],
    typed: usize,
    /// The last entry could not be taken over.
    pub refused: bool,
    shifted: bool,
    /// The key that is down, and how long it still counts as such.
    down: Option<(usize, f64)>,
    /// Digits open pages from the flight data, as their labels say.
    pub digits_open: bool,
}

/// The page that a digit opens in the F-16C, by the labels of its keys.
fn page_of(digit: u8) -> Page {
    match digit {
        1 => Page::Beacons,
        2 => Page::Low,
        3 => Page::Datalink,
        4 => Page::Steer,
        5 => Page::Cruise,
        6 => Page::Time,
        7 => Page::Mark,
        8 => Page::Fix,
        9 => Page::Altimeter,
        _ => Page::Home,
    }
}

impl Page {
    fn fields(self) -> usize {
        match self {
            Self::Steer => 5,
            Self::Beacons => 3,
            Self::Identity => 2,
            Self::Low | Self::Altimeter | Self::Radio(_) => 1,
            _ => 0,
        }
    }
}

impl UpFront {
    /// Whether the page is open that a key leads to.
    pub fn has_open(&self, key: Switch) -> bool {
        let leads = |k: &(Switch, Key)| match k.1 {
            Key::Open(page, _) => k.0 == key && page == self.page,
            _ => false,
        };
        KEYS.iter().any(leads)
    }

    /// What has been typed. A leading zero with more behind it is a minus.
    fn number(&self) -> i32 {
        let all = &self.digits[..self.typed];
        let n = all.iter().fold(0, |n, d| n * 10 + i32::from(*d));
        if self.typed > 1 && all[0] == 0 { -n } else { n }
    }

    fn open(&mut self, page: Page, field: usize) {
        (self.page, self.field, self.typed) = (page, field, 0);
    }

    pub(super) fn step(nav: &mut Navigation, panel: &Panel, dt_s: f64) {
        let now = KEYS.iter().position(|(s, _)| panel.on(*s));
        let me = &mut nav.up_front;
        let was = me.down;
        me.down = match (now, was) {
            (Some(i), _) => Some((i, HELD_S)),
            (None, Some((i, s))) if s > dt_s => Some((i, s - dt_s)),
            _ => None,
        };
        if let Some(i) = now.filter(|i| was.is_none_or(|w| w.0 != *i)) {
            Self::press(nav, KEYS[i].1, panel);
        }
    }

    fn press(nav: &mut Navigation, key: Key, panel: &Panel) {
        let me = &mut nav.up_front;
        me.refused = false;
        match key {
            Key::Digit(d) => {
                let opens = me.page == Page::Home || me.page.fields() == 0 || me.shifted;
                if opens && (me.digits_open || me.shifted) {
                    me.shifted = false;
                    me.open(page_of(d), 0);
                    if d == 0 {
                        nav.choose(0);
                    }
                } else if me.page.fields() > 0 && me.typed < MOST_DIGITS {
                    me.digits[me.typed] = d;
                    me.typed += 1;
                }
            }
            Key::Clear if me.typed > 0 => me.typed = 0,
            Key::Clear if me.page == Page::Time && nav.stopwatch != (0.0, false) => {
                nav.stopwatch = (0.0, false);
            }
            Key::Clear => me.open(Page::Home, 0),
            Key::Shift => me.shifted = !me.shifted,
            Key::Menu => {
                let at = ROUND.iter().position(|p| *p == me.page).unwrap_or(0);
                me.open(ROUND[(at + 1) % ROUND.len()], 0);
            }
            Key::Open(page, field) if me.page == page && me.field == field => {
                me.open(Page::Home, 0);
            }
            Key::Open(page, field) => me.open(page, field),
            Key::Field(i) if i < me.page.fields() => (me.field, me.typed) = (i, 0),
            Key::Field(i) => {
                // From the flight data they open what is asked for most.
                let pages = [Page::Steer, Page::Cruise, Page::Time, Page::Mark, Page::Low];
                me.open(pages[i.min(4)], 0);
            }
            // With no page open it steps through the steerpoints.
            Key::Sequence if me.page == Page::Home => {
                let on = panel.at(Switch::DataControl) == 1;
                nav.step_point(if on { 1 } else { -1 });
            }
            Key::Sequence if panel.at(Switch::DataControl) == 1 => {
                let count = me.page.fields();
                if count > 0 {
                    (me.field, me.typed) = ((me.field + 1) % count, 0);
                }
            }
            Key::Sequence => me.open(Page::Home, 0),
            Key::Emergency => {
                nav.radios.guard = !nav.radios.guard;
                nav.radios.mode_3 = if nav.radios.guard { 7700 } else { 1200 };
                me.open(Page::Radio(0), 0);
            }
            Key::Enter => {
                let done = Self::enter(nav);
                (nav.up_front.typed, nav.up_front.refused) = (0, !done);
            }
        }
    }

    /// Takes over what was typed. False if it makes no sense.
    fn enter(nav: &mut Navigation) -> bool {
        let me = nav.up_front;
        match me.page {
            Page::Mark => return nav.mark().is_some(),
            Page::Fix => return nav.fix(),
            Page::Time => {
                nav.stopwatch.1 = !nav.stopwatch.1;
                return true;
            }
            _ => {}
        }
        if me.typed == 0 {
            return me.page.fields() == 0 || me.page == Page::Steer;
        }
        let n = me.number();
        let within = |lo: i32, hi: i32| (lo..=hi).contains(&n).then_some(n);
        let small = |lo, hi| within(lo, hi).and_then(|n| u16::try_from(n).ok());
        match (me.page, me.field) {
            (Page::Steer, 0) => {
                let number = usize::try_from(n);
                return number.is_ok_and(|i| nav.choose(i));
            }
            (Page::Steer, field) => {
                let Some(p) = nav.edit() else { return false };
                match field {
                    1 | 2 => p.at_m[field - 1] = f64::from(n) * 100.0,
                    3 => p.altitude_m = f64::from(n) / FT_PER_M,
                    _ => {
                        if !(0..=95_959).contains(&n) || n % 100 > 59 {
                            return false;
                        }
                        p.due_s = Some(f64::from(n / 100 * 60 + n % 100));
                    }
                }
            }
            (Page::Beacons, 0) => match small(1, 126) {
                Some(channel) => nav.tacan = Some(channel),
                None => return false,
            },
            (Page::Beacons, 1) => match small(10_810, 11_195) {
                Some(ils) => nav.ils = Some(ils),
                None => return false,
            },
            (Page::Beacons, _) => match within(0, 360) {
                Some(deg) => nav.course_rad = Some(f64::from(deg).to_radians()),
                None => return false,
            },
            (Page::Low, _) => match within(0, 50_000) {
                Some(ft) => nav.low_m = (ft > 0).then(|| f64::from(ft) / FT_PER_M),
                None => return false,
            },
            (Page::Altimeter, _) => match small(940, 1060) {
                Some(hpa) => nav.pressure_hpa = hpa,
                None => return false,
            },
            (Page::Radio(i), _) => match small(1, i32::from(CHANNELS)) {
                Some(channel) => nav.radios.channels[i] = channel as u8,
                None => return false,
            },
            (Page::Identity, field) => {
                let (most, code) = match field {
                    0 => (73, &mut nav.radios.mode_1),
                    _ => (7777, &mut nav.radios.mode_3),
                };
                // Codes have no 8 and no 9.
                let digits = &me.digits[..me.typed];
                if n.abs() > most || digits.iter().any(|d| *d > 7) {
                    return false;
                }
                *code = n.unsigned_abs() as u16;
            }
            _ => return false,
        }
        true
    }
}

fn clock(s: f64) -> String {
    let s = s.max(0.0) as u32;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

impl Navigation {
    /// The lines of the open page. `None` while the flight data is shown.
    /// Fuel and its flow in kg and kg/s are for the forecast.
    pub fn page_lines(&self, fuel_kg: f64, flow_kg_s: f64) -> Option<[String; LINES]> {
        let me = &self.up_front;
        let none = String::new;
        let mark = |field: usize, name: &str, value: String| {
            if me.field != field {
                return format!(" {name} {value}");
            }
            let typed: String = me.digits[..me.typed]
                .iter()
                .map(|d| char::from(b'0' + d))
                .collect();
            let shown = if me.refused {
                "ERROR".to_owned()
            } else if me.typed > 0 {
                typed
            } else {
                value
            };
            format!(">{name} {shown}")
        };
        let point = self.steerpoint();
        let label = point.map_or("NONE", |p| p.label.as_str());
        let speed = self.now.velocity_mps[0].hypot(self.now.velocity_mps[1]);
        let (bearing, distance_m) = self.way().unwrap_or((0.0, 0.0));
        let to_go_s = distance_m / speed.max(1.0);
        let deg = |rad: f64| format!("{:03.0}", rad.to_degrees().rem_euclid(360.0).floor());
        let nm = distance_m / M_PER_NM;
        let answer = |good: &str, bad: &str| {
            if me.refused {
                bad.to_owned()
            } else {
                good.to_owned()
            }
        };
        Some(match me.page {
            Page::Home | Page::Faults | Page::Datalink | Page::Weather => return None,
            Page::Steer => {
                let number = match self.number() {
                    Some(n) => format!("{n}  {label}"),
                    None => format!("AUTO  {label}"),
                };
                let [n, e] = point.map_or([0.0; 2], |p| p.at_m);
                let feet = point.map_or(0.0, |p| p.altitude_m * FT_PER_M);
                let due = point.and_then(|p| p.due_s);
                [
                    mark(0, "STPT", number),
                    mark(1, "N", format!("{:+07.1} KM", n / 1000.0)),
                    mark(2, "E", format!("{:+07.1} KM", e / 1000.0)),
                    mark(3, "ELEV", format!("{feet:.0} FT")),
                    mark(4, "TOS", due.map_or("--:--:--".to_owned(), clock)),
                ]
            }
            Page::Cruise => [
                format!("CRUS  {label}"),
                format!("BRG {}  {nm:5.1} NM", deg(bearing)),
                format!("ETE {}", clock(to_go_s)),
                format!(
                    "FUEL THERE {:5.0} LB",
                    (fuel_kg - flow_kg_s * to_go_s).max(0.0) * 2.204_62
                ),
                match self.heading_set_rad {
                    Some(h) => format!("HDG SEL {}", deg(h)),
                    None => none(),
                },
            ],
            Page::Time => {
                let late = point.and_then(|p| p.due_s).map(|due| {
                    let off = self.now.time_s + to_go_s - due;
                    let word = if off > 0.0 { "LATE" } else { "EARLY" };
                    format!("{word} {}", clock(off.abs()))
                });
                [
                    "TIME".to_owned(),
                    format!("SYSTEM {}", clock(self.now.time_s)),
                    format!("HACK   {}", clock(self.stopwatch.0)),
                    late.unwrap_or_default(),
                    "ENTER: START / STOP".to_owned(),
                ]
            }
            Page::Mark | Page::Fix => {
                let [n, e] = self.believed_m();
                let mark = me.page == Page::Mark;
                [
                    if mark {
                        answer("MARK", "NO MORE ROOM")
                    } else {
                        answer(&format!("FIX  {label}"), "TOO FAR AWAY")
                    },
                    format!("N {:+07.1} KM", n / 1000.0),
                    format!("E {:+07.1} KM", e / 1000.0),
                    if mark {
                        self.points().last().map_or(none(), |p| p.label.clone())
                    } else {
                        format!(
                            "INS {:3.0}%  {}",
                            self.aligned * 100.0,
                            if self.satellites { "GPS" } else { "NO GPS" }
                        )
                    },
                    "ENTER: TAKE OVER".to_owned(),
                ]
            }
            Page::Altimeter => [
                "A-CAL".to_owned(),
                mark(0, "QNH", format!("{} HPA", self.pressure_hpa)),
                format!(
                    "BARO  {:6.0} FT",
                    (self.now.altitude_m + self.altimeter_off_m()) * FT_PER_M
                ),
                format!("RADAR {:6.0} FT", self.now.agl_m * FT_PER_M),
                none(),
            ],
            Page::Low => [
                "ALOW".to_owned(),
                mark(
                    0,
                    "CARA ALOW",
                    self.low_m
                        .map_or("OFF".to_owned(), |m| format!("{:.0} FT", m * FT_PER_M)),
                ),
                format!("RADAR {:6.0} FT", self.now.agl_m * FT_PER_M),
                none(),
                none(),
            ],
            Page::Beacons => {
                let tacan = self.tacan_channel().unwrap_or(0);
                let ils = f64::from(self.ils_frequency().unwrap_or(0)) / 100.0;
                let heard = match self.heard_tacan {
                    Some(t) => format!(
                        " {} {} {:.1} NM",
                        self.ident(Source::Tacan).unwrap_or(""),
                        deg(t.bearing_rad),
                        t.distance_m / M_PER_NM
                    ),
                    None => " NO TACAN".to_owned(),
                };
                let lands = match self.heard_landing {
                    Some(l) => format!(
                        " {} RWY {}",
                        self.ident(Source::Landing).unwrap_or(""),
                        deg(l.course_rad)
                    ),
                    None => " NO ILS".to_owned(),
                };
                let course = self.course_rad.map_or("---".to_owned(), deg);
                [
                    mark(0, "TCN", format!("{tacan} X")),
                    heard,
                    mark(1, "ILS", format!("{ils:.2}")),
                    lands,
                    mark(2, "CRS", course),
                ]
            }
            Page::List => {
                let from = self.number().unwrap_or(1).saturating_sub(2);
                std::array::from_fn(|i| {
                    let n = from + i;
                    self.points().get(n).map_or(none(), |p| {
                        let here = self.number() == Some(n + 1);
                        format!("{}{:2} {}", if here { ">" } else { " " }, n + 1, p.label)
                    })
                })
            }
            Page::Radio(i) => {
                let r = &self.radios;
                [
                    format!("COM {}", i + 1),
                    mark(0, "CHAN", format!("{}", r.channels[i])),
                    r.station(i).to_owned(),
                    if r.codes { "CODES OK" } else { "NO CODES" }.to_owned(),
                    none(),
                ]
            }
            Page::Identity => {
                let r = &self.radios;
                [
                    if r.answers { "IFF ON" } else { "IFF SILENT" }.to_owned(),
                    mark(0, "M1", format!("{:02}", r.mode_1)),
                    mark(1, "M3", format!("{:04}", r.mode_3)),
                    if r.codes { "M4 OK" } else { "M4 NO CODE" }.to_owned(),
                    if r.ident_s > 0.0 { "IDENT" } else { "" }.to_owned(),
                ]
            }
        })
    }
}
