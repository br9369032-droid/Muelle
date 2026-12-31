//! The full-screen launcher: what it lists and where everything goes. Two
//! sections, the pinned apps (the dock's own list, shared with it) and all
//! apps, in the shape of macOS's Launchpad, as a grid or as a list grouped
//! by letter. The user and the power button sit in the footer.

use std::path::{Path, PathBuf};

use crate::search::{Entry, Kind};
use crate::uninstall::Removal;

/// The key under which the large icon of `target` is asked for and kept.
pub fn large(target: &str) -> String {
    format!("{LARGE}{target}")
}

pub const LARGE: &str = "large|";

pub const ICON: f32 = 72.0;
const CELL_WIDTH: f32 = 140.0;
const CELL_HEIGHT: f32 = 122.0;
const MAX_COLUMNS: usize = 8;
const SIDE: f32 = 80.0;
pub const SEARCH_TOP: f32 = 52.0;
pub const SEARCH_WIDTH: f32 = 680.0;
const SEARCH_HEIGHT: f32 = 52.0;
const CONTENT_TOP: f32 = 116.0;
const HEADER: f32 = 30.0;
/// A category, with its name below: Start's four icons to a card.
pub const CARD: f32 = 128.0;
const CARD_HEIGHT: f32 = 156.0;
pub const CARD_PADDING: f32 = 14.0;
pub const PREVIEW: f32 = 44.0;
/// The apps a card opens directly when it holds more than fit.
pub const PREVIEWS: usize = 3;
/// One app in the list view, and the letter heading above a group of them.
pub const LIST_ROW: f32 = 48.0;
pub const LIST_HEADING: f32 = 36.0;
/// Left free at the bottom for the page dots and the dock.
const BOTTOM: f32 = 150.0;
const FOOTER: f32 = 44.0;
/// The most the user's name takes, its picture included.
const USER_WIDTH: f32 = 320.0;
const POPUP_WIDTH: f32 = 300.0;
/// The menus of the footer, whose texts are short.
pub const POWER_WIDTH: f32 = 200.0;
pub const USER_MENU_WIDTH: f32 = 260.0;
const POPUP_ROW: f32 = 36.0;
/// Between two sections of a menu, with a line in its middle.
pub const POPUP_BREAK: f32 = 9.0;
pub const POPUP_PADDING: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Search,
    /// The grid/list switch beside the search field.
    GridView,
    ListView,
    Pinned(usize),
    App(usize),
    /// One of the apps in a category's card: the card's place, then its own.
    Preview(usize, usize),
    /// The rest of a card's apps, which opens the category.
    More(usize),
    /// Anywhere else on a card.
    Card(usize),
    /// Out of a category.
    Back,
    Page(usize),
    User,
    Power,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.left + self.width && y >= self.top && y < self.top + self.height
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heading {
    Pinned,
    AllApps,
    /// A letter group in the list view: `A` to `Z`, or `#`.
    Letter(char),
}

/// How all apps are shown. The pinned apps keep their grid either way, so
/// they can be dragged into order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LaunchView {
    #[default]
    Grid,
    List,
}

/// One page of the launcher.
#[derive(Default)]
pub struct Screen {
    pub cells: Vec<(Slot, Area)>,
    pub headings: Vec<(Heading, Area)>,
    pub pages: usize,
    pub max_scroll: f32,
}

impl Screen {
    pub fn at(&self, x: f32, y: f32) -> Option<Slot> {
        self.cells
            .iter()
            .find(|(_, area)| area.contains(x, y))
            .map(|&(slot, _)| slot)
    }

    pub fn area(&self, slot: Slot) -> Option<Area> {
        self.cells
            .iter()
            .find(|&&(s, _)| s == slot)
            .map(|&(_, area)| area)
    }

    /// Where the arrow keys go from `from`: the nearest thing that can be
    /// opened in the direction `(dx, dy)`.
    pub fn neighbour(&self, from: Option<Slot>, dx: i32, dy: i32) -> Option<Slot> {
        let openable = |slot: &Slot| {
            matches!(
                slot,
                Slot::Pinned(_) | Slot::App(_) | Slot::Preview(..) | Slot::More(_)
            )
        };
        let Some(mut area) = from.and_then(|slot| self.area(slot)) else {
            return self.cells.iter().map(|&(s, _)| s).find(openable);
        };
        let middle = |a: Area| (a.left + a.width / 2.0, a.top + a.height / 2.0);
        if let Some(Slot::Card(group)) = from
            && dx != 0
        {
            // Nothing is level with a card's middle: leave from the end of
            // its first row of icons.
            let row = (self.cells.iter())
                .filter(|(slot, _)| matches!(slot, Slot::Preview(g, _) if *g == group))
                .map(|&(_, icon)| icon);
            let top = row.clone().map(|icon| icon.top).fold(f32::MAX, f32::min);
            area = row
                .filter(|icon| icon.top == top)
                .max_by(|a, b| (a.left * dx as f32).total_cmp(&(b.left * dx as f32)))
                .unwrap_or(area);
        }
        let (x, y) = middle(area);
        self.cells
            .iter()
            .filter(|(slot, _)| openable(slot))
            .filter_map(|&(slot, other)| {
                let (ox, oy) = middle(other);
                let along = (ox - x) * dx as f32 + (oy - y) * dy as f32;
                let across = ((ox - x) * dy as f32).abs() + ((oy - y) * dx as f32).abs();
                // Left and right stay in their row.
                let allowed = along > 1.0 && (dx == 0 || across < 1.0);
                allowed.then_some((slot, along + across / 4.0))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(slot, _)| slot)
            .or(from)
    }
}

/// What goes under "All apps".
#[derive(Clone, Copy)]
pub enum Apps<'a> {
    /// This many, one by one, in the grid.
    List(usize),
    /// A card for each category, which holds this many.
    Cards(&'a [usize]),
    /// The list view: one entry per row, `Some(letter)` for a letter
    /// heading and `None` for the next app, in order.
    Rows(&'a [Option<char>]),
}

/// Lays out page `page` on a screen `width` by `height`. The pinned apps
/// open the first page; all apps follow, in the grid or as lettered rows.
pub fn screen(width: f32, height: f32, pinned: usize, apps: Apps, page: usize) -> Screen {
    let columns = (((width - 2.0 * SIDE) / CELL_WIDTH) as usize).clamp(1, MAX_COLUMNS);
    let grid = columns as f32 * CELL_WIDTH;
    let left = (width - grid) / 2.0;
    let area = |left, top, width, height| Area { left, top, width, height };
    let bottom = height - BOTTOM;
    let heading = |top| area(left + 16.0, top, grid - 32.0, HEADER);

    let mut screen = Screen::default();
    // Same box as Spotlight (680x52). The grid/list switch is its own
    // control beside the box, never inside it, so clicking the field
    // cannot cover or recolour it; listed first for click priority.
    let search_left = (width - SEARCH_WIDTH) / 2.0;
    let switch = (search_left + SEARCH_WIDTH + 16.0).min(width - 140.0);
    screen.cells.push((Slot::GridView, area(switch, SEARCH_TOP + 6.0, 60.0, SEARCH_HEIGHT - 12.0)));
    screen.cells.push((Slot::ListView, area(switch + 62.0, SEARCH_TOP + 6.0, 60.0, SEARCH_HEIGHT - 12.0)));
    screen.cells.push((
        Slot::Search,
        area(search_left, SEARCH_TOP, SEARCH_WIDTH, SEARCH_HEIGHT),
    ));

    let rows = if height < 860.0 { 1 } else { 2 };
    let pinned = pinned.min(rows * columns);
    let pinned_height = pinned.div_ceil(columns) as f32 * CELL_HEIGHT;
    let after_pinned = if pinned > 0 {
        CONTENT_TOP + HEADER + pinned_height
    } else {
        CONTENT_TOP
    };
    let cell = |index: usize, top: f32, height: f32| {
        area(
            left + (index % columns) as f32 * CELL_WIDTH,
            top + (index / columns) as f32 * height,
            CELL_WIDTH,
            height,
        )
    };
    let show_pinned = |screen: &mut Screen| {
        if pinned > 0 {
            screen.headings.push((Heading::Pinned, heading(CONTENT_TOP)));
            screen.cells.extend(
                (0..pinned).map(|i| (Slot::Pinned(i), cell(i, CONTENT_TOP + HEADER, CELL_HEIGHT))),
            );
        }
    };

    match apps {
        Apps::Rows(list) => {
            let mut pages: Vec<(usize, usize)> = Vec::new();
            let mut start = 0;
            let mut top = after_pinned;
            while start < list.len() {
                let (mut y, mut end) = (top, start);
                while end < list.len() {
                    let row = if list[end].is_some() { LIST_HEADING } else { LIST_ROW };
                    if y + row > bottom && end > start {
                        break;
                    }
                    y += row;
                    end += 1;
                }
                if end < list.len() && end - 1 > start && list[end - 1].is_some() {
                    end -= 1;
                }
                pages.push((start, end));
                start = end;
                top = CONTENT_TOP;
            }
            if pages.is_empty() {
                pages.push((0, 0));
            }
            screen.pages = pages.len();
            let page = page.min(screen.pages - 1);
            if page == 0 {
                show_pinned(&mut screen);
            }
            let (start, end) = pages[page];
            let mut y = if page == 0 { after_pinned } else { CONTENT_TOP };
            let mut app = list[..start].iter().filter(|row| row.is_none()).count();
            for row in &list[start..end] {
                match row {
                    Some(letter) => {
                        screen.headings.push((
                            Heading::Letter(*letter),
                            area(left + 16.0, y, grid - 32.0, LIST_HEADING),
                        ));
                        y += LIST_HEADING;
                    }
                    None => {
                        screen.cells.push((Slot::App(app), area(left, y, grid, LIST_ROW)));
                        app += 1;
                        y += LIST_ROW;
                    }
                }
            }
        }
        Apps::List(_) | Apps::Cards(_) => {
            let (count, row) = match apps {
                Apps::List(count) => (count, CELL_HEIGHT),
                Apps::Cards(sizes) => (sizes.len(), CARD_HEIGHT),
                Apps::Rows(_) => unreachable!(),
            };
            let first_top = after_pinned + HEADER;
            let fitting = |top: f32| (((bottom - top) / row).max(0.0) as usize) * columns;
            let first = fitting(first_top);
            let later = fitting(CONTENT_TOP + HEADER).max(columns);
            screen.pages = 1 + count.saturating_sub(first).div_ceil(later);
            let page = page.min(screen.pages - 1);
            let mut y = CONTENT_TOP;
            if page == 0 {
                show_pinned(&mut screen);
                y = after_pinned;
            }
            let (start, room) = match page {
                0 => (0, first),
                _ => (first + (page - 1) * later, later),
            };
            let shown = count.saturating_sub(start).min(room);
            if shown > 0 || page > 0 {
                screen.headings.push((Heading::AllApps, heading(y)));
            }
            y += HEADER;
            for i in 0..shown {
                let place = cell(i, y, row);
                match apps {
                    Apps::List(_) => screen.cells.push((Slot::App(start + i), place)),
                    Apps::Cards(sizes) => card(&mut screen, start + i, sizes[start + i], place),
                    Apps::Rows(_) => unreachable!(),
                }
            }
        }
    }

    let dot = 22.0;
    let dots = if screen.pages > 1 { screen.pages } else { 0 };
    let from = (width - dots as f32 * dot) / 2.0;
    screen.cells.extend((0..dots).map(|i| {
        let place = area(from + i as f32 * dot, bottom + 10.0, dot, dot);
        (Slot::Page(i), place)
    }));
    let footer = bottom + 10.0 + (dot - FOOTER) / 2.0;
    let user = (from - 32.0 - 16.0).clamp(FOOTER, USER_WIDTH);
    screen.cells.push((Slot::User, area(32.0, footer, user, FOOTER)));
    screen.cells.push((Slot::Power, area(width - 32.0 - FOOTER, footer, FOOTER, FOOTER)));
    screen
}


/// The list view as one vertically scrolling page: no pinned section, no
/// page dots, letter groups over the whole height. `scroll` is clamped.
pub fn screen_list(width: f32, height: f32, rows: &[Option<char>], scroll: f32) -> Screen {
    let mut screen = screen(width, height, 0, Apps::Rows(&[]), 0);
    screen.cells.retain(|(slot, _)| !matches!(slot, Slot::Page(_)));
    screen.headings.clear();
    screen.pages = 1;
    let columns = (((width - 2.0 * SIDE) / CELL_WIDTH) as usize).clamp(1, MAX_COLUMNS);
    let grid = columns as f32 * CELL_WIDTH;
    let left = (width - grid) / 2.0;
    let bottom = height - BOTTOM;
    let total: f32 = rows.iter().map(|r| if r.is_some() { LIST_HEADING } else { LIST_ROW }).sum();
    let max_scroll = (CONTENT_TOP + total - bottom).max(0.0);
    screen.max_scroll = max_scroll;
    let scroll = scroll.clamp(0.0, max_scroll);
    let mut y = CONTENT_TOP - scroll;
    let mut app = 0usize;
    for row in rows {
        let h = if row.is_some() { LIST_HEADING } else { LIST_ROW };
        if y + h > CONTENT_TOP && y < bottom {
            match row {
                Some(letter) => screen.headings.push((
                    Heading::Letter(*letter),
                    Area { left: left + 16.0, top: y, width: grid - 32.0, height: LIST_HEADING },
                )),
                None => screen.cells.push((
                    Slot::App(app),
                    Area { left, top: y, width: grid, height: LIST_ROW },
                )),
            }
        }
        if row.is_none() { app += 1; }
        y += h;
    }
    screen
}

/// Where the edit mode's badge sits on an app: the remove badge on a
/// pinned app, the pin badge on one of all apps. At the icon's top right
/// in the grid, at the row's right in the list.
pub fn badge_center(slot: Slot, area: Area, view: LaunchView) -> Option<(f32, f32)> {
    match (slot, view) {
        (Slot::Pinned(_), _) | (Slot::App(_), LaunchView::Grid) => {
            Some((area.left + area.width / 2.0 + ICON / 2.0, area.top + 10.0))
        }
        (Slot::App(_), LaunchView::List) => {
            Some((area.left + area.width - 28.0, area.top + area.height / 2.0))
        }
        _ => None,
    }
}

/// The parts of a category's card, those in front first.
fn card(screen: &mut Screen, index: usize, apps: usize, place: Area) {
    let left = place.left + (place.width - CARD) / 2.0;
    let step = PREVIEW + CARD - 2.0 * (CARD_PADDING + PREVIEW);
    let part = |i: usize| Area {
        left: left + CARD_PADDING + (i % 2) as f32 * step,
        top: place.top + CARD_PADDING + (i / 2) as f32 * step,
        width: PREVIEW,
        height: PREVIEW,
    };
    let more = apps > PREVIEWS + 1;
    let shown = if more { PREVIEWS } else { apps };
    screen
        .cells
        .extend((0..shown).map(|i| (Slot::Preview(index, i), part(i))));
    if more {
        screen.cells.push((Slot::More(index), part(PREVIEWS)));
    }
    let whole = Area {
        left,
        width: CARD,
        ..place
    };
    screen.cells.push((Slot::Card(index), whole));
}

/// A small menu: the power choices, or what can be done with an item.
#[derive(Clone, Debug, PartialEq)]
pub struct Popup {
    pub items: Vec<Choice>,
    /// Where it was asked for; the menu opens above or below, inside the
    /// screen.
    pub at: (f32, f32),
    pub width: f32,
    pub hovered: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Lock,
    Sleep,
    Hibernate,
    SignOut,
    Restart,
    ShutDown,
    /// A pinned app, to this place among the pinned ones.
    Move(String, Shift),
    /// Pin to the dock, which is also the launcher's pinned list: the two
    /// share one list. Holds the app's target.
    Pin(String),
    Unpin(String),
    Open(String),
    /// Holds the program's own path.
    RunAsAdmin(String),
    /// Holds the path to show in its folder.
    Reveal(String),
    CopyPath(String),
    Uninstall(Removal),
    Hide(String),
    Unhide(String),
    /// Whether hidden apps are listed for the time being.
    ShowHidden(bool),
    AccountSettings,
}

/// Where a pinned app goes, with its new place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shift {
    First,
    Left(usize),
    Right(usize),
}

impl Shift {
    /// Those possible for the app at `place` of `count`, as Start offers them.
    pub fn from(place: usize, count: usize) -> Vec<Self> {
        let mut shifts = Vec::new();
        if place > 0 {
            shifts.extend([Self::First, Self::Left(place - 1)]);
        }
        if place + 1 < count {
            shifts.push(Self::Right(place + 1));
        }
        shifts
    }

    pub fn place(self) -> usize {
        match self {
            Self::First => 0,
            Self::Left(place) | Self::Right(place) => place,
        }
    }
}

/// Whether `path` is something Windows can run with more rights.
pub fn is_runnable(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            ["exe", "bat", "cmd", "msi", "lnk", "msc", "cpl"]
                .iter()
                .any(|known| e.eq_ignore_ascii_case(known))
        })
}

impl Choice {
    /// The part of the menu it goes in, in the order of Start's own menu:
    /// its place there, the file behind it, and the app itself.
    fn section(&self) -> u8 {
        match self {
            Self::Move(..) | Self::Pin(_) | Self::Unpin(_) => 1,
            Self::Open(_) | Self::RunAsAdmin(_) | Self::Reveal(_) | Self::CopyPath(_) => 2,
            Self::Hide(_)
            | Self::Unhide(_)
            | Self::Uninstall(_) => 3,
            _ => 0,
        }
    }

    /// Whether unsaved work could be lost, so it takes a second click.
    pub fn confirms(&self) -> bool {
        matches!(
            self,
            Self::SignOut
                | Self::Restart
                | Self::ShutDown
                | Self::Uninstall(Removal::Package { .. } | Removal::Program { .. })
        )
    }
}

/// The height of `items`, one below the other, with a break between sections.
fn stacked(items: &[Choice]) -> f32 {
    let breaks = items
        .windows(2)
        .filter(|pair| pair[0].section() != pair[1].section())
        .count();
    items.len() as f32 * POPUP_ROW + breaks as f32 * POPUP_BREAK
}

fn popup_height(items: &[Choice]) -> f32 {
    stacked(items) + 2.0 * POPUP_PADDING
}

impl Popup {
    /// The options of an item, where they were asked for.
    pub fn new(items: Vec<Choice>, at: (f32, f32)) -> Self {
        Self {
            items,
            at,
            width: POPUP_WIDTH,
            hovered: None,
        }
    }

    /// A menu that stands on `button`, level with the side of the screen the
    /// button is at.
    pub fn above(items: Vec<Choice>, button: Area, width: f32, on_right: bool) -> Self {
        let left = if on_right {
            button.left + button.width - width
        } else {
            button.left
        };
        let top = button.top - 8.0 - popup_height(&items);
        Self {
            items,
            at: (left, top),
            width,
            hovered: None,
        }
    }

    /// How tall the menu is, breaks and padding included.
    pub fn height(&self) -> f32 {
        popup_height(&self.items)
    }

    pub fn area(&self, width: f32, height: f32) -> Area {
        let tall = popup_height(&self.items);
        let (x, y) = self.at;
        // Not under the dock, which stays in front.
        let top = if y + tall > height - BOTTOM {
            y - tall
        } else {
            y
        };
        Area {
            left: x.min(width - self.width - 24.0).max(8.0),
            top: top.max(8.0),
            width: self.width,
            height: tall,
        }
    }

    pub fn row(&self, index: usize, width: f32, height: f32) -> Area {
        let area = self.area(width, height);
        Area {
            left: area.left + POPUP_PADDING,
            top: area.top + POPUP_PADDING + stacked(&self.items[..=index]) - POPUP_ROW,
            width: area.width - 2.0 * POPUP_PADDING,
            height: POPUP_ROW,
        }
    }

    /// Whether a line sets the item apart from the one above.
    pub fn starts_section(&self, index: usize) -> bool {
        index > 0 && self.items[index].section() != self.items[index - 1].section()
    }

    pub fn item_at(&self, x: f32, y: f32, width: f32, height: f32) -> Option<usize> {
        (0..self.items.len()).find(|&i| self.row(i, width, height).contains(x, y))
    }
}

/// Every app, by letter group then name, without the uninstallers that
/// clutter the list.
pub fn all_apps<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Vec<Entry> {
    let mut apps: Vec<Entry> = entries
        .into_iter()
        .filter(|e| e.kind == Kind::App && !e.name.to_lowercase().contains("uninstall"))
        .cloned()
        .collect();
    apps.sort_by_key(|e| (letter_rank(letter_of(&e.name)), e.name.to_lowercase()));
    apps.dedup_by(|a, b| a.target.eq_ignore_ascii_case(&b.target));
    apps
}

/// The letter an app is grouped under in the list view: its first letter,
/// a Chinese name by the pinyin initial of its first character, anything
/// else under `#`.
pub fn letter_of(name: &str) -> char {
    let Some(first) = name.trim_start().chars().next() else {
        return '#';
    };
    if first.is_ascii_alphabetic() {
        return first.to_ascii_uppercase();
    }
    let plain = match first {
        'À'..='Å' | 'à'..='å' | 'Ā' | 'ā' => 'A',
        'Ç' | 'ç' | 'Ć' | 'ć' => 'C',
        'È'..='Ë' | 'è'..='ë' | 'Ē' | 'ē' => 'E',
        'Ì'..='Ï' | 'ì'..='ï' => 'I',
        'Ñ' | 'ñ' => 'N',
        'Ò'..='Ö' | 'ò'..='ö' | 'Ø' | 'ø' => 'O',
        'Ù'..='Ü' | 'ù'..='ü' => 'U',
        'Ý' | 'ý' | 'ÿ' => 'Y',
        _ => '#',
    };
    if plain != '#' {
        return plain;
    }
    for (letter, chars) in PINYIN_INITIALS.iter().chain(SUPPLEMENT) {
        if chars.contains(first) {
            return *letter;
        }
    }
    '#'
}

fn letter_rank(letter: char) -> u32 {
    if letter == '#' { 26 } else { letter as u32 - 'A' as u32 }
}

/// The rows of the list view for `apps`, already in [`all_apps`] order: a
/// letter heading where the group changes, then one row per app.
pub fn letter_rows(apps: &[Entry]) -> Vec<Option<char>> {
    let mut rows = Vec::with_capacity(apps.len() + 27);
    let mut group = None;
    for app in apps {
        let letter = letter_of(&app.name);
        if group != Some(letter) {
            rows.push(Some(letter));
            group = Some(letter);
        }
        rows.push(None);
    }
    rows
}

/// Chinese characters by pinyin initial: the 3,755 level-1 characters of
/// GB2312, which that encoding already sorts by pronunciation, grouped by
/// their initial. No pinyin library is carried for this one lookup.
const PINYIN_INITIALS: &[(char, &str)] = &[
    ('A', "啊阿埃挨哎唉哀皑癌蔼矮艾碍爱隘鞍氨安俺按暗岸胺案肮昂盎凹敖熬翱袄傲奥懊澳"),
    ('B', "芭捌扒叭吧笆八疤巴拔跋靶把耙坝霸罢爸白柏百摆佰败拜稗斑班搬扳般颁板版扮拌伴瓣半办绊邦帮梆榜膀绑棒磅蚌镑傍谤苞胞包褒剥薄雹保堡饱宝抱报暴豹鲍爆杯碑悲卑北辈背贝钡倍狈备惫焙被奔苯本笨崩绷甭泵蹦迸逼鼻比鄙笔彼碧蓖蔽毕毙毖币庇痹闭敝弊必辟壁臂避陛鞭边编贬扁便变卞辨辩辫遍标彪膘表鳖憋别瘪彬斌濒滨宾摈兵冰柄丙秉饼炳病并玻菠播拨钵波博勃搏铂箔伯帛舶脖膊渤泊驳捕卜哺补埠不布步簿部怖"),
    ('C', "擦猜裁材才财睬踩采彩菜蔡餐参蚕残惭惨灿苍舱仓沧藏操糙槽曹草厕策侧册测层蹭插叉茬茶查碴搽察岔差诧拆柴豺搀掺蝉馋谗缠铲产阐颤昌猖场尝常长偿肠厂敞畅唱倡超抄钞朝嘲潮巢吵炒车扯撤掣彻澈郴臣辰尘晨忱沉陈趁衬撑称城橙成呈乘程惩澄诚承逞骋秤吃痴持匙池迟弛驰耻齿侈尺赤翅斥炽充冲虫崇宠抽酬畴踌稠愁筹仇绸瞅丑臭初出橱厨躇锄雏滁除楚础储矗搐触处揣川穿椽传船喘串疮窗幢床闯创吹炊捶锤垂春椿醇唇淳纯蠢戳绰疵茨磁雌辞慈瓷词此刺赐次聪葱囱匆从丛凑粗醋簇促蹿篡窜摧崔催脆瘁粹淬翠村存寸磋撮搓措挫错"),
    ('D', "搭达答瘩打大呆歹傣戴带殆代贷袋待逮怠耽担丹单郸掸胆旦氮但惮淡诞弹蛋当挡党荡档刀捣蹈倒岛祷导到稻悼道盗德得的蹬灯登等瞪凳邓堤低滴迪敌笛狄涤翟嫡抵底地蒂第帝弟递缔颠掂滇碘点典靛垫电佃甸店惦奠淀殿碉叼雕凋刁掉吊钓调跌爹碟蝶迭谍叠丁盯叮钉顶鼎锭定订丢东冬董懂动栋侗恫冻洞兜抖斗陡豆逗痘都督毒犊独读堵睹赌杜镀肚度渡妒端短锻段断缎堆兑队对墩吨蹲敦顿囤钝盾遁掇哆多夺垛躲朵跺舵剁惰堕"),
    ('E', "蛾峨鹅俄额讹娥恶厄扼遏鄂饿恩而儿耳尔饵洱二贰"),
    ('F', "发罚筏伐乏阀法珐藩帆番翻樊矾钒繁凡烦反返范贩犯饭泛坊芳方肪房防妨仿访纺放菲非啡飞肥匪诽吠肺废沸费芬酚吩氛分纷坟焚汾粉奋份忿愤粪丰封枫蜂峰锋风疯烽逢冯缝讽奉凤佛否夫敷肤孵扶拂辐幅氟符伏俘服浮涪福袱弗甫抚辅俯釜斧脯腑府腐赴副覆赋复傅付阜父腹负富讣附妇缚咐"),
    ('G', "噶嘎该改概钙盖溉干甘杆柑竿肝赶感秆敢赣冈刚钢缸肛纲岗港杠篙皋高膏羔糕搞镐稿告哥歌搁戈鸽胳疙割革葛格蛤阁隔铬个各给根跟耕更庚羹埂耿梗工攻功恭龚供躬公宫弓巩汞拱贡共钩勾沟苟狗垢构购够辜菇咕箍估沽孤姑鼓古蛊骨谷股故顾固雇刮瓜剐寡挂褂乖拐怪棺关官冠观管馆罐惯灌贯光广逛瑰规圭硅归龟闺轨鬼诡癸桂柜跪贵刽辊滚棍锅郭国果裹过"),
    ('H', "哈骸孩海氦亥害骇酣憨邯韩含涵寒函喊罕翰撼捍旱憾悍焊汗汉夯杭航壕嚎豪毫郝好耗号浩呵喝荷菏核禾和何合盒貉阂河涸赫褐鹤贺嘿黑痕很狠恨哼亨横衡恒轰哄烘虹鸿洪宏弘红喉侯猴吼厚候后呼乎忽瑚壶葫胡蝴狐糊湖弧虎唬护互沪户花哗华猾滑画划化话槐徊怀淮坏欢环桓还缓换患唤痪豢焕涣宦幻荒慌黄磺蝗簧皇凰惶煌晃幌恍谎灰挥辉徽恢蛔回毁悔慧卉惠晦贿秽会烩汇讳诲绘荤昏婚魂浑混豁活伙火获或惑霍货祸"),
    ('J', "击圾基机畸稽积箕肌饥迹激讥鸡姬绩缉吉极棘辑籍集及急疾汲即嫉级挤几脊己蓟技冀季伎祭剂悸济寄寂计记既忌际妓继纪嘉枷夹佳家加荚颊贾甲钾假稼价架驾嫁歼监坚尖笺间煎兼肩艰奸缄茧检柬碱硷拣捡简俭剪减荐槛鉴践贱见键箭件健舰剑饯渐溅涧建僵姜将浆江疆蒋桨奖讲匠酱降蕉椒礁焦胶交郊浇骄娇嚼搅铰矫侥脚狡角饺缴绞剿教酵轿较叫窖揭接皆秸街阶截劫节桔杰捷睫竭洁结解姐戒藉芥界借介疥诫届巾筋斤金今津襟紧锦仅谨进靳晋禁近烬浸尽劲荆兢茎睛晶鲸京惊精粳经井警景颈静境敬镜径痉靖竟竞净炯窘揪究纠玖韭久灸九酒厩救旧臼舅咎就疚鞠拘狙疽居驹菊局咀矩举沮聚拒据巨具距踞锯俱句惧炬剧捐鹃娟倦眷卷绢撅攫抉掘倔爵觉决诀绝均菌钧军君峻俊竣浚郡骏"),
    ('K', "喀咖卡咯开揩楷凯慨刊堪勘坎砍看康慷糠扛抗亢炕考拷烤靠坷苛柯棵磕颗科壳咳可渴克刻客课肯啃垦恳坑吭空恐孔控抠口扣寇枯哭窟苦酷库裤夸垮挎跨胯块筷侩快宽款匡筐狂框矿眶旷况亏盔岿窥葵奎魁傀馈愧溃坤昆捆困括扩廓阔"),
    ('L', "垃拉喇蜡腊辣啦莱来赖蓝婪栏拦篮阑兰澜谰揽览懒缆烂滥琅榔狼廊郎朗浪捞劳牢老佬姥酪烙涝勒乐雷镭蕾磊累儡垒擂肋类泪棱楞冷厘梨犁黎篱狸离漓理李里鲤礼莉荔吏栗丽厉励砾历利傈例俐痢立粒沥隶力璃哩俩联莲连镰廉怜涟帘敛脸链恋炼练粮凉梁粱良两辆量晾亮谅撩聊僚疗燎寥辽潦了撂镣廖料列裂烈劣猎琳林磷霖临邻鳞淋凛赁吝拎玲菱零龄铃伶羚凌灵陵岭领另令溜琉榴硫馏留刘瘤流柳六龙聋咙笼窿隆垄拢陇楼娄搂篓漏陋芦卢颅庐炉掳卤虏鲁麓碌露路赂鹿潞禄录陆戮驴吕铝侣旅履屡缕虑氯律率滤绿峦挛孪滦卵乱掠略抡轮伦仑沦纶论萝螺罗逻锣箩骡裸落洛骆络"),
    ('M', "妈麻玛码蚂马骂嘛吗埋买麦卖迈脉瞒馒蛮满蔓曼慢漫谩芒茫盲氓忙莽猫茅锚毛矛铆卯茂冒帽貌贸么玫枚梅酶霉煤没眉媒镁每美昧寐妹媚门闷们萌蒙檬盟锰猛梦孟眯醚靡糜迷谜弥米秘觅泌蜜密幂棉眠绵冕免勉娩缅面苗描瞄藐秒渺庙妙蔑灭民抿皿敏悯闽明螟鸣铭名命谬摸摹蘑模膜磨摩魔抹末莫墨默沫漠寞陌谋牟某拇牡亩姆母墓暮幕募慕木目睦牧穆"),
    ('N', "拿哪呐钠那娜纳氖乃奶耐奈南男难囊挠脑恼闹淖呢馁内嫩能妮霓倪泥尼拟你匿腻逆溺蔫拈年碾撵捻念娘酿鸟尿捏聂孽啮镊镍涅您柠狞凝宁拧泞牛扭钮纽脓浓农弄奴努怒女暖虐疟挪懦糯诺"),
    ('O', "哦欧鸥殴藕呕偶沤"),
    ('P', "啪趴爬帕怕琶拍排牌徘湃派攀潘盘磐盼畔判叛乓庞旁耪胖抛咆刨炮袍跑泡呸胚培裴赔陪配佩沛喷盆砰抨烹澎彭蓬棚硼篷膨朋鹏捧碰坯砒霹批披劈琵毗啤脾疲皮匹痞僻屁譬篇偏片骗飘漂瓢票撇瞥拼频贫品聘乒坪苹萍平凭瓶评屏坡泼颇婆破魄迫粕剖扑铺仆莆葡菩蒲埔朴圃普浦谱曝瀑"),
    ('Q', "期欺栖戚妻七凄漆柒沏其棋奇歧畦崎脐齐旗祈祁骑起岂乞企启契砌器气迄弃汽泣讫掐恰洽牵扦钎铅千迁签仟谦乾黔钱钳前潜遣浅谴堑嵌欠歉枪呛腔羌墙蔷强抢橇锹敲悄桥瞧乔侨巧鞘撬翘峭俏窍切茄且怯窃钦侵亲秦琴勤芹擒禽寝沁青轻氢倾卿清擎晴氰情顷请庆琼穷秋丘邱球求囚酋泅趋区蛆曲躯屈驱渠取娶龋趣去圈颧权醛泉全痊拳犬券劝缺炔瘸却鹊榷确雀裙群"),
    ('R', "然燃冉染瓤壤攘嚷让饶扰绕惹热壬仁人忍韧任认刃妊纫扔仍日戎茸蓉荣融熔溶容绒冗揉柔肉茹蠕儒孺如辱乳汝入褥软阮蕊瑞锐闰润若弱"),
    ('S', "撒洒萨腮鳃塞赛三叁伞散桑嗓丧搔骚扫嫂瑟色涩森僧莎砂杀刹沙纱傻啥煞筛晒珊苫杉山删煽衫闪陕擅赡膳善汕扇缮墒伤商赏晌上尚裳梢捎稍烧芍勺韶少哨邵绍奢赊蛇舌舍赦摄射慑涉社设砷申呻伸身深娠绅神沈审婶甚肾慎渗声生甥牲升绳省盛剩胜圣师失狮施湿诗尸虱十石拾时什食蚀实识史矢使屎驶始式示士世柿事拭誓逝势是嗜噬适仕侍释饰氏市恃室视试收手首守寿授售受瘦兽蔬枢梳殊抒输叔舒淑疏书赎孰熟薯暑曙署蜀黍鼠属术述树束戍竖墅庶数漱恕刷耍摔衰甩帅栓拴霜双爽谁水睡税吮瞬顺舜说硕朔烁斯撕嘶思私司丝死肆寺嗣四伺似饲巳松耸怂颂送宋讼诵搜艘擞嗽苏酥俗素速粟僳塑溯宿诉肃酸蒜算虽隋随绥髓碎岁穗遂隧祟孙损笋蓑梭唆缩琐索锁所"),
    ('T', "塌他它她塔獭挞蹋踏胎苔抬台泰酞太态汰坍摊贪瘫滩坛檀痰潭谭谈坦毯袒碳探叹炭汤塘搪堂棠膛唐糖倘躺淌趟烫掏涛滔绦萄桃逃淘陶讨套特藤腾疼誊梯剔踢锑提题蹄啼体替嚏惕涕剃屉天添填田甜恬舔腆挑条迢眺跳贴铁帖厅听烃汀廷停亭庭挺艇通桐酮瞳同铜彤童桶捅筒统痛偷投头透凸秃突图徒途涂屠土吐兔湍团推颓腿蜕褪退吞屯臀拖托脱鸵陀驮驼椭妥拓唾"),
    ('W', "挖哇蛙洼娃瓦袜歪外豌弯湾玩顽丸烷完碗挽晚皖惋宛婉万腕汪王亡枉网往旺望忘妄威巍微危韦违桅围唯惟为潍维苇萎委伟伪尾纬未蔚味畏胃喂魏位渭谓尉慰卫瘟温蚊文闻纹吻稳紊问嗡翁瓮挝蜗涡窝我斡卧握沃巫呜钨乌污诬屋无芜梧吾吴毋武五捂午舞伍侮坞戊雾晤物勿务悟误"),
    ('X', "昔熙析西硒矽晰嘻吸锡牺稀息希悉膝夕惜熄烯溪汐犀檄袭席习媳喜铣洗系隙戏细瞎虾匣霞辖暇峡侠狭下厦夏吓掀锨先仙鲜纤咸贤衔舷闲涎弦嫌显险现献县腺馅羡宪陷限线相厢镶香箱襄湘乡翔祥详想响享项巷橡像向象萧硝霄削哮嚣销消宵淆晓小孝校肖啸笑效楔些歇蝎鞋协挟携邪斜胁谐写械卸蟹懈泄泻谢屑薪芯锌欣辛新忻心信衅星腥猩惺兴刑型形邢行醒幸杏性姓兄凶胸匈汹雄熊休修羞朽嗅锈秀袖绣墟戌需虚嘘须徐许蓄酗叙旭序畜恤絮婿绪续轩喧宣悬旋玄选癣眩绚靴薛学穴雪血勋熏循旬询寻驯巡殉汛训讯逊迅"),
    ('Y', "压押鸦鸭呀丫芽牙蚜崖衙涯雅哑亚讶焉咽阉烟淹盐严研蜒岩延言颜阎炎沿奄掩眼衍演艳堰燕厌砚雁唁彦焰宴谚验殃央鸯秧杨扬佯疡羊洋阳氧仰痒养样漾邀腰妖瑶摇尧遥窑谣姚咬舀药要耀椰噎耶爷野冶也页掖业叶曳腋夜液一壹医揖铱依伊衣颐夷遗移仪胰疑沂宜姨彝椅蚁倚已乙矣以艺抑易邑屹亿役臆逸肄疫亦裔意毅忆义益溢诣议谊译异翼翌绎茵荫因殷音阴姻吟银淫寅饮尹引隐印英樱婴鹰应缨莹萤营荧蝇迎赢盈影颖硬映哟拥佣臃痈庸雍踊蛹咏泳涌永恿勇用幽优悠忧尤由邮铀犹油游酉有友右佑釉诱又幼迂淤于盂榆虞愚舆余俞逾鱼愉渝渔隅予娱雨与屿禹宇语羽玉域芋郁吁遇喻峪御愈欲狱育誉浴寓裕预豫驭鸳渊冤元垣袁原援辕园员圆猿源缘远苑愿怨院曰约越跃钥岳粤月悦阅耘云郧匀陨允运蕴酝晕韵孕"),
    ('Z', "匝砸杂栽哉灾宰载再在咱攒暂赞赃脏葬遭糟凿藻枣早澡蚤躁噪造皂灶燥责择则泽贼怎增憎曾赠扎喳渣札轧铡闸眨栅榨咋乍炸诈摘斋宅窄债寨瞻毡詹粘沾盏斩辗崭展蘸栈占战站湛绽樟章彰漳张掌涨杖丈帐账仗胀瘴障招昭找沼赵照罩兆肇召遮折哲蛰辙者锗蔗这浙珍斟真甄砧臻贞针侦枕疹诊震振镇阵蒸挣睁征狰争怔整拯正政帧症郑证芝枝支吱蜘知肢脂汁之织职直植殖执值侄址指止趾只旨纸志挚掷至致置帜峙制智秩稚质炙痔滞治窒中盅忠钟衷终种肿重仲众舟周州洲诌粥轴肘帚咒皱宙昼骤珠株蛛朱猪诸诛逐竹烛煮拄瞩嘱主著柱助蛀贮铸筑住注祝驻抓爪拽专砖转撰赚篆桩庄装妆撞壮状椎锥追赘坠缀谆准捉拙卓桌琢茁酌啄着灼浊兹咨资姿滋淄孜紫仔籽滓子自渍字鬃棕踪宗综总纵邹走奏揍租足卒族祖诅阻组钻纂嘴醉最罪尊遵昨左佐柞做作坐座"),
];

/// Common characters outside that set (level-2 and traditional forms app
/// names use), by the same initial.
const SUPPLEMENT: &[(char, &str)] = &[
    ('A', "愛"),
    ('B', "哔畢筆邊編標變別濱賓"),
    ('C', "冊測層產長場車陳稱程遲衝傳創詞從"),
    ('D', "達帶單當黨導燈點電調訂動鬥讀獨對隊頓"),
    ('F', "發範飛費風鳳婦複"),
    ('G', "該幹個給宮購構關觀廣規國過"),
    ('H', "韓漢號紅後護華畫話歡環換黃會匯"),
    ('J', "機積級極際記濟繼夾價間簡見將講獎膠腳節潔結進緊經驚競靜鏡舊據劇決絕軍"),
    ('K', "開凱庫塊寬況"),
    ('L', "來蘭藍覽勞樂類歷聯連臉練兩輛療遼靈領劉龍樓錄陸慮綠倫論羅絡"),
    ('M', "買賣麥滿門夢彌祕面滅鳴銘模"),
    ('N', "難腦內鳥農"),
    ('P', "盤賠噴憑評蘋"),
    ('Q', "啟氣遷簽錢強牆橋親輕慶窮區趨權勸卻確"),
    ('R', "熱認榮軟銳"),
    ('S', "傘掃殺曬閃傷商賞設攝審聲勝聖師時識實視試書屬術數雙順說碩絲飼鬆誦蘇訴隨歲孫損縮"),
    ('T', "臺態談湯唐騰體條貼鐵廳聽銅統頭圖團推脫"),
    ('W', "萬灣網維圍違偉衛溫聞問無吳務霧"),
    ('X', "習戲細蝦鮮鹹顯險獻縣鄉詳響項寫謝興雄繡續選學尋訊訓"),
    ('Y', "壓亞煙嚴顏鹽陽楊養樣藥爺業葉頁醫儀遺譯藝憶陰銀隱應營影優郵遊猶餘娛漁語與預園員圓遠約悅雲運"),
    ('Z', "雜災載暫贊臟責澤賊贈紮債戰張帳賬趙這偵真針診鎮爭徵鄭證織執職紙製質終鐘種眾豬諸燭貯鑄專轉裝壯狀準資綜總縱組"),
];

/// The apps left out of the launcher, kept as one target per line.
pub struct Hidden {
    path: PathBuf,
    targets: Vec<String>,
}

impl Hidden {
    pub fn load(path: PathBuf) -> Self {
        let targets = std::fs::read_to_string(&path)
            .map(|text| text.lines().map(str::to_string).collect())
            .unwrap_or_default();
        Self { path, targets }
    }

    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    pub fn contains(&self, target: &str) -> bool {
        self.targets.iter().any(|t| t.eq_ignore_ascii_case(target))
    }

    pub fn set(&mut self, target: &str, hidden: bool) {
        self.targets.retain(|t| !t.eq_ignore_ascii_case(target));
        if hidden {
            self.targets.push(target.to_string());
        }
        // Losing this only brings the app back.
        let _ = std::fs::write(&self.path, self.targets.join("\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_pins_take_two_rows_and_the_footer_stays_above_the_dock() {
        let overlap = |a: &Area, b: &Area| {
            a.left < b.left + b.width
                && b.left < a.left + a.width
                && a.top < b.top + b.height
                && b.top < a.top + a.height
        };
        for (width, height) in [(1920.0, 1080.0), (1280.0, 720.0), (800.0, 600.0)] {
            let laid = screen(width, height, 12, Apps::List(137), 0);
            let pins: Vec<&Area> = laid
                .cells
                .iter()
                .filter(|(slot, _)| matches!(slot, Slot::Pinned(_)))
                .map(|(_, area)| area)
                .collect();
            if height >= 860.0 {
                assert_eq!(pins.len(), 12);
                assert!(pins[11].top > pins[0].top, "a second row");
            } else {
                assert!(pins.iter().all(|pin| pin.top == pins[0].top), "one row");
            }
            let place = |wanted: Slot| {
                laid.cells
                    .iter()
                    .find(|(slot, _)| *slot == wanted)
                    .map(|(_, area)| *area)
            };
            let (Some(user), Some(power)) = (place(Slot::User), place(Slot::Power)) else {
                panic!("no footer");
            };
            for footer in [user, power] {
                // The dock takes the bottom of the screen, below the dots.
                assert!(
                    footer.top + footer.height <= height - BOTTOM + 44.0,
                    "{width}x{height}"
                );
                for (slot, area) in &laid.cells {
                    if !matches!(slot, Slot::User | Slot::Power) {
                        assert!(!overlap(&footer, area), "{slot:?} at {width}x{height}");
                    }
                }
            }
        }
    }

    #[test]
    fn every_app_gets_a_place_on_exactly_one_page() {
        for (width, height) in [(1920.0, 1080.0), (1280.0, 720.0), (800.0, 600.0)] {
            let pages = screen(width, height, 8, Apps::List(137), 0).pages;
            let mut seen = Vec::new();
            for page in 0..pages {
                let laid = screen(width, height, 8, Apps::List(137), page);
                for (slot, area) in laid.cells {
                    assert!(area.left >= 0.0 && area.left + area.width <= width);
                    if let Slot::App(i) = slot {
                        seen.push(i);
                    }
                }
            }
            assert_eq!(seen, (0..137).collect::<Vec<_>>(), "{width}x{height}");
        }
    }

    #[test]
    fn every_category_gets_one_card_and_opens_from_it() {
        let sizes = [12, 7, 4, 3, 40, 5, 9, 3, 60, 30];
        for (width, height) in [(1920.0, 1080.0), (1536.0, 863.0), (800.0, 600.0)] {
            let pages = screen(width, height, 11, Apps::Cards(&sizes), 0).pages;
            let mut seen = Vec::new();
            for page in 0..pages {
                let laid = screen(width, height, 11, Apps::Cards(&sizes), page);
                for &(slot, area) in &laid.cells {
                    let middle = (area.left + area.width / 2.0, area.top + area.height / 2.0);
                    match slot {
                        Slot::Card(i) => {
                            seen.push(i);
                            assert!(area.top + area.height <= height - BOTTOM + 1.0 || page > 0);
                            assert_eq!(laid.at(area.left + 2.0, area.top + 2.0), Some(slot));
                        }
                        // The icons are in front of their card.
                        Slot::Preview(..) | Slot::More(_) => {
                            assert_eq!(laid.at(middle.0, middle.1), Some(slot));
                        }
                        _ => {}
                    }
                }
            }
            assert_eq!(
                seen,
                (0..sizes.len()).collect::<Vec<_>>(),
                "{width}x{height}"
            );
        }
        let laid = screen(1920.0, 1080.0, 8, Apps::Cards(&sizes), 0);
        // Four apps fit in a card; with more, the last place opens the rest.
        assert!(laid.area(Slot::Preview(2, 3)).is_some() && laid.area(Slot::More(2)).is_none());
        assert!(laid.area(Slot::Preview(0, 3)).is_none() && laid.area(Slot::More(0)).is_some());
    }

    #[test]
    fn the_power_menu_stands_on_its_button() {
        for (width, height) in [(1920.0, 1080.0), (800.0, 600.0)] {
            let laid = screen(width, height, 8, Apps::List(40), 0);
            let Some(button) = laid.area(Slot::Power) else {
                panic!("no power button");
            };
            let items = vec![
                Choice::Lock,
                Choice::Sleep,
                Choice::Hibernate,
                Choice::ShutDown,
                Choice::Restart,
            ];
            let menu = Popup::above(items, button, POWER_WIDTH, true).area(width, height);
            assert!(menu.top >= 0.0 && menu.top + menu.height < button.top);
            assert_eq!(menu.left + menu.width, button.left + button.width);
        }
    }

    #[test]
    fn an_apps_menu_has_sections_and_stays_above_the_dock() {
        let app = || "app".to_string();
        let mut items: Vec<Choice> = (Shift::from(1, 3).into_iter())
            .map(|to| Choice::Move(app(), to))
            .collect();
        assert_eq!(items.len(), 3);
        items.extend([
            Choice::Unpin(app()),
            Choice::RunAsAdmin(app()),
            Choice::Reveal(app()),
            Choice::CopyPath(app()),
            Choice::Hide(app()),
            Choice::Uninstall(Removal::Settings),
        ]);
        let (width, height) = (1536.0, 863.0);
        let menu = Popup::new(items, (400.0, 600.0));
        let whole = menu.area(width, height);
        assert!(whole.top >= 0.0 && whole.top + whole.height <= height - BOTTOM);
        let breaks: Vec<usize> = (0..9).filter(|&i| menu.starts_section(i)).collect();
        assert_eq!(breaks, [4, 7]);
        for i in 0..9 {
            let row = menu.row(i, width, height);
            let middle = (row.left + 5.0, row.top + row.height / 2.0);
            assert_eq!(menu.item_at(middle.0, middle.1, width, height), Some(i));
        }
        let last = menu.row(8, width, height);
        assert_eq!(
            last.top + last.height + POPUP_PADDING,
            whole.top + whole.height
        );
    }


    #[test]
    fn arrows_move_between_neighbours() {
        let laid = screen(1920.0, 1080.0, 8, Apps::List(40), 0);
        let first = laid.neighbour(None, 1, 0);
        assert_eq!(first, Some(Slot::Pinned(0)));
        assert_eq!(laid.neighbour(first, 1, 0), Some(Slot::Pinned(1)));
        assert_eq!(laid.neighbour(first, -1, 0), first);
        assert_eq!(laid.neighbour(first, 0, 1), Some(Slot::App(0)));
    }

    #[test]
    fn arrows_leave_a_category_card_for_the_one_beside_it() {
        for (width, height) in [(1920.0, 1080.0), (1280.0, 720.0)] {
            let laid = screen(width, height, 8, Apps::Cards(&[9, 1, 9]), 0);
            let card = |group| Some(Slot::Card(group));
            assert_eq!(laid.neighbour(card(0), 1, 0), Some(Slot::Preview(1, 0)));
            assert_eq!(laid.neighbour(card(1), 1, 0), Some(Slot::Preview(2, 0)));
            assert_eq!(laid.neighbour(card(1), -1, 0), Some(Slot::Preview(0, 1)));
            assert_eq!(laid.neighbour(card(0), -1, 0), card(0));
        }
    }


    #[test]
    fn apps_group_by_letter_with_chinese_names_by_pinyin_initial() {
        assert_eq!(letter_of("Edge"), 'E');
        assert_eq!(letter_of("wps office"), 'W');
        assert_eq!(letter_of("微信"), 'W');
        assert_eq!(letter_of("腾讯会议"), 'T');
        assert_eq!(letter_of("钉钉"), 'D');
        assert_eq!(letter_of("飞书"), 'F');
        assert_eq!(letter_of("哔哩哔哩"), 'B');
        assert_eq!(letter_of("愛奇藝"), 'A');
        assert_eq!(letter_of("7-Zip"), '#');
        assert_eq!(letter_of(""), '#');
        let apps = all_apps(
            [
                Entry::new(Kind::App, "微信", "w"),
                Entry::new(Kind::App, "7-Zip", "z"),
                Entry::new(Kind::App, "百度", "b"),
                Entry::new(Kind::App, "Apple", "a"),
            ]
            .iter(),
        );
        let names: Vec<&str> = apps.iter().map(|app| app.name.as_str()).collect();
        assert_eq!(names, ["Apple", "百度", "微信", "7-Zip"]);
        assert_eq!(
            letter_rows(&apps),
            [Some('A'), None, Some('B'), None, Some('W'), None, Some('#'), None]
        );
    }

    #[test]
    fn list_rows_page_without_orphaning_a_letter_heading() {
        let mut rows = Vec::new();
        for group in 0..10 {
            rows.push(Some((b'A' + group) as char));
            rows.extend(std::iter::repeat_n(None, 20));
        }
        for (width, height) in [(1920.0, 1080.0), (1280.0, 720.0), (800.0, 600.0)] {
            let pages = screen(width, height, 8, Apps::Rows(&rows), 0).pages;
            let mut seen = Vec::new();
            for page in 0..pages {
                let laid = screen(width, height, 8, Apps::Rows(&rows), page);
                if page + 1 < pages {
                    let last_cell = laid
                        .cells
                        .iter()
                        .filter(|(slot, _)| matches!(slot, Slot::App(_)))
                        .map(|(_, area)| area.top)
                        .fold(f32::MIN, f32::max);
                    if let Some((Heading::Letter(_), area)) = laid.headings.last() {
                        assert!(area.top < last_cell, "{width}x{height} page {page}");
                    }
                }
                for (slot, area) in laid.cells {
                    assert!(area.top + area.height <= height, "{width}x{height}");
                    if let Slot::App(i) = slot {
                        seen.push(i);
                    }
                }
            }
            assert_eq!(seen, (0..200).collect::<Vec<_>>(), "{width}x{height}");
        }
    }

}
