#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod apps;
mod config;
mod dnd;
mod fsops;
mod icons;
mod install;
mod places;
mod privacy;
mod style;
mod thumbs;
#[cfg(all(unix, not(target_os = "macos")))]
mod xdgtrash;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use fsops::{Entry, Kind};
use iced::keyboard::{Key, Modifiers, key::Named};
use iced::widget::scrollable::{Direction, Scrollbar, Viewport};
use iced::widget::text::Wrapping;
use iced::widget::{
    Id, button, center, column, container, image, mouse_area, opaque, operation, pin, row, rule,
    scrollable, sensor, space, stack, svg, text, text_input, tooltip,
};
use iced::{
    Alignment, Center, Element, Event, Fill, Point, Size, Subscription, Task, event, keyboard,
    mouse, window,
};
use places::{Place, PlaceIcon};

const ROW_H: f32 = 28.0;
const TILE_W: f32 = 116.0;
const TILE_H: f32 = 120.0;
const SIDEBAR_W: f32 = 212.0;
const TOOLBAR_H: f32 = 52.0;
const STATUS_H: f32 = 28.0;
const HEADER_H: f32 = 28.0;
const MENU_W: f32 = 236.0;
const PREVIEW_MEMORY: usize = 256 << 20;
const TOOL_STEP: f32 = 34.0;
const TOOL_GAPS: f32 = 40.0;
const PATH_ROOM: f32 = 180.0;
const PAD: f32 = 4.0;

type Stamp = (Option<SystemTime>, u64);

fn main() -> iced::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(cmd) = args.first().map(String::as_str)
        && matches!(cmd, "--install" | "--uninstall" | "--version" | "--help")
    {
        let r = match cmd {
            "--install" => install::install(),
            "--uninstall" => install::uninstall(),
            "--version" => Ok(format!("quay {}", env!("CARGO_PKG_VERSION"))),
            _ => Ok("quay [FOLDER...]\n  --install     add to your app menu\n  --uninstall   remove it again\n  --version".into()),
        };
        match r {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    let start: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    std::thread::spawn(thumbs::trim_previews);
    iced::daemon(move || App::boot(start.clone()), App::update, App::view)
        .title(App::title)
        .scale_factor(|app: &App, _| app.config.scale)
        .theme(|_: &App, _| style::theme())
        .subscription(App::subscription)
        .run()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    List,
    Grid,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SortKey {
    Name,
    Size,
    Modified,
    Kind,
}

#[derive(Clone, Debug)]
enum MenuTarget {
    Items,
    Background,
    Place(PathBuf, bool),
}

#[derive(Clone, Debug)]
struct Menu {
    pos: Point,
    target: MenuTarget,
}

struct Drag {
    start: Point,
    base: HashSet<String>,
    active: bool,
    item: Option<usize>,
    moving: bool,
}

struct Job {
    id: u64,
    cut: bool,
    count: usize,
    progress: std::sync::Arc<fsops::Progress>,
}

#[derive(Debug, Clone)]
enum Undo {
    Rename(PathBuf, PathBuf),
    Transfer(bool, Vec<(PathBuf, PathBuf)>),
    Trash(Vec<PathBuf>),
    Created(PathBuf),
}

#[derive(Debug, Clone)]
struct Pending {
    srcs: Vec<PathBuf>,
    dest: PathBuf,
    cut: bool,
    names: Vec<String>,
}

struct Props {
    title: String,
    rows: Vec<(String, String)>,
    counting: bool,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Debug, Clone)]
enum QuickContent {
    Image(image::Handle),
    Text(String),
    Nothing,
}

struct Quick {
    entry: Entry,
    content: Option<QuickContent>,
    thumb: Option<image::Handle>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Quick {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

struct OpenWith {
    path: PathBuf,
    mime: String,
    rec: Vec<usize>,
    others: Vec<usize>,
    all: bool,
}

struct Handoff {
    from: window::Id,
    paths: Vec<PathBuf>,
    at: Instant,
    copy: bool,
    mv: bool,
}

struct Clip {
    paths: Vec<PathBuf>,
    cut: bool,
}

#[derive(Clone, Copy)]
struct ColumnResize {
    key: SortKey,
    start_x: f32,
    start_width: f32,
}

struct Win {
    path: PathBuf,
    entries: Vec<Entry>,
    visible: Vec<usize>,
    selected: HashSet<String>,
    anchor: Option<usize>,
    cursor: Option<usize>,
    hovered: Option<usize>,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    view: View,
    sidebar_open: bool,
    show_hidden: bool,
    sort: SortKey,
    column_widths: [Option<f32>; 4],
    column_resize: Option<ColumnResize>,
    asc: bool,
    filter: String,
    path_edit: Option<String>,
    rename: Option<(String, String)>,
    menu: Option<Menu>,
    confirm: Option<Vec<PathBuf>>,
    clash: Option<Pending>,
    props: Option<Props>,
    open_with: Option<OpenWith>,
    quick: Option<Quick>,
    quick_gen: u64,
    mouse: Point,
    size: Size,
    scroll_y: f32,
    view_h: Option<f32>,
    error: Option<String>,
    status: Option<(String, bool)>,
    mtime: Option<SystemTime>,
    generation: u64,
    checking: bool,
    loading: bool,
    loaded_once: bool,
    pending_select: Option<String>,
    pending_rename: Option<String>,
    typeahead: (String, Instant),
    modifiers: Modifiers,
    zoom: f32,
    zoom_acc: f32,
    drag: Option<Drag>,
    drop_place: Option<PathBuf>,
    dnd_over: Option<usize>,
    collapse_to: Option<usize>,
    press_pos: Point,
    ids: Ids,
}

struct Ids {
    files: Id,
    path: Id,
    filter: Id,
    rename: Id,
}

impl Win {
    fn new(path: PathBuf, n: u64) -> Self {
        Self {
            path,
            entries: Vec::new(),
            visible: Vec::new(),
            selected: HashSet::new(),
            anchor: None,
            cursor: None,
            hovered: None,
            back: Vec::new(),
            forward: Vec::new(),
            view: View::List,
            sidebar_open: true,
            show_hidden: false,
            sort: SortKey::Name,
            column_widths: [None; 4],
            column_resize: None,
            asc: true,
            filter: String::new(),
            path_edit: None,
            rename: None,
            menu: None,
            confirm: None,
            clash: None,
            props: None,
            open_with: None,
            quick: None,
            quick_gen: 0,
            mouse: Point::ORIGIN,
            size: Size::new(1100.0, 700.0),
            scroll_y: 0.0,
            view_h: None,
            error: None,
            status: None,
            mtime: None,
            generation: 0,
            checking: false,
            loading: false,
            loaded_once: false,
            pending_select: None,
            pending_rename: None,
            typeahead: (String::new(), Instant::now()),
            modifiers: Modifiers::default(),
            zoom: 1.0,
            zoom_acc: 0.0,
            drag: None,
            drop_place: None,
            dnd_over: None,
            collapse_to: None,
            press_pos: Point::ORIGIN,
            ids: Ids {
                files: Id::from(format!("files-{n}")),
                path: Id::from(format!("path-{n}")),
                filter: Id::from(format!("filter-{n}")),
                rename: Id::from(format!("rename-{n}")),
            },
        }
    }

    fn entry(&self, vi: usize) -> &Entry {
        &self.entries[self.visible[vi]]
    }

    fn is_selected(&self, vi: usize) -> bool {
        self.selected.contains(&self.entry(vi).name)
    }

    fn selection(&self) -> Vec<&Entry> {
        self.visible
            .iter()
            .map(|&i| &self.entries[i])
            .filter(|e| self.selected.contains(&e.name))
            .collect()
    }

    fn selection_paths(&self) -> Vec<PathBuf> {
        self.selection()
            .into_iter()
            .map(|e| e.path.clone())
            .collect()
    }

    fn sort_entries(&mut self) {
        let (key, asc) = (self.sort, self.asc);
        self.entries.sort_by(|a, b| {
            b.is_dir.cmp(&a.is_dir).then_with(|| {
                let o = match key {
                    SortKey::Name => natural_cmp(&a.lower, &b.lower),
                    SortKey::Size => a
                        .size
                        .cmp(&b.size)
                        .then_with(|| natural_cmp(&a.lower, &b.lower)),
                    SortKey::Modified => a.modified.cmp(&b.modified),
                    SortKey::Kind => a
                        .kind
                        .label()
                        .cmp(b.kind.label())
                        .then_with(|| natural_cmp(&a.lower, &b.lower)),
                };
                if asc { o } else { o.reverse() }
            })
        });
    }

    fn refilter(&mut self) {
        let cursor_name = self
            .cursor
            .and_then(|c| self.visible.get(c))
            .and_then(|&i| self.entries.get(i))
            .map(|e| e.name.clone());
        let f = self.filter.to_lowercase();
        self.visible = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                (self.show_hidden || !e.hidden) && (f.is_empty() || e.lower.contains(&f))
            })
            .map(|(i, _)| i)
            .collect();
        let names: HashSet<&str> = self
            .visible
            .iter()
            .map(|&i| self.entries[i].name.as_str())
            .collect();
        self.selected.retain(|n| names.contains(n.as_str()));
        self.cursor = cursor_name.and_then(|n| self.index_of(&n));
        self.anchor = self.cursor;
        self.hovered = None;
    }

    fn index_of(&self, name: &str) -> Option<usize> {
        self.visible
            .iter()
            .position(|&i| self.entries[i].name == name)
    }

    fn row_h(&self) -> f32 {
        (ROW_H * self.zoom).round()
    }

    fn list_icon_w(&self) -> f32 {
        if self.zoom >= 1.5 {
            (self.row_h() * 1.25).round()
        } else {
            (24.0 * self.zoom).round()
        }
    }

    fn tile_w(&self) -> f32 {
        (TILE_W * self.zoom).round()
    }

    fn tile_h(&self) -> f32 {
        (TILE_H - 102.0 + 66.0 * self.zoom + 36.0 * self.text_z()).round()
    }

    fn text_z(&self) -> f32 {
        self.zoom.min(1.5)
    }

    fn set_zoom(&mut self, step: i32) -> Task<Message> {
        const LEVELS: [f32; 10] = [0.75, 0.9, 1.0, 1.15, 1.3, 1.5, 1.75, 2.0, 2.5, 3.0];
        let cur = LEVELS
            .iter()
            .position(|&z| (z - self.zoom).abs() < 0.01)
            .unwrap_or(2);
        let next = if step == 0 {
            2
        } else {
            (cur as i32 + step).clamp(0, LEVELS.len() as i32 - 1) as usize
        };
        self.zoom = LEVELS[next];
        match self.cursor {
            Some(c) => self.reveal(c),
            None => Task::none(),
        }
    }

    fn content_left(&self) -> f32 {
        if self.sidebar_open {
            SIDEBAR_W + 1.0
        } else {
            0.0
        }
    }

    fn content_top(&self) -> f32 {
        TOOLBAR_H
            + 1.0
            + if self.view == View::List {
                HEADER_H
            } else {
                4.0
            }
    }

    fn to_content(&self, p: Point) -> Point {
        Point::new(
            p.x - (self.content_left() + PAD),
            p.y - self.content_top() + self.scroll_y,
        )
    }

    fn grabs_item(&self, vi: usize, p: Point) -> bool {
        let Some(&i) = self.visible.get(vi) else {
            return false;
        };
        if !self.selected.contains(&self.entries[i].name) {
            return false;
        }
        match self.view {
            View::Grid => true,
            View::List => {
                let z = self.zoom;
                let name_px = self.entries[i].name.chars().count() as f32 * 7.5 * z;
                p.x < 10.0 + 24.0 * z + 12.0 + name_px + 10.0
            }
        }
    }

    fn entry_at(&self, p: Point) -> Option<usize> {
        let c = self.to_content(p);
        let top = self.content_top();
        if p.y < top || p.y > self.size.height - STATUS_H || c.x < 0.0 || c.y < 0.0 {
            return None;
        }
        let vi = match self.view {
            View::List => (c.y / self.row_h()) as usize,
            View::Grid => {
                let col = (c.x / self.tile_w()) as usize;
                if col >= self.cols() {
                    return None;
                }
                (c.y / self.tile_h()) as usize * self.cols() + col
            }
        };
        (vi < self.visible.len()).then_some(vi)
    }

    fn folder_at(&self, p: Point, dragged: &[PathBuf]) -> Option<usize> {
        self.entry_at(p).filter(|&vi| {
            let e = self.entry(vi);
            e.is_dir && !dragged.contains(&e.path)
        })
    }

    fn drop_hl(&self, vi: usize) -> bool {
        if self.dnd_over == Some(vi) {
            return true;
        }
        self.dragging_items()
            && self.drop_place.is_none()
            && self.hovered == Some(vi)
            && self
                .visible
                .get(vi)
                .and_then(|&i| self.entries.get(i))
                .is_some_and(|e| e.is_dir && !self.selected.contains(&e.name))
    }

    fn dragging_items(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.active && d.moving)
    }

    fn drop_target(&self) -> Option<PathBuf> {
        if !self.dragging_items() {
            return None;
        }
        if let Some(p) = &self.drop_place {
            return Some(p.clone());
        }
        let vi = self.hovered?;
        let e = self.entries.get(*self.visible.get(vi)?)?;
        (e.is_dir && !self.selected.contains(&e.name)).then(|| e.path.clone())
    }

    fn start_drag(&mut self, keep: bool, item: Option<usize>) {
        self.drag = Some(Drag {
            item,
            moving: false,
            start: self.to_content(self.mouse),
            base: if keep {
                self.selected.clone()
            } else {
                HashSet::new()
            },
            active: false,
        });
    }

    fn drag_to(&mut self, p: Point) {
        let cur = self.to_content(p);
        let pressed = self.to_content(self.press_pos);
        let grab = self
            .drag
            .as_ref()
            .and_then(|d| d.item)
            .is_some_and(|vi| self.grabs_item(vi, pressed));
        let Some(d) = &mut self.drag else { return };
        if !d.active {
            d.start = pressed;
            if (cur.x - d.start.x).abs() + (cur.y - d.start.y).abs() < 6.0 {
                return;
            }
            d.active = true;
        }
        if d.moving {
            return;
        }
        if grab && d.item.is_some() {
            d.moving = true;
            return;
        }
        let (x0, x1) = (d.start.x.min(cur.x), d.start.x.max(cur.x));
        let (y0, y1) = (d.start.y.min(cur.y).max(0.0), d.start.y.max(cur.y));
        let mut sel = d.base.clone();
        let n = self.visible.len();
        let mut last = None;
        match self.view {
            View::List => {
                let rh = self.row_h();
                let a = (y0 / rh).floor() as usize;
                let b = ((y1 / rh).ceil() as usize).min(n);
                for vi in a.min(n)..b {
                    sel.insert(self.entries[self.visible[vi]].name.clone());
                    last = Some(vi);
                }
            }
            View::Grid => {
                let (tw, th, cols) = (self.tile_w(), self.tile_h(), self.cols());
                let c0 = (x0.max(0.0) / tw).floor() as usize;
                let c1 = ((x1.max(0.0) / tw).ceil() as usize).min(cols);
                let r0 = (y0 / th).floor() as usize;
                let r1 = (y1 / th).ceil() as usize;
                for r in r0..r1 {
                    for c in c0..c1 {
                        let vi = r * cols + c;
                        if vi < n {
                            sel.insert(self.entries[self.visible[vi]].name.clone());
                            last = Some(vi);
                        }
                    }
                }
            }
        }
        self.selected = sel;
        if last.is_some() {
            self.cursor = last;
        }
    }

    fn band(&self) -> Option<(Point, Size)> {
        let d = self.drag.as_ref().filter(|d| d.active && !d.moving)?;
        let cur = self.mouse;
        let ox = self.content_left() + PAD;
        let top = self.content_top();
        let s = Point::new(d.start.x + ox, d.start.y + top - self.scroll_y);
        let (x0, x1) = (
            s.x.min(cur.x).max(self.content_left()),
            s.x.max(cur.x).min(self.size.width),
        );
        let (y0, y1) = (
            s.y.min(cur.y).max(top),
            s.y.max(cur.y).min(self.size.height - STATUS_H),
        );
        (x1 > x0 && y1 > y0).then(|| (Point::new(x0, y0), Size::new(x1 - x0, y1 - y0)))
    }

    // Each column ends in a ten-pixel gutter shared by its header and cells.
    fn list_widths(&self) -> [f32; 4] {
        let base = self.size.width
            - self.content_left()
            - PAD * 2.0
            - 16.0 // horizontal padding inside each row
            - self.list_icon_w()
            - 10.0;
        let available = base.max(0.0);
        let zoom = self.text_z();
        let [name, size, modified, kind] = self.column_widths;
        let size = size.unwrap_or(84.0) * zoom;
        let modified = modified.unwrap_or(150.0) * zoom;
        let kind = kind.unwrap_or(96.0) * zoom;

        // By default Name fills the space left by the metadata that fits.
        let mut auto_name = available - size - 20.0;
        for width in [modified, kind] {
            if auto_name - width - 10.0 < 260.0 {
                break;
            }
            auto_name -= width + 10.0;
        }
        let name = name
            .map_or(auto_name, |w| w * zoom)
            .max(58.0 * zoom)
            .min((available - 48.0 * zoom - 20.0).max(0.0));
        let mut remaining = available - name - 10.0;
        let mut widths = [name, 0.0, 0.0, 0.0];
        for (i, (desired, minimum)) in [(size, 48.0), (modified, 80.0), (kind, 48.0)]
            .into_iter()
            .enumerate()
        {
            if i > 0 && remaining + 0.01 < minimum * zoom + 10.0 {
                break;
            }
            let width = desired.min((remaining - 10.0).max(0.0));
            widths[i + 1] = width;
            remaining -= width + 10.0;
        }
        widths
    }

    fn cols(&self) -> usize {
        let avail = self.size.width - self.content_left() - PAD * 2.0 - 12.0;
        ((avail / self.tile_w()).floor() as usize).max(1)
    }

    fn content_h(&self) -> f32 {
        self.view_h.unwrap_or_else(|| {
            let header = if self.view == View::List {
                HEADER_H
            } else {
                0.0
            };
            (self.size.height - TOOLBAR_H - STATUS_H - header - 2.0).max(self.row_h())
        })
    }

    fn select_only(&mut self, vi: usize) {
        self.selected.clear();
        self.selected.insert(self.entry(vi).name.clone());
        self.anchor = Some(vi);
        self.cursor = Some(vi);
    }

    fn select_range(&mut self, from: usize, to: usize, keep: bool) {
        if !keep {
            self.selected.clear();
        }
        let (a, b) = if from <= to { (from, to) } else { (to, from) };
        for vi in a..=b {
            let n = self.entry(vi).name.clone();
            self.selected.insert(n);
        }
        self.cursor = Some(to);
    }

    fn reveal(&mut self, vi: usize) -> Task<Message> {
        let (top, h) = match self.view {
            View::List => (vi as f32 * self.row_h(), self.row_h()),
            View::Grid => ((vi / self.cols()) as f32 * self.tile_h(), self.tile_h()),
        };
        let vh = self.content_h();
        let target = if top < self.scroll_y {
            top
        } else if top + h > self.scroll_y + vh {
            top + h - vh
        } else {
            return Task::none();
        };
        self.scroll_y = target;
        operation::scroll_to(
            self.ids.files.clone(),
            operation::AbsoluteOffset {
                x: None,
                y: Some(target),
            },
        )
    }

    fn scroll_top(&mut self) -> Task<Message> {
        self.scroll_y = 0.0;
        operation::scroll_to(
            self.ids.files.clone(),
            operation::AbsoluteOffset {
                x: None,
                y: Some(0.0),
            },
        )
    }
}

fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut x, mut y) = (a.as_bytes(), b.as_bytes());
    loop {
        match (x.first(), y.first()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let nx = x.iter().take_while(|c| c.is_ascii_digit()).count();
                let ny = y.iter().take_while(|c| c.is_ascii_digit()).count();
                let (dx, dy) = (&x[..nx], &y[..ny]);
                let tx = dx.iter().skip_while(|&&c| c == b'0').count();
                let ty = dy.iter().skip_while(|&&c| c == b'0').count();
                let o = tx.cmp(&ty).then_with(|| dx[nx - tx..].cmp(&dy[ny - ty..]));
                if o != Ordering::Equal {
                    return o;
                }
                x = &x[nx..];
                y = &y[ny..];
            }
            (Some(c), Some(d)) => {
                if c != d {
                    return c.cmp(d);
                }
                x = &x[1..];
                y = &y[1..];
            }
        }
    }
}

#[derive(Debug, Clone)]
enum Message {
    W(window::Id, Msg),
    Key(window::Id, Key, Modifiers, Option<String>, bool),
    Mods(window::Id, Modifiers),
    Cursor(window::Id, Point),
    MouseUp(window::Id),
    MouseDown(window::Id),
    Resized(window::Id, Size),
    Unfocused(window::Id),
    Dropped(window::Id, PathBuf),
    Closed(window::Id),
    Surface(window::Id, Option<(usize, usize)>),
    Dnd(dnd::Event),
    Tick,
    NewWindow(PathBuf),
    NeedThumb(Box<Entry>),
    ThumbDone(Box<Entry>, privacy::Look, Option<image::Handle>),
    PrivacyPoll,
    OpDone(
        window::Id,
        Result<String, String>,
        Option<String>,
        bool,
        Option<Undo>,
    ),
    JobDone(
        u64,
        window::Id,
        Result<Vec<(PathBuf, PathBuf)>, String>,
        bool,
    ),
    CancelJob(u64),
    JobTick,
    Undo(window::Id),
    Noop,
}

#[derive(Debug, Clone)]
enum Msg {
    Loaded(u64, Result<Vec<Entry>, String>, Option<SystemTime>),
    Checked(Option<SystemTime>),
    Navigate(PathBuf),
    Back,
    Forward,
    Up,
    Home,
    Refresh,
    Press(usize),
    Activate(usize),
    Middle(usize),
    ItemMenu(usize),
    BgPress,
    BgMenu,
    PlaceMenu(PathBuf, bool),
    Hover(usize),
    Unhover(usize),
    Scrolled(Viewport),
    PathEditStart,
    PathEdit(String),
    PathSubmit,
    Filter(String),
    ToggleSidebar,
    ToggleHidden,
    SetView(View),
    Zoom(i32),
    ViewButton(View),
    ZoomWheel(mouse::ScrollDelta),
    SortBy(SortKey),
    ResizeColumn(SortKey),
    OpenSelection,
    OpenNewWindows,
    Terminal(PathBuf),
    Copy,
    Cut,
    Paste(PathBuf),
    Trash,
    AskDelete,
    ConfirmDelete,
    CancelConfirm,
    RenameStart,
    RenameInput(String),
    RenameSubmit,
    NewFolder,
    CopyPath,
    AddBookmark(PathBuf),
    RemoveBookmark(PathBuf),
    Clash(fsops::Conflict),
    Properties,
    Quick,
    QuickLoaded(u64, String, privacy::Look, QuickContent),
    QuickThumb(u64, Option<image::Handle>),
    OpenWith,
    OpenWithApp(usize),
    OpenWithAll,
    CloseOpenWith,
    Restore,
    EmptyTrash,
    PropsCounted(u64, u64, u64),
    CloseProps,
    CancelClash,
    DropHover(Option<PathBuf>),
    CloseMenu,
}

struct App {
    handoff: Option<Handoff>,
    dnd: Option<dnd::Dnd>,
    surfaces: HashMap<usize, window::Id>,
    desktop_apps: Option<Vec<apps::DesktopApp>>,
    jobs: Vec<Job>,
    job_seq: u64,
    undo: Vec<Undo>,
    config: config::Config,
    windows: BTreeMap<window::Id, Win>,
    clip: Option<Clip>,
    places: Vec<Place>,
    devices: Vec<Place>,
    bookmarks: Vec<PathBuf>,
    gtk_bookmarks: Vec<PathBuf>,
    thumbs: HashMap<PathBuf, Option<image::Handle>>,
    thumb_order: std::collections::VecDeque<PathBuf>,
    thumb_stamps: HashMap<PathBuf, Stamp>,
    thumb_failed: HashSet<PathBuf>,
    previews: Vec<(String, image::Handle)>,
    counter: u64,
    ticks: u64,
    privacy: privacy::Look,
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f)
        .await
        .expect("worker thread panicked")
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

fn display_name(p: &Path) -> String {
    if fsops::is_trash(p) {
        return "Trash".into();
    }
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

impl App {
    fn boot(start: Vec<PathBuf>) -> (Self, Task<Message>) {
        let mut app = App {
            handoff: None,
            dnd: None,
            surfaces: HashMap::new(),
            desktop_apps: None,
            jobs: Vec::new(),
            job_seq: 0,
            undo: Vec::new(),
            config: config::load(),
            windows: BTreeMap::new(),
            clip: None,
            places: places::standard(),
            devices: places::devices(),
            bookmarks: places::load_bookmarks(),
            gtk_bookmarks: places::gtk_bookmarks(),
            thumbs: HashMap::new(),
            thumb_order: std::collections::VecDeque::new(),
            thumb_stamps: HashMap::new(),
            thumb_failed: HashSet::new(),
            previews: Vec::new(),
            counter: 0,
            ticks: 0,
            privacy: privacy::current(),
        };
        let mut paths: Vec<PathBuf> = start
            .into_iter()
            .filter_map(|p| std::fs::canonicalize(&p).ok())
            .map(strip_verbatim)
            .map(|p| {
                if p.is_dir() {
                    p
                } else {
                    p.parent().map(Path::to_path_buf).unwrap_or_else(home)
                }
            })
            .collect();
        if paths.is_empty() {
            paths.push(home());
        }
        let tasks: Vec<_> = paths.into_iter().map(|p| app.open_window(p)).collect();
        (app, Task::batch(tasks))
    }

    fn open_window(&mut self, path: PathBuf) -> Task<Message> {
        let (id, open) = window::open(window::Settings {
            size: Size::new(1100.0, 700.0),
            min_size: Some(Size::new(560.0, 360.0)),
            icon: window::icon::from_file_data(include_bytes!("../assets/icons/128.png"), None)
                .ok(),
            #[cfg(all(unix, not(target_os = "macos")))]
            platform_specific: window::settings::PlatformSpecific {
                application_id: "quay".into(),
                ..Default::default()
            },
            ..Default::default()
        });
        self.counter += 1;
        let mut w = Win::new(path, self.counter);
        w.zoom = self.config.zoom;
        w.show_hidden = self.config.hidden;
        if self.config.grid {
            w.view = View::Grid;
        }
        if let Some(last) = self.windows.values().last() {
            w.sidebar_open = last.sidebar_open;
            w.view = last.view;
            w.show_hidden = last.show_hidden;
            w.sort = last.sort;
            w.column_widths = last.column_widths;
            w.asc = last.asc;
            w.zoom = last.zoom;
        }
        self.windows.insert(id, w);
        let surface = open
            .then(|id| window::run(id, dnd::handles))
            .map(move |h| Message::Surface(id, h));
        Task::batch([surface, self.load(id)])
    }

    fn load(&mut self, id: window::Id) -> Task<Message> {
        let Some(w) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        w.generation += 1;
        let generation = w.generation;
        w.loading = true;
        let path = w.path.clone();
        Task::perform(
            blocking(move || {
                let mt = fsops::dir_mtime(&path);
                (fsops::list_dir(&path), mt)
            }),
            move |(r, mt)| Message::W(id, Msg::Loaded(generation, r, mt)),
        )
    }

    fn reload_all(&mut self) -> Task<Message> {
        let ids: Vec<_> = self.windows.keys().copied().collect();
        Task::batch(ids.into_iter().map(|id| self.load(id)))
    }

    fn title(&self, id: window::Id) -> String {
        match self.windows.get(&id) {
            Some(w) => format!("{} - Quay", display_name(&w.path)),
            None => "Quay".into(),
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            event::listen_with(on_event),
            window::close_events().map(Message::Closed),
            iced::time::every(Duration::from_millis(1500)).map(|_| Message::Tick),
            iced::time::every(Duration::from_millis(250)).map(|_| Message::PrivacyPoll),
            if self.jobs.is_empty() {
                Subscription::none()
            } else {
                iced::time::every(Duration::from_millis(150)).map(|_| Message::JobTick)
            },
        ])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.dispatch(message);
        thumbs::hold(
            self.windows
                .values()
                .any(|w| w.quick.as_ref().is_some_and(|q| q.content.is_none())),
        );
        task
    }

    fn dispatch(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::W(id, msg) => self.update_win(id, msg),
            Message::Key(id, key, mods, txt, captured) => self.on_key(id, key, mods, txt, captured),
            Message::Mods(id, m) => {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.modifiers = m;
                }
                Task::none()
            }
            Message::MouseDown(id) => {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.press_pos = w.mouse;
                }
                Task::none()
            }
            Message::MouseUp(id) => {
                let Some(w) = self.windows.get_mut(&id) else {
                    return Task::none();
                };
                if w.column_resize.take().is_some() {
                    return Task::none();
                }
                let target = w.drop_target();
                let moving = w.dragging_items();
                let dragged = w.drag.as_ref().is_some_and(|d| d.active);
                if let Some(vi) = w.collapse_to.take()
                    && !dragged
                    && vi < w.visible.len()
                {
                    w.select_only(vi);
                }
                w.drag = None;
                w.drop_place = None;
                let outside = w.mouse.x < 0.0
                    || w.mouse.y < 0.0
                    || w.mouse.x > w.size.width
                    || w.mouse.y > w.size.height;
                if moving && outside {
                    let paths = w.selection_paths();
                    let m = w.modifiers;
                    if !paths.is_empty() {
                        self.handoff = Some(Handoff {
                            from: id,
                            paths,
                            at: Instant::now(),
                            copy: m.command(),
                            mv: m.shift(),
                        });
                    }
                    return Task::none();
                }
                let (Some(dest), true) = (target, moving) else {
                    return Task::none();
                };
                if fsops::is_trash(&dest) {
                    return self.update_win(id, Msg::Trash);
                }
                let paths = w.selection_paths();
                if paths.is_empty() {
                    return Task::none();
                }
                let m = w.modifiers;
                let cut = if m.command() {
                    false
                } else if m.shift() {
                    true
                } else {
                    fsops::same_device(&paths[0], &dest)
                };
                self.start_transfer(id, paths, dest, cut)
            }
            Message::Cursor(id, p) => {
                if let Some(h) = self.handoff.take() {
                    if h.at.elapsed() > Duration::from_millis(600) {
                    } else if h.from == id {
                        self.handoff = Some(h);
                    } else if let Some(w) = self.windows.get_mut(&id) {
                        w.mouse = p;
                        return self.drop_on(id, h.paths, h.copy, h.mv);
                    }
                }
                if let Some(w) = self.windows.get_mut(&id) {
                    w.mouse = p;
                    if let Some(resize) = w.column_resize {
                        let i = resize.key as usize;
                        let zoom = w.text_z();
                        let minimum = [58.0, 48.0, 80.0, 48.0][i];
                        let desired = (resize.start_width + p.x - resize.start_x) / zoom;
                        w.column_widths[i] = Some(desired.max(minimum));
                        // Keep the preference within what the window can actually show.
                        w.column_widths[i] = Some(w.list_widths()[i] / zoom);
                    } else if w.drag.is_some() {
                        w.drag_to(p);
                        self.drag_out(id);
                    }
                }
                Task::none()
            }
            Message::Unfocused(id) => {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.column_resize = None;
                }
                Task::none()
            }
            Message::Resized(id, s) => {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.size = s;
                    w.view_h = None;
                }
                Task::none()
            }
            Message::Dropped(id, p) => {
                let Some(w) = self.windows.get(&id) else {
                    return Task::none();
                };
                let dest = w.path.clone();
                self.start_transfer(id, vec![p], dest, false)
            }
            Message::Surface(id, handles) => {
                let Some((display, surface)) = handles else {
                    return Task::none();
                };
                self.surfaces.insert(surface, id);
                if self.dnd.is_some() {
                    return Task::none();
                }
                let Some((dnd, events)) = dnd::Dnd::new(display) else {
                    return Task::none();
                };
                self.dnd = Some(dnd);
                Task::run(events, Message::Dnd)
            }
            Message::Dnd(event) => self.on_dnd(event),
            Message::Closed(id) => {
                self.windows.remove(&id);
                self.surfaces.retain(|_, w| *w != id);
                if self.windows.is_empty() {
                    if let Some(mut dnd) = self.dnd.take() {
                        dnd.stop();
                    }
                    iced::exit()
                } else {
                    Task::none()
                }
            }
            Message::Tick => {
                self.ticks += 1;
                if self.ticks % 4 == 0 {
                    self.devices = places::devices();
                }
                let mut tasks = Vec::new();
                for (&id, w) in self.windows.iter_mut() {
                    if w.checking || w.loading || !w.loaded_once {
                        continue;
                    }
                    w.checking = true;
                    let path = w.path.clone();
                    tasks.push(Task::perform(
                        blocking(move || fsops::dir_mtime(&path)),
                        move |mt| Message::W(id, Msg::Checked(mt)),
                    ));
                }
                Task::batch(tasks)
            }
            Message::NewWindow(p) => self.open_window(p),
            Message::NeedThumb(e) => {
                if self.thumbs.contains_key(&e.path) {
                    return Task::none();
                }
                self.thumbs.insert(e.path.clone(), None);
                self.thumb_stamps
                    .insert(e.path.clone(), (e.modified, e.size));
                self.thumb_task(*e)
            }
            Message::PrivacyPoll => {
                let now = privacy::current();
                if now == self.privacy {
                    return Task::none();
                }
                self.privacy = now;
                self.thumbs.clear();
                self.thumb_order.clear();
                self.thumb_failed.clear();
                self.previews.clear();
                let ids: Vec<window::Id> = self
                    .windows
                    .iter()
                    .filter(|(_, w)| w.quick.is_some())
                    .map(|(&id, _)| id)
                    .collect();
                Task::batch(ids.into_iter().map(|id| self.quick_reload(id)))
            }
            Message::ThumbDone(e, look, h) => {
                if look != self.privacy {
                    return match self.thumbs.get(&e.path) {
                        None => {
                            self.thumbs.insert(e.path.clone(), None);
                            self.thumb_task(*e)
                        }
                        Some(_) => Task::none(),
                    };
                }
                let p = e.path.clone();
                if self.thumb_stamps.get(&p) != Some(&(e.modified, e.size)) {
                    return Task::none();
                }
                if h.is_none() {
                    self.thumb_failed.insert(p.clone());
                }
                if h.is_some() {
                    self.thumb_order.push_back(p.clone());
                    while self.thumb_order.len() > 1500 {
                        if let Some(old) = self.thumb_order.pop_front() {
                            self.thumbs.remove(&old);
                        }
                    }
                }
                self.thumbs.insert(p, h);
                Task::none()
            }
            Message::OpDone(id, r, select, clear_clip, undo) => {
                if r.is_ok() && clear_clip {
                    self.clip = None;
                }
                if r.is_ok()
                    && let Some(u) = undo
                {
                    self.undo.push(u);
                }
                if let Some(w) = self.windows.get_mut(&id) {
                    match r {
                        Ok(s) => {
                            w.status = Some((s, false));
                            if let Some(n) = select {
                                w.pending_select = Some(n);
                            }
                        }
                        Err(e) => w.status = Some((e, true)),
                    }
                }
                self.reload_all()
            }
            Message::JobDone(job, id, r, cut) => {
                self.jobs.retain(|j| j.id != job);
                let (status, select, undo) = match r {
                    Ok(moved) => {
                        let n = moved.len();
                        let here = self.windows.get(&id).map(|w| w.path.clone());
                        let select = moved
                            .first()
                            .filter(|(_, to)| to.parent() == here.as_deref())
                            .map(|(_, to)| display_name(to));
                        let verb = if cut { "Moved" } else { "Copied" };
                        let undo = (n > 0).then(|| Undo::Transfer(cut, moved));
                        (Ok(format!("{verb} {n} item{}", plural(n))), select, undo)
                    }
                    Err(e) => (Err(e), None, None),
                };
                self.update(Message::OpDone(id, status, select, cut, undo))
            }
            Message::CancelJob(job) => {
                for j in &self.jobs {
                    if j.id == job {
                        j.progress
                            .cancel
                            .store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                Task::none()
            }
            Message::JobTick => Task::none(),
            Message::Undo(id) => {
                let Some(u) = self.undo.pop() else {
                    if let Some(w) = self.windows.get_mut(&id) {
                        w.status = Some(("Nothing to undo".into(), false));
                    }
                    return Task::none();
                };
                Task::perform(blocking(move || undo(u)), move |r| {
                    Message::OpDone(id, r, None, false, None)
                })
            }
            Message::Noop => Task::none(),
        }
    }

    fn update_win(&mut self, id: window::Id, msg: Msg) -> Task<Message> {
        let Some(w) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        if let Msg::Press(vi)
        | Msg::Activate(vi)
        | Msg::Middle(vi)
        | Msg::ItemMenu(vi)
        | Msg::Hover(vi) = msg
            && vi >= w.visible.len()
        {
            return Task::none();
        }
        match msg {
            Msg::Loaded(generation, r, mt) => {
                if generation != w.generation {
                    return Task::none();
                }
                w.loading = false;
                let keep_cursor = w
                    .cursor
                    .and_then(|c| w.visible.get(c))
                    .and_then(|&i| w.entries.get(i))
                    .map(|e| e.name.clone());
                w.visible.clear();
                w.cursor = None;
                w.loaded_once = true;
                w.mtime = mt;
                match r {
                    Ok(entries) => {
                        w.entries = entries;
                        w.error = None;
                    }
                    Err(e) => {
                        w.entries.clear();
                        w.error = Some(e);
                    }
                }
                for e in &w.entries {
                    if self
                        .thumb_stamps
                        .get(&e.path)
                        .is_some_and(|s| *s != (e.modified, e.size))
                    {
                        self.thumb_stamps.remove(&e.path);
                        self.thumbs.remove(&e.path);
                        self.thumb_failed.remove(&e.path);
                    }
                }
                w.sort_entries();
                w.refilter();
                w.cursor = keep_cursor.and_then(|n| w.index_of(&n));
                w.anchor = w.cursor;
                let mut task = Task::none();
                if let Some(n) = w.pending_select.take()
                    && let Some(vi) = w.index_of(&n)
                {
                    w.select_only(vi);
                    task = w.reveal(vi);
                }
                if let Some(n) = w.pending_rename.take()
                    && let Some(vi) = w.index_of(&n)
                {
                    w.select_only(vi);
                    w.rename = Some((n.clone(), n));
                    let rid = w.ids.rename.clone();
                    task = Task::batch([
                        w.reveal(vi),
                        operation::focus(rid.clone()),
                        operation::select_all(rid),
                    ]);
                }
                task
            }
            Msg::Checked(mt) => {
                w.checking = false;
                if mt != w.mtime && w.rename.is_none() {
                    return self.load(id);
                }
                Task::none()
            }
            Msg::Navigate(p) => self.navigate(id, p, true),
            Msg::Back => {
                let Some(p) = w.back.pop() else {
                    return Task::none();
                };
                let cur = std::mem::replace(&mut w.path, p.clone());
                w.forward.push(cur.clone());
                w.pending_select = cur.file_name().map(|n| n.to_string_lossy().into_owned());
                self.navigate(id, p, false)
            }
            Msg::Forward => {
                let Some(p) = w.forward.pop() else {
                    return Task::none();
                };
                let cur = w.path.clone();
                w.back.push(cur);
                self.navigate(id, p, false)
            }
            Msg::Up => {
                let Some(parent) = w
                    .path
                    .parent()
                    .map(Path::to_path_buf)
                    .filter(|p| !p.as_os_str().is_empty())
                else {
                    return Task::none();
                };
                w.pending_select = Some(display_name(&w.path));
                self.navigate(id, parent, true)
            }
            Msg::Home => self.navigate(id, home(), true),
            Msg::Refresh => {
                self.devices = places::devices();
                self.retry_thumbs();
                self.load(id)
            }
            Msg::Press(vi) => {
                w.menu = None;
                w.rename = None;
                w.path_edit = None;
                let m = w.modifiers;
                if m.shift() {
                    let a = w.anchor.unwrap_or(vi);
                    w.select_range(a, vi, m.command());
                } else if m.command() {
                    let n = w.entry(vi).name.clone();
                    if !w.selected.remove(&n) {
                        w.selected.insert(n);
                    }
                    w.anchor = Some(vi);
                    w.cursor = Some(vi);
                } else if w.is_selected(vi) && w.selected.len() > 1 {
                    w.collapse_to = Some(vi);
                    w.cursor = Some(vi);
                } else {
                    w.select_only(vi);
                }
                if !m.shift() {
                    w.start_drag(m.command(), (!m.command()).then_some(vi));
                }
                Task::none()
            }
            Msg::Activate(vi) => {
                if w.modifiers.command() || w.modifiers.shift() {
                    return Task::none();
                }
                let e = w.entry(vi).clone();
                self.open_entry(id, &e)
            }
            Msg::Middle(vi) => {
                let e = w.entry(vi);
                if e.is_dir {
                    let p = e.path.clone();
                    return self.open_window(p);
                }
                Task::none()
            }
            Msg::ItemMenu(vi) => {
                if !w.is_selected(vi) {
                    w.select_only(vi);
                }
                w.rename = None;
                w.menu = Some(Menu {
                    pos: w.mouse,
                    target: MenuTarget::Items,
                });
                Task::none()
            }
            Msg::BgPress => {
                w.menu = None;
                w.rename = None;
                w.path_edit = None;
                if !w.modifiers.command() && !w.modifiers.shift() {
                    w.selected.clear();
                }
                let keep = w.modifiers.command();
                w.start_drag(keep, None);
                Task::none()
            }
            Msg::BgMenu => {
                w.selected.clear();
                w.rename = None;
                w.menu = Some(Menu {
                    pos: w.mouse,
                    target: MenuTarget::Background,
                });
                Task::none()
            }
            Msg::PlaceMenu(p, own) => {
                w.menu = Some(Menu {
                    pos: w.mouse,
                    target: MenuTarget::Place(p, own),
                });
                Task::none()
            }
            Msg::Hover(vi) => {
                w.hovered = Some(vi);
                Task::none()
            }
            Msg::Unhover(vi) => {
                if w.hovered == Some(vi) {
                    w.hovered = None;
                }
                Task::none()
            }
            Msg::Scrolled(vp) => {
                w.scroll_y = vp.absolute_offset().y;
                w.view_h = Some(vp.bounds().height);
                Task::none()
            }
            Msg::PathEditStart => {
                w.menu = None;
                w.path_edit = Some(w.path.display().to_string());
                let pid = w.ids.path.clone();
                Task::batch([operation::focus(pid.clone()), operation::select_all(pid)])
            }
            Msg::PathEdit(s) => {
                w.path_edit = Some(s);
                Task::none()
            }
            Msg::PathSubmit => {
                let Some(s) = w.path_edit.take() else {
                    return Task::none();
                };
                let s = s.trim();
                let p = if s == "~" {
                    home()
                } else if let Some(rest) = s.strip_prefix("~/") {
                    home().join(rest)
                } else {
                    PathBuf::from(s)
                };
                if p.is_dir() {
                    self.navigate(id, p, true)
                } else if p.is_file() {
                    let parent = p.parent().map(Path::to_path_buf).unwrap_or_else(home);
                    w.pending_select = Some(display_name(&p));
                    self.navigate(id, parent, true)
                } else {
                    w.status = Some((format!("No such folder: {}", p.display()), true));
                    Task::none()
                }
            }
            Msg::Filter(s) => {
                w.filter = s;
                w.refilter();
                w.scroll_top()
            }
            Msg::ToggleSidebar => {
                w.sidebar_open = !w.sidebar_open;
                w.drop_place = None;
                Task::none()
            }
            Msg::ToggleHidden => {
                w.show_hidden = !w.show_hidden;
                w.menu = None;
                w.refilter();
                Task::none()
            }
            Msg::SetView(v) => {
                w.view = v;
                w.view_h = None;
                match w.cursor {
                    Some(c) => w.reveal(c),
                    None => w.scroll_top(),
                }
            }
            Msg::Zoom(step) => w.set_zoom(step),
            Msg::ViewButton(v) => {
                let v = if w.view == v {
                    if v == View::List {
                        View::Grid
                    } else {
                        View::List
                    }
                } else {
                    v
                };
                self.update_win(id, Msg::SetView(v))
            }
            Msg::ZoomWheel(d) => {
                w.zoom_acc += match d {
                    mouse::ScrollDelta::Lines { y, .. } => y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 40.0,
                };
                if w.zoom_acc.abs() >= 1.0 {
                    let step = w.zoom_acc.signum() as i32;
                    w.zoom_acc = 0.0;
                    return w.set_zoom(step);
                }
                Task::none()
            }
            Msg::ResizeColumn(key) => {
                let widths = w.list_widths();
                // Pin the leading edge while dragging a metadata column.
                w.column_widths[0] = Some(widths[0] / w.text_z());
                w.column_resize = Some(ColumnResize {
                    key,
                    start_x: w.mouse.x,
                    start_width: widths[key as usize],
                });
                Task::none()
            }
            Msg::SortBy(k) => {
                if w.sort == k {
                    w.asc = !w.asc;
                } else {
                    w.sort = k;
                    w.asc = k == SortKey::Name || k == SortKey::Kind;
                }
                w.sort_entries();
                w.refilter();
                Task::none()
            }
            Msg::OpenSelection => {
                w.menu = None;
                let sel: Vec<Entry> = w.selection().into_iter().cloned().collect();
                if sel.len() == 1 {
                    return self.open_entry(id, &sel[0]);
                }
                let tasks: Vec<_> = sel.iter().map(|e| self.open_entry_detached(e)).collect();
                Task::batch(tasks)
            }
            Msg::OpenNewWindows => {
                w.menu = None;
                let dirs: Vec<PathBuf> = w
                    .selection()
                    .into_iter()
                    .filter(|e| e.is_dir)
                    .map(|e| e.path.clone())
                    .collect();
                let tasks: Vec<_> = dirs.into_iter().map(|p| self.open_window(p)).collect();
                Task::batch(tasks)
            }
            Msg::Terminal(p) => {
                w.menu = None;
                if let Err(e) = fsops::open_terminal(&p) {
                    w.status = Some((e, true));
                }
                Task::none()
            }
            Msg::Copy | Msg::Cut => {
                w.menu = None;
                let paths = w.selection_paths();
                if paths.is_empty() {
                    return Task::none();
                }
                let cut = matches!(msg, Msg::Cut);
                let n = paths.len();
                w.status = Some((
                    format!(
                        "{} {n} item{}",
                        if cut { "Cut" } else { "Copied" },
                        plural(n)
                    ),
                    false,
                ));
                self.clip = Some(Clip { paths, cut });
                Task::none()
            }
            Msg::Paste(dest) => {
                w.menu = None;
                let Some(clip) = &self.clip else {
                    return Task::none();
                };
                let (paths, cut) = (clip.paths.clone(), clip.cut);
                self.start_transfer(id, paths, dest, cut)
            }
            Msg::Trash => {
                w.menu = None;
                let paths = w.selection_paths();
                if paths.is_empty() {
                    return Task::none();
                }
                let undo = Some(Undo::Trash(paths.clone()));
                Task::perform(blocking(move || fsops::trash(&paths)), move |r| {
                    Message::OpDone(
                        id,
                        r.map(|n| format!("Deleted {n} item{} · Ctrl+Z to undo", plural(n))),
                        None,
                        false,
                        undo.clone(),
                    )
                })
            }
            Msg::AskDelete => {
                w.menu = None;
                let paths = w.selection_paths();
                if !paths.is_empty() {
                    w.confirm = Some(paths);
                }
                Task::none()
            }
            Msg::ConfirmDelete => {
                let Some(paths) = w.confirm.take() else {
                    return Task::none();
                };
                if fsops::is_trash(&w.path) {
                    let ids: Option<Vec<std::ffi::OsString>> =
                        if paths.len() == 1 && fsops::is_trash(&paths[0]) {
                            None
                        } else {
                            Some(
                                w.selection()
                                    .iter()
                                    .filter_map(|e| e.trash_id.clone())
                                    .collect(),
                            )
                        };
                    return Task::perform(
                        blocking(move || fsops::purge(ids.as_deref())),
                        move |r| {
                            Message::OpDone(
                                id,
                                r.map(|n| format!("Deleted {n} item{} forever", plural(n))),
                                None,
                                false,
                                None,
                            )
                        },
                    );
                }
                Task::perform(blocking(move || fsops::delete(&paths)), move |r| {
                    Message::OpDone(
                        id,
                        r.map(|n| format!("Deleted {n} item{}", plural(n))),
                        None,
                        false,
                        None,
                    )
                })
            }
            Msg::CancelConfirm => {
                w.confirm = None;
                Task::none()
            }
            Msg::RenameStart => {
                w.menu = None;
                let sel = w.selection();
                if sel.len() != 1 {
                    return Task::none();
                }
                let n = sel[0].name.clone();
                w.rename = Some((n.clone(), n.clone()));
                let rid = w.ids.rename.clone();
                let vi = w.index_of(&n).unwrap_or(0);
                let sel = if w.entry(vi).is_dir {
                    operation::select_all(rid.clone())
                } else {
                    select_stem(rid.clone(), &n)
                };
                Task::batch([w.reveal(vi), operation::focus(rid), sel])
            }
            Msg::RenameInput(s) => {
                if let Some((_, v)) = &mut w.rename {
                    *v = s;
                }
                Task::none()
            }
            Msg::RenameSubmit => {
                let Some((old, new)) = w.rename.take() else {
                    return Task::none();
                };
                if old == new || new.trim().is_empty() {
                    return Task::none();
                }
                let p = w.path.join(&old);
                let dir = w.path.clone();
                Task::perform(
                    blocking(move || fsops::rename(&p, &new).map(|n| (p, n))),
                    move |r| {
                        let sel = r.as_ref().ok().map(|(_, n)| n.clone());
                        let undo = r
                            .as_ref()
                            .ok()
                            .map(|(p, n)| Undo::Rename(p.clone(), dir.join(n)));
                        Message::OpDone(
                            id,
                            r.map(|(_, n)| format!("Renamed to {n}")),
                            sel,
                            false,
                            undo,
                        )
                    },
                )
            }
            Msg::NewFolder => {
                w.menu = None;
                let dir = w.path.clone();
                Task::perform(
                    blocking(move || fsops::new_folder(&dir)),
                    move |r| match r {
                        Ok(name) => {
                            Message::W(id, Msg::Navigate(PathBuf::from(format!("\0rename:{name}"))))
                        }
                        Err(e) => Message::OpDone(id, Err(e), None, false, None),
                    },
                )
            }
            Msg::CopyPath => {
                w.menu = None;
                let paths = w.selection_paths();
                let s = if paths.is_empty() {
                    w.path.display().to_string()
                } else {
                    paths
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                w.status = Some(("Path copied".into(), false));
                iced::clipboard::write(s)
            }
            Msg::AddBookmark(p) => {
                w.menu = None;
                if !self.bookmarks.contains(&p) {
                    self.bookmarks.push(p.clone());
                    places::save_bookmarks(&self.bookmarks);
                }
                if let Some(w) = self.windows.get_mut(&id) {
                    w.status = Some((format!("Bookmarked {}", display_name(&p)), false));
                }
                Task::none()
            }
            Msg::RemoveBookmark(p) => {
                w.menu = None;
                self.bookmarks.retain(|b| b != &p);
                places::save_bookmarks(&self.bookmarks);
                Task::none()
            }
            Msg::Quick => {
                w.menu = None;
                if w.quick.is_some() {
                    w.quick = None;
                    return Task::none();
                }
                self.quick_load(id)
            }
            Msg::QuickLoaded(generation, key, look, c) => {
                if let QuickContent::Image(h) = &c
                    && look == self.privacy
                {
                    remember(&mut self.previews, key, h.clone());
                }
                if generation == w.quick_gen
                    && let Some(q) = &mut w.quick
                {
                    q.content = Some(c);
                }
                Task::none()
            }
            Msg::QuickThumb(generation, h) => {
                if generation == w.quick_gen
                    && let Some(q) = &mut w.quick
                    && h.is_some()
                {
                    q.thumb = h;
                }
                Task::none()
            }
            Msg::OpenWith => {
                w.menu = None;
                let sel = w.selection();
                if sel.len() != 1 {
                    return Task::none();
                }
                let path = sel[0].path.clone();
                #[cfg(windows)]
                {
                    if let Err(e) = apps::system_picker(&path) {
                        w.status = Some((e, true));
                    }
                    return Task::none();
                }
                #[cfg(not(windows))]
                {
                    let list = self.desktop_apps.get_or_insert_with(apps::load);
                    let mime = apps::mime_of(&path);
                    let (rec, others): (Vec<usize>, Vec<usize>) =
                        (0..list.len()).partition(|&i| apps::handles(&list[i], &mime));
                    let all = rec.is_empty();
                    if let Some(w) = self.windows.get_mut(&id) {
                        w.open_with = Some(OpenWith {
                            path,
                            mime,
                            rec,
                            others,
                            all,
                        });
                    }
                    Task::none()
                }
            }
            Msg::OpenWithApp(i) => {
                let Some(ow) = w.open_with.take() else {
                    return Task::none();
                };
                let Some(app) = self.desktop_apps.as_ref().and_then(|l| l.get(i)).cloned() else {
                    return Task::none();
                };
                if let Err(e) = apps::launch(&app, &ow.path)
                    && let Some(w) = self.windows.get_mut(&id)
                {
                    w.status = Some((e, true));
                }
                Task::none()
            }
            Msg::OpenWithAll => {
                if let Some(ow) = &mut w.open_with {
                    ow.all = true;
                }
                Task::none()
            }
            Msg::Restore => {
                w.menu = None;
                let ids: Vec<std::ffi::OsString> = w
                    .selection()
                    .iter()
                    .filter_map(|e| e.trash_id.clone())
                    .collect();
                if ids.is_empty() {
                    return Task::none();
                }
                Task::perform(blocking(move || fsops::restore(&ids)), move |r| {
                    Message::OpDone(
                        id,
                        r.map(|n| format!("Restored {n} item{}", plural(n))),
                        None,
                        false,
                        None,
                    )
                })
            }
            Msg::EmptyTrash => {
                w.menu = None;
                w.confirm = Some(vec![fsops::trash_path()]);
                Task::none()
            }
            Msg::CloseOpenWith => {
                w.open_with = None;
                Task::none()
            }
            Msg::Properties => {
                w.menu = None;
                let sel: Vec<Entry> = if w.selected.is_empty() {
                    Vec::new()
                } else {
                    w.selection().into_iter().cloned().collect()
                };
                let (props, dirs) = build_props(&w.path, &sel);
                let stop = props.stop.clone();
                w.props = Some(props);
                if dirs.is_empty() {
                    return Task::none();
                }
                let files_bytes: u64 = sel.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
                let files_n = sel.iter().filter(|e| !e.is_dir).count() as u64;
                Task::perform(
                    blocking(move || {
                        let mut t = (files_n, 0u64, files_bytes);
                        for d in &dirs {
                            let (f, dd, b) = fsops::dir_stats(d, &stop);
                            t.0 += f;
                            t.1 += dd;
                            t.2 += b;
                        }
                        t
                    }),
                    move |(f, d, b)| self_msg(id, Msg::PropsCounted(f, d, b)),
                )
            }
            Msg::PropsCounted(files, dirs, bytes) => {
                if let Some(p) = &mut w.props {
                    p.counting = false;
                    for (k, v) in p.rows.iter_mut() {
                        if k == "Size" {
                            *v = format!("{} ({} bytes)", fsops::human_size(bytes), group(bytes));
                        }
                        if k == "Contains" {
                            *v = format!(
                                "{} file{}, {} folder{}",
                                group(files),
                                plural(files as usize),
                                group(dirs),
                                plural(dirs as usize)
                            );
                        }
                    }
                }
                Task::none()
            }
            Msg::CloseProps => {
                if let Some(p) = w.props.take() {
                    p.stop.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                Task::none()
            }
            Msg::Clash(policy) => {
                let Some(p) = w.clash.take() else {
                    return Task::none();
                };
                self.run_transfer(id, p.srcs, p.dest, p.cut, policy)
            }
            Msg::CancelClash => {
                w.clash = None;
                Task::none()
            }
            Msg::DropHover(p) => {
                w.drop_place = p;
                Task::none()
            }
            Msg::CloseMenu => {
                w.menu = None;
                Task::none()
            }
        }
    }

    fn thumb_task(&self, e: Entry) -> Task<Message> {
        let look = self.privacy;
        let entry = Box::new(e.clone());
        Task::perform(thumbs::make(e, look), move |h| {
            Message::ThumbDone(entry.clone(), look, h)
        })
    }

    fn retry_thumbs(&mut self) {
        for p in self.thumb_failed.drain() {
            self.thumbs.remove(&p);
        }
    }

    fn quick_reload(&mut self, id: window::Id) -> Task<Message> {
        let entry = self
            .windows
            .get(&id)
            .and_then(|w| w.quick.as_ref())
            .map(|q| q.entry.clone());
        match entry {
            Some(e) => self.quick_show(id, e),
            None => Task::none(),
        }
    }

    fn quick_load(&mut self, id: window::Id) -> Task<Message> {
        let Some(w) = self.windows.get(&id) else {
            return Task::none();
        };
        let vi = w
            .cursor
            .filter(|&c| c < w.visible.len())
            .or_else(|| (0..w.visible.len()).find(|&v| w.is_selected(v)));
        let Some(vi) = vi else {
            return Task::none();
        };
        let e = w.entry(vi).clone();
        self.quick_show(id, e)
    }

    fn quick_show(&mut self, id: window::Id, e: Entry) -> Task<Message> {
        let look = self.privacy;
        let Some(w) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        w.quick_gen += 1;
        let generation = w.quick_gen;
        let cancel = Arc::new(AtomicBool::new(false));
        let picture = matches!(e.kind, Kind::Image | Kind::Video);
        let key = thumbs::key(&e);
        let hit = picture
            .then(|| recall(&mut self.previews, &key))
            .flatten()
            .map(QuickContent::Image);
        let done = hit.is_some();
        let thumb = self.thumbs.get(&e.path).cloned().flatten();
        let need_thumb = thumb.is_none();
        w.quick = Some(Quick {
            entry: e.clone(),
            content: hit,
            thumb,
            cancel: cancel.clone(),
        });
        if done {
            return Task::none();
        }
        if !picture {
            return Task::perform(blocking(move || quick_content(&e)), move |c| {
                self_msg(id, Msg::QuickLoaded(generation, key.clone(), look, c))
            });
        }
        let small = if need_thumb {
            let e = e.clone();
            Task::perform(blocking(move || thumbs::cached(&e, look)), move |h| {
                self_msg(id, Msg::QuickThumb(generation, h))
            })
        } else {
            Task::none()
        };
        let large = Task::perform(thumbs::preview(e, look, cancel), move |h| {
            let c = h.map_or(QuickContent::Nothing, QuickContent::Image);
            self_msg(id, Msg::QuickLoaded(generation, key.clone(), look, c))
        });
        Task::batch([small, large])
    }

    fn drag_out(&mut self, id: window::Id) {
        let surface = self.surfaces.iter().find(|(_, w)| **w == id);
        let (Some(dnd), Some((&surface, _)), Some(w)) =
            (&self.dnd, surface, self.windows.get_mut(&id))
        else {
            return;
        };
        let p = w.mouse;
        let outside = p.x < 0.0 || p.y < 0.0 || p.x > w.size.width || p.y > w.size.height;
        if !w.dragging_items() || !outside || fsops::is_trash(&w.path) {
            return;
        }
        let paths = w.selection_paths();
        let m = w.modifiers;
        if !paths.is_empty() && dnd.drag(surface, &paths, m.command(), m.shift()) {
            w.drag = None;
            w.drop_place = None;
            w.collapse_to = None;
            w.hovered = None;
        }
    }

    fn on_dnd(&mut self, event: dnd::Event) -> Task<Message> {
        for w in self.windows.values_mut() {
            w.dnd_over = None;
        }
        let scale = self.config.scale;
        let (surface, x, y, dropped) = match event {
            dnd::Event::Left => return Task::none(),
            dnd::Event::Over { surface, x, y } => (surface, x, y, None),
            dnd::Event::Dropped {
                surface,
                x,
                y,
                paths,
                copy,
                mv,
            } => (surface, x, y, Some((paths, copy, mv))),
        };
        let Some(&id) = self.surfaces.get(&surface) else {
            return Task::none();
        };
        let Some(w) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        w.mouse = Point::new(x / scale, y / scale);
        let p = w.mouse;
        if p.x < w.content_left() || p.y <= TOOLBAR_H || p.y > w.size.height - STATUS_H {
            return Task::none();
        }
        match dropped {
            Some((paths, copy, mv)) => self.drop_on(id, paths, copy, mv),
            None => {
                w.dnd_over = w.folder_at(p, &[]);
                Task::none()
            }
        }
    }

    fn drop_on(
        &mut self,
        id: window::Id,
        mut paths: Vec<PathBuf>,
        copy: bool,
        mv: bool,
    ) -> Task<Message> {
        let Some(w) = self.windows.get(&id) else {
            return Task::none();
        };
        let dest = w
            .folder_at(w.mouse, &paths)
            .map(|vi| w.entry(vi).path.clone())
            .unwrap_or_else(|| w.path.clone());
        if fsops::is_trash(&dest) {
            return Task::perform(blocking(move || fsops::trash(&paths)), move |r| {
                Message::OpDone(
                    id,
                    r.map(|n| format!("Deleted {n} item{} · Ctrl+Z to undo", plural(n))),
                    None,
                    false,
                    None,
                )
            });
        }
        let cut = !copy && (mv || fsops::same_device(&paths[0], &dest));
        if cut {
            paths.retain(|p| p.parent() != Some(dest.as_path()));
        }
        if paths.is_empty() {
            return Task::none();
        }
        self.start_transfer(id, paths, dest, cut)
    }

    fn start_transfer(
        &mut self,
        id: window::Id,
        srcs: Vec<PathBuf>,
        dest: PathBuf,
        cut: bool,
    ) -> Task<Message> {
        let names = fsops::clashes(&srcs, &dest);
        if !names.is_empty() {
            if let Some(w) = self.windows.get_mut(&id) {
                w.clash = Some(Pending {
                    srcs,
                    dest,
                    cut,
                    names,
                });
            }
            return Task::none();
        }
        self.run_transfer(id, srcs, dest, cut, fsops::Conflict::KeepBoth)
    }

    fn run_transfer(
        &mut self,
        id: window::Id,
        srcs: Vec<PathBuf>,
        dest: PathBuf,
        cut: bool,
        policy: fsops::Conflict,
    ) -> Task<Message> {
        if let Some(w) = self.windows.get_mut(&id) {
            w.status = None;
        }
        self.job_seq += 1;
        let job = self.job_seq;
        let progress = std::sync::Arc::new(fsops::Progress::default());
        self.jobs.push(Job {
            id: job,
            cut,
            count: srcs.len(),
            progress: progress.clone(),
        });
        Task::perform(
            blocking(move || {
                fsops::transfer(&srcs, &dest, cut, policy, &progress)
                    .map(|v| v.into_iter().map(|m| (m.from, m.to)).collect::<Vec<_>>())
            }),
            move |r| Message::JobDone(job, id, r, cut),
        )
    }

    fn navigate(&mut self, id: window::Id, p: PathBuf, push: bool) -> Task<Message> {
        self.retry_thumbs();
        let Some(w) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        if let Some(name) = p.to_str().and_then(|s| s.strip_prefix("\0rename:")) {
            w.pending_rename = Some(name.to_string());
            let made = w.path.join(name);
            self.undo.push(Undo::Created(made));
            return self.load(id);
        }
        if push && p != w.path {
            let cur = std::mem::replace(&mut w.path, p.clone());
            w.back.push(cur);
            w.forward.clear();
        }
        w.path = p;
        w.selected.clear();
        w.cursor = None;
        w.anchor = None;
        w.filter.clear();
        w.menu = None;
        w.rename = None;
        w.path_edit = None;
        w.status = None;
        w.mtime = None;
        let t = w.scroll_top();
        Task::batch([t, self.load(id)])
    }

    fn open_entry(&mut self, id: window::Id, e: &Entry) -> Task<Message> {
        if e.trash_id.is_some() {
            if let Some(w) = self.windows.get_mut(&id) {
                w.status = Some(("Restore it first to open it".into(), false));
            }
            return Task::none();
        }
        if e.is_dir {
            return self.navigate(id, e.path.clone(), true);
        }
        let p = e.path.clone();
        Task::perform(
            blocking(move || opener::open(&p).map_err(|e| e.to_string())),
            move |r| match r {
                Ok(()) => Message::Noop,
                Err(e) => Message::OpDone(id, Err(format!("Can't open: {e}")), None, false, None),
            },
        )
    }

    fn open_entry_detached(&mut self, e: &Entry) -> Task<Message> {
        if e.is_dir {
            return self.open_window(e.path.clone());
        }
        let p = e.path.clone();
        Task::perform(
            blocking(move || opener::open(&p).map_err(|e| e.to_string())),
            |_| Message::Noop,
        )
    }

    fn on_key(
        &mut self,
        id: window::Id,
        key: Key,
        m: Modifiers,
        txt: Option<String>,
        captured: bool,
    ) -> Task<Message> {
        let Some(w) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        w.modifiers = m;
        let wm = |msg: Msg| self_msg(id, msg);

        if let Key::Named(Named::Escape) = key {
            if w.quick.is_some() {
                w.quick = None;
            } else if w.confirm.is_some() {
                w.confirm = None;
            } else if w.clash.is_some() {
                w.clash = None;
            } else if w.open_with.is_some() {
                w.open_with = None;
            } else if w.props.is_some() {
                return self.update_win(id, Msg::CloseProps);
            } else if w.menu.is_some() {
                w.menu = None;
            } else if w.rename.is_some() {
                w.rename = None;
            } else if w.path_edit.is_some() {
                w.path_edit = None;
            } else if !w.filter.is_empty() {
                w.filter.clear();
                w.refilter();
            } else {
                w.selected.clear();
            }
            return Task::none();
        }
        if w.confirm.is_some() {
            if let Key::Named(Named::Enter) = key {
                return self.update_win(id, Msg::ConfirmDelete);
            }
            return Task::none();
        }
        if captured {
            return Task::none();
        }
        if w.quick.is_some() {
            match key.as_ref() {
                Key::Named(Named::Space) => {
                    w.quick = None;
                }
                Key::Named(Named::Enter) => {
                    w.quick = None;
                    return self.update_win(id, Msg::OpenSelection);
                }
                Key::Named(
                    Named::ArrowDown
                    | Named::ArrowUp
                    | Named::ArrowLeft
                    | Named::ArrowRight
                    | Named::Home
                    | Named::End,
                ) => {
                    let list = w.view == View::List;
                    let k = match key.as_ref() {
                        Key::Named(Named::ArrowLeft) if list => Key::Named(Named::ArrowUp),
                        Key::Named(Named::ArrowRight) if list => Key::Named(Named::ArrowDown),
                        _ => key.clone(),
                    };
                    let mv = self.move_cursor(id, k, Modifiers::default());
                    return Task::batch([mv, self.quick_load(id)]);
                }
                _ => {}
            }
            return Task::none();
        }

        let ctrl = m.command();
        let k = key.as_ref();
        let msg = match k {
            Key::Character(c) if ctrl => match c.to_ascii_lowercase().as_str() {
                "n" if m.shift() => Some(Msg::NewFolder),
                "n" => {
                    let p = w.path.clone();
                    return self.open_window(p);
                }
                "w" => return window::close(id),
                "q" => return iced::exit(),
                "l" => Some(Msg::PathEditStart),
                "f" => return operation::focus(w.ids.filter.clone()),
                "h" => Some(Msg::ToggleHidden),
                "a" => {
                    w.selected = w
                        .visible
                        .iter()
                        .map(|&i| w.entries[i].name.clone())
                        .collect();
                    return Task::none();
                }
                "c" if m.shift() => Some(Msg::CopyPath),
                "c" => Some(Msg::Copy),
                "x" => Some(Msg::Cut),
                "z" => return self.update(Message::Undo(id)),
                "v" => Some(Msg::Paste(w.path.clone())),
                "d" => Some(Msg::AddBookmark(w.path.clone())),
                "r" => Some(Msg::Refresh),
                "1" => Some(Msg::SetView(View::List)),
                "2" => Some(Msg::SetView(View::Grid)),
                "=" | "+" => Some(Msg::Zoom(1)),
                "-" | "_" => Some(Msg::Zoom(-1)),
                "0" => Some(Msg::Zoom(0)),
                "t" => Some(Msg::Terminal(w.path.clone())),
                _ => None,
            },
            Key::Named(Named::Space)
                if w.typeahead.0.is_empty()
                    || w.typeahead.1.elapsed() > Duration::from_millis(900) =>
            {
                Some(Msg::Quick)
            }
            Key::Named(Named::F2) => Some(Msg::RenameStart),
            Key::Named(Named::F5) => Some(Msg::Refresh),
            Key::Named(Named::Delete) if m.shift() => Some(Msg::AskDelete),
            Key::Named(Named::Delete) if fsops::is_trash(&w.path) => Some(Msg::AskDelete),
            Key::Named(Named::Delete) => Some(Msg::Trash),
            Key::Named(Named::Backspace) => Some(Msg::Back),
            Key::Named(Named::ArrowLeft) if m.alt() => Some(Msg::Back),
            Key::Named(Named::ArrowRight) if m.alt() => Some(Msg::Forward),
            Key::Named(Named::ArrowUp) if m.alt() => Some(Msg::Up),
            Key::Named(Named::Home) if m.alt() => Some(Msg::Home),
            Key::Named(Named::Enter) if m.alt() => Some(Msg::Properties),
            Key::Named(Named::Enter) => Some(Msg::OpenSelection),
            Key::Named(
                Named::ArrowDown | Named::ArrowUp | Named::ArrowLeft | Named::ArrowRight,
            )
            | Key::Named(Named::PageDown | Named::PageUp | Named::Home | Named::End) => {
                return self.move_cursor(id, key.clone(), m);
            }
            _ => None,
        };
        if let Some(msg) = msg {
            return self.update(wm(msg));
        }
        if !ctrl
            && !m.alt()
            && let Some(t) = txt.filter(|t| !t.chars().any(char::is_control) && !t.is_empty())
        {
            let w = self.windows.get_mut(&id).unwrap();
            if w.typeahead.1.elapsed() > Duration::from_millis(900) {
                w.typeahead.0.clear();
            }
            w.typeahead.0.push_str(&t.to_lowercase());
            w.typeahead.1 = Instant::now();
            let q = w.typeahead.0.clone();
            if let Some(vi) = w
                .visible
                .iter()
                .position(|&i| w.entries[i].lower.starts_with(&q))
            {
                w.select_only(vi);
                return w.reveal(vi);
            }
        }
        Task::none()
    }

    fn move_cursor(&mut self, id: window::Id, key: Key, m: Modifiers) -> Task<Message> {
        let Some(w) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        let n = w.visible.len();
        if n == 0 {
            return Task::none();
        }
        let grid = w.view == View::Grid;
        let cols = if grid { w.cols() } else { 1 };
        let page = match w.view {
            View::List => (w.content_h() / w.row_h()) as usize,
            View::Grid => (w.content_h() / w.tile_h()) as usize * cols,
        }
        .max(1);
        let cur = w.cursor.map(|c| c as isize);
        let last = n as isize - 1;
        let next = match key {
            Key::Named(Named::ArrowDown) => cur.map_or(0, |c| c + cols as isize),
            Key::Named(Named::ArrowUp) => cur.map_or(0, |c| c - cols as isize),
            Key::Named(Named::ArrowRight) if grid => cur.map_or(0, |c| c + 1),
            Key::Named(Named::ArrowLeft) if grid => cur.map_or(0, |c| c - 1),
            Key::Named(Named::ArrowRight | Named::ArrowLeft) => return Task::none(),
            Key::Named(Named::PageDown) => cur.map_or(0, |c| c + page as isize),
            Key::Named(Named::PageUp) => cur.map_or(0, |c| c - page as isize),
            Key::Named(Named::Home) => 0,
            Key::Named(Named::End) => last,
            _ => return Task::none(),
        }
        .clamp(0, last) as usize;
        if m.shift() {
            let a = w.anchor.unwrap_or(next);
            w.anchor = Some(a);
            w.select_range(a, next, false);
        } else if m.command() {
            w.cursor = Some(next);
        } else {
            w.select_only(next);
        }
        w.reveal(next)
    }

    fn view(&self, id: window::Id) -> Element<'_, Message> {
        let Some(w) = self.windows.get(&id) else {
            return space().into();
        };
        let sidebar: Element<'_, Message> = if w.sidebar_open {
            row![
                self.sidebar(id, w),
                rule::vertical(1).style(|_| rule::Style {
                    color: style::BORDER,
                    radius: 0.0.into(),
                    fill_mode: rule::FillMode::Full,
                    snap: true,
                })
            ]
            .into()
        } else {
            space().width(0).into()
        };
        let body = row![
            sidebar,
            column![
                self.toolbar(id, w),
                hline(),
                self.files(id, w),
                self.statusbar(w)
            ]
            .width(Fill),
        ]
        .height(Fill);

        let mut layers: Vec<Element<'_, Message>> = vec![body.into()];
        if w.dragging_items() {
            let n = w.selected.len();
            let target = w.drop_target();
            let first = w.selection().first().map(|e| e.path.clone());
            let verb = match (&target, first) {
                _ if w.modifiers.command() => "Copy",
                _ if w.modifiers.shift() => "Move",
                (Some(t), Some(f)) if !fsops::same_device(&f, t) => "Copy",
                _ => "Move",
            };
            let label = match target {
                Some(t) if fsops::is_trash(&t) => format!("Trash {n} item{}", plural(n)),
                Some(t) => format!("{verb} {n} item{} to {}", plural(n), display_name(&t)),
                None => format!("{n} item{}", plural(n)),
            };
            layers.push(
                pin(container(text(label).size(12))
                    .padding([4, 10])
                    .style(style::menu))
                .x(w.mouse.x + 14.0)
                .y(w.mouse.y + 12.0)
                .into(),
            );
        }
        if let Some((p, s)) = w.band() {
            layers.push(
                pin(container(space())
                    .width(s.width)
                    .height(s.height)
                    .style(style::band))
                .x(p.x)
                .y(p.y)
                .into(),
            );
        }
        if let Some(menu) = &w.menu {
            layers.push(self.menu(id, w, menu));
        }
        if let Some(paths) = &w.confirm {
            layers.push(confirm_dialog(id, paths));
        }
        if let Some(p) = &w.clash {
            layers.push(clash_dialog(id, p));
        }
        if let Some(p) = &w.props {
            layers.push(props_dialog(id, p));
        }
        if let (Some(ow), Some(list)) = (&w.open_with, &self.desktop_apps) {
            layers.push(open_with_dialog(id, ow, list));
        }
        if let Some(q) = &w.quick {
            layers.push(quick_view(id, q));
        }
        stack(layers).into()
    }

    fn sidebar<'a>(&'a self, id: window::Id, w: &'a Win) -> Element<'a, Message> {
        let mut col = column![].spacing(1).padding([10, 8]);
        let section = |col: iced::widget::Column<'a, Message>, title: &'a str| {
            col.push(
                container(text(title).size(11).color(style::MUTED)).padding(iced::Padding {
                    top: 12.0,
                    bottom: 4.0,
                    left: 10.0,
                    right: 0.0,
                }),
            )
        };
        col = section(col, "PLACES");
        for p in &self.places {
            col = col.push(place_button(id, w, &p.name, &p.path, p.icon, false));
        }
        col = col.push(place_button(
            id,
            w,
            "Trash",
            &fsops::trash_path(),
            PlaceIcon::Trash,
            false,
        ));
        col = section(col, "DEVICES");
        for p in &self.devices {
            col = col.push(place_button(id, w, &p.name, &p.path, p.icon, false));
        }
        if !self.bookmarks.is_empty() || !self.gtk_bookmarks.is_empty() {
            col = section(col, "BOOKMARKS");
            for b in &self.gtk_bookmarks {
                col = col.push(place_button(
                    id,
                    w,
                    &display_name(b),
                    b,
                    PlaceIcon::Bookmark,
                    false,
                ));
            }
            for b in &self.bookmarks {
                if self.gtk_bookmarks.contains(b) {
                    continue;
                }
                col = col.push(place_button(
                    id,
                    w,
                    &display_name(b),
                    b,
                    PlaceIcon::Bookmark,
                    true,
                ));
            }
        }
        container(scrollable(col).style(style::scroll).height(Fill))
            .width(SIDEBAR_W)
            .height(Fill)
            .style(style::sidebar)
            .into()
    }

    fn toolbar<'a>(&'a self, id: window::Id, w: &'a Win) -> Element<'a, Message> {
        let wm = move |m: Msg| self_msg(id, m);
        let room = w.size.width - w.content_left() - TOOL_GAPS;
        let slots = (((room - PATH_ROOM) / TOOL_STEP).max(0.0) as usize).clamp(4, 10);
        let mut nav = row![
            tool(
                &icons::SIDEBAR,
                if w.sidebar_open {
                    "Hide sidebar"
                } else {
                    "Show sidebar"
                },
                Some(wm(Msg::ToggleSidebar)),
                w.sidebar_open,
            ),
            tool(
                &icons::BACK,
                "Back (Alt+←)",
                (!w.back.is_empty()).then(|| wm(Msg::Back)),
                false
            ),
        ];
        if slots > 7 {
            nav = nav.push(tool(
                &icons::FORWARD,
                "Forward (Alt+→)",
                (!w.forward.is_empty()).then(|| wm(Msg::Forward)),
                false,
            ));
        }
        nav = nav.push(tool(
            &icons::UP,
            "Up (Alt+↑)",
            w.path.parent().map(|_| wm(Msg::Up)),
            false,
        ));
        if slots > 8 {
            nav = nav.push(tool(
                &icons::REFRESH,
                "Reload (F5)",
                Some(wm(Msg::Refresh)),
                false,
            ));
        }
        let nav = nav.spacing(2);

        let pathbar: Element<'a, Message> = match &w.path_edit {
            Some(s) => text_input("Type a path…", s)
                .id(w.ids.path.clone())
                .on_input(move |s| wm(Msg::PathEdit(s)))
                .on_submit(wm(Msg::PathSubmit))
                .padding([6, 10])
                .size(13)
                .style(style::input)
                .into(),
            None => breadcrumbs(id, &w.path),
        };

        let filter_input = text_input("Filter", &w.filter)
            .id(w.ids.filter.clone())
            .on_input(move |s| wm(Msg::Filter(s)))
            .padding(iced::Padding::from([6, 10]).left(34))
            .size(13)
            .width(((room - slots as f32 * TOOL_STEP) * 0.4).clamp(0.0, 190.0))
            .style(style::input);
        let magnifier = svg(icons::SEARCH.clone())
            .width(17)
            .height(17)
            .style(style::tint(style::MUTED));
        let filter = stack![
            filter_input,
            container(magnifier)
                .padding(iced::padding::left(10))
                .center_y(Fill)
        ];

        let mut right = row![tool(
            &icons::NEW_FOLDER,
            "New folder (Ctrl+Shift+N)",
            (!fsops::is_trash(&w.path)).then(|| wm(Msg::NewFolder)),
            false
        )];
        if slots > 6 {
            right = right.push(tool(
                if w.show_hidden {
                    &icons::EYE
                } else {
                    &icons::EYE_OFF
                },
                "Show hidden files (Ctrl+H)",
                Some(wm(Msg::ToggleHidden)),
                w.show_hidden,
            ));
        }
        if slots > 4 {
            right = right.push(tool(
                &icons::LIST,
                "List view (Ctrl+1)",
                Some(wm(Msg::ViewButton(View::List))),
                w.view == View::List,
            ));
        }
        if slots > 5 {
            right = right.push(tool(
                &icons::GRID,
                "Icon view (Ctrl+2)",
                Some(wm(Msg::ViewButton(View::Grid))),
                w.view == View::Grid,
            ));
        }
        if slots > 9 {
            right = right.push(tool(
                &icons::WINDOW,
                "New window (Ctrl+N)",
                Some(Message::NewWindow(w.path.clone())),
                false,
            ));
        }
        let right = right.spacing(2);
        let middle = row![container(pathbar).width(Fill), filter]
            .spacing(10)
            .align_y(Center);

        container(
            row![nav, container(middle).width(Fill).clip(true), right]
                .spacing(10)
                .align_y(Center),
        )
        .padding([0, 10])
        .height(TOOLBAR_H)
        .align_y(Center)
        .into()
    }

    fn files<'a>(&'a self, id: window::Id, w: &'a Win) -> Element<'a, Message> {
        let wm = move |m: Msg| self_msg(id, m);
        if let Some(e) = &w.error {
            return container(
                column![
                    text("Can't open this folder").size(16),
                    text(e.clone()).size(13).color(style::MUTED)
                ]
                .spacing(6)
                .align_x(Center),
            )
            .center(Fill)
            .into();
        }
        if w.loaded_once && w.visible.is_empty() {
            let msg = if !w.filter.is_empty() {
                "No matches"
            } else {
                "This folder is empty"
            };
            return mouse_area(container(text(msg).size(14).color(style::MUTED)).center(Fill))
                .on_press(wm(Msg::BgPress))
                .on_right_press(wm(Msg::BgMenu))
                .into();
        }

        let vh = w.content_h();
        let n = w.visible.len();
        let (content, header): (Element<'a, Message>, Option<Element<'a, Message>>) = match w.view {
            View::List => {
                let widths = w.list_widths();
                let first = ((w.scroll_y / w.row_h()).floor() as usize)
                    .saturating_sub(6)
                    .min(n);
                let last = (first + (vh / w.row_h()).ceil() as usize + 12).min(n);
                let mut col = column![space().height(first as f32 * w.row_h())];
                for vi in first..last {
                    col = col.push(self.list_row(id, w, vi, widths));
                }
                col = col.push(space().height((n - last) as f32 * w.row_h()));
                (
                    col.padding([0, PAD as u16]).into(),
                    Some(list_header(id, w, widths)),
                )
            }
            View::Grid => {
                let cols = w.cols();
                let rows = n.div_ceil(cols);
                let first = ((w.scroll_y / w.tile_h()).floor() as usize)
                    .saturating_sub(2)
                    .min(rows);
                let last = (first + (vh / w.tile_h()).ceil() as usize + 4).min(rows);
                let mut col = column![space().height(first as f32 * w.tile_h())];
                for r in first..last {
                    let mut line = row![];
                    for vi in r * cols..((r + 1) * cols).min(n) {
                        line = line.push(self.tile(id, w, vi));
                    }
                    col = col.push(line);
                }
                col = col.push(space().height((rows - last) as f32 * w.tile_h()));
                (col.padding([4, PAD as u16]).into(), None)
            }
        };

        let list = mouse_area(
            scrollable(content)
                .id(w.ids.files.clone())
                .on_scroll(move |vp| wm(Msg::Scrolled(vp)))
                .style(style::scroll)
                .height(Fill)
                .width(Fill),
        )
        .on_press(wm(Msg::BgPress))
        .on_right_press(wm(Msg::BgMenu));

        let zoom_layer: Element<'a, Message> = if w.modifiers.command() {
            mouse_area(space().width(Fill).height(Fill))
                .on_scroll(move |d| wm(Msg::ZoomWheel(d)))
                .into()
        } else {
            space().into()
        };
        let list: Element<'a, Message> = stack![list, zoom_layer].into();

        match header {
            Some(h) => column![h, list].height(Fill).into(),
            None => container(list).height(Fill).into(),
        }
    }

    fn is_cut(&self, p: &Path) -> bool {
        self.clip
            .as_ref()
            .is_some_and(|c| c.cut && c.paths.iter().any(|x| x == p))
    }

    fn list_row<'a>(
        &'a self,
        id: window::Id,
        w: &'a Win,
        vi: usize,
        widths: [f32; 4],
    ) -> Element<'a, Message> {
        let wm = move |m: Msg| self_msg(id, m);
        let e = w.entry(vi);
        let selected = w.is_selected(vi);
        let name: Element<'a, Message> = match &w.rename {
            Some((old, val)) if *old == e.name => text_input("", val)
                .id(w.ids.rename.clone())
                .on_input(move |s| wm(Msg::RenameInput(s)))
                .on_submit(wm(Msg::RenameSubmit))
                .padding([2, 6])
                .size(13.0 * w.text_z())
                .style(style::input)
                .into(),
            _ => text(&e.name)
                .size(13.0 * w.text_z())
                .wrapping(Wrapping::None)
                .into(),
        };
        let size = if e.is_dir {
            String::new()
        } else {
            fsops::human_size(e.size)
        };
        let cell = |value: String, width: f32, align: Alignment| {
            container(
                text(value)
                    .size(12.0 * w.text_z())
                    .color(style::MUTED)
                    .wrapping(Wrapping::None),
            )
            .width(width)
            .align_x(align)
            .clip(true)
        };
        let [name_width, size_width, modified_width, type_width] = widths;
        let r = row![
            container(self.pic(e, 20.0 * w.zoom, w.list_icon_w(), w.row_h() - 6.0))
                .width(w.list_icon_w())
                .center_x(w.list_icon_w()),
            container(name).width(name_width).clip(true),
            cell(size, size_width, Alignment::End),
        ]
        .push((modified_width > 0.0).then(|| {
            cell(
                fsops::human_time(e.modified),
                modified_width,
                Alignment::Start,
            )
        }))
        .push((type_width > 0.0).then(|| {
            let kind = if e.is_link {
                format!("{} (link)", e.kind.label())
            } else {
                e.kind.label().to_string()
            };
            cell(kind, type_width, Alignment::Start)
        }))
        .spacing(10)
        .align_y(Center)
        .padding([0, 8])
        .height(w.row_h());
        mouse_area(container(r).width(Fill).height(w.row_h()).style(style::row(
            selected || w.drop_hl(vi),
            w.hovered == Some(vi),
            self.is_cut(&e.path),
        )))
        .on_press(wm(Msg::Press(vi)))
        .on_double_click(wm(Msg::Activate(vi)))
        .on_right_press(wm(Msg::ItemMenu(vi)))
        .on_middle_press(wm(Msg::Middle(vi)))
        .on_enter(wm(Msg::Hover(vi)))
        .on_exit(wm(Msg::Unhover(vi)))
        .into()
    }

    fn pic<'a>(&'a self, e: &Entry, icon: f32, tw: f32, th: f32) -> Element<'a, Message> {
        match self.thumbs.get(&e.path) {
            Some(Some(h)) => image(h.clone())
                .width(tw)
                .height(th)
                .content_fit(iced::ContentFit::Contain)
                .into(),
            None if thumbs::supported(e) => {
                let entry = e.clone();
                sensor(file_icon(e, icon))
                    .key(e.path.clone())
                    .on_show(move |_| Message::NeedThumb(Box::new(entry.clone())))
                    .into()
            }
            _ => file_icon(e, icon),
        }
    }

    fn tile<'a>(&'a self, id: window::Id, w: &'a Win, vi: usize) -> Element<'a, Message> {
        let wm = move |m: Msg| self_msg(id, m);
        let e = w.entry(vi);
        let selected = w.is_selected(vi);
        let pic = self.pic(e, 52.0 * w.zoom, 96.0 * w.zoom, 66.0 * w.zoom);
        let name: Element<'a, Message> = match &w.rename {
            Some((old, val)) if *old == e.name => text_input("", val)
                .id(w.ids.rename.clone())
                .on_input(move |s| wm(Msg::RenameInput(s)))
                .on_submit(wm(Msg::RenameSubmit))
                .padding([2, 4])
                .size(12.0 * w.text_z())
                .style(style::input)
                .into(),
            _ => text(&e.name)
                .size(12.0 * w.text_z())
                .align_x(Center)
                .width(Fill)
                .wrapping(Wrapping::WordOrGlyph)
                .into(),
        };
        let body = column![
            container(pic)
                .height(66.0 * w.zoom)
                .width(Fill)
                .align_x(Center)
                .align_y(Alignment::End),
            container(name)
                .height(36.0 * w.text_z())
                .width(Fill)
                .clip(true),
        ]
        .spacing(6)
        .padding(6);
        mouse_area(
            container(body)
                .width(w.tile_w() - 6.0)
                .height(w.tile_h() - 6.0)
                .style(style::row(
                    selected || w.drop_hl(vi),
                    w.hovered == Some(vi),
                    self.is_cut(&e.path),
                )),
        )
        .on_press(wm(Msg::Press(vi)))
        .on_double_click(wm(Msg::Activate(vi)))
        .on_right_press(wm(Msg::ItemMenu(vi)))
        .on_middle_press(wm(Msg::Middle(vi)))
        .on_enter(wm(Msg::Hover(vi)))
        .on_exit(wm(Msg::Unhover(vi)))
        .into()
    }

    fn statusbar<'a>(&'a self, w: &'a Win) -> Element<'a, Message> {
        let sel = w.selection();
        let left = match sel.len() {
            0 => {
                let hidden = if w.show_hidden {
                    0
                } else {
                    w.entries.iter().filter(|e| e.hidden).count()
                };
                let mut s = format!("{} item{}", w.visible.len(), plural(w.visible.len()));
                if hidden > 0 {
                    s.push_str(&format!(" · {hidden} hidden"));
                }
                s
            }
            1 => {
                let e = sel[0];
                if e.is_dir {
                    format!(
                        "\"{}\" · folder · {}",
                        e.name,
                        fsops::human_time(e.modified)
                    )
                } else {
                    format!(
                        "\"{}\" · {} · {}",
                        e.name,
                        fsops::human_size(e.size),
                        fsops::human_time(e.modified)
                    )
                }
            }
            k => {
                let total: u64 = sel.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
                format!("{k} items selected · {}", fsops::human_size(total))
            }
        };
        let job: Element<'a, Message> = match self.jobs.first() {
            Some(j) => {
                use std::sync::atomic::Ordering::Relaxed;
                let total = j.progress.total.load(Relaxed).max(1);
                let done = j.progress.done.load(Relaxed).min(total);
                let items = j.progress.items.load(Relaxed);
                let verb = if j.cut { "Moving" } else { "Copying" };
                let more = if self.jobs.len() > 1 {
                    format!(" (+{} more)", self.jobs.len() - 1)
                } else {
                    String::new()
                };
                row![
                    text(format!(
                        "{verb} {} of {}{more} · {} / {}",
                        (items + 1).min(j.count),
                        j.count,
                        fsops::human_size(done),
                        fsops::human_size(total)
                    ))
                    .size(12)
                    .wrapping(Wrapping::None),
                    iced::widget::progress_bar(0.0..=1.0, done as f32 / total as f32)
                        .length(160)
                        .girth(6)
                        .style(style::progress),
                    button(text("Cancel").size(12))
                        .padding([2, 8])
                        .style(style::icon_button)
                        .on_press(Message::CancelJob(j.id)),
                ]
                .spacing(10)
                .align_y(Center)
                .into()
            }
            None => space().into(),
        };
        let status: Element<'a, Message> = match &w.status {
            Some((s, err)) => text(s.clone())
                .size(12)
                .color(if *err { style::DANGER } else { style::MUTED })
                .wrapping(Wrapping::None)
                .into(),
            None => space().into(),
        };
        container(
            row![
                text(left).size(12).wrapping(Wrapping::None).width(Fill),
                job,
                status
            ]
            .spacing(12)
            .align_y(Center),
        )
        .padding([0, 14])
        .height(STATUS_H)
        .width(Fill)
        .align_y(Center)
        .style(style::statusbar)
        .into()
    }

    fn menu<'a>(&'a self, id: window::Id, w: &'a Win, menu: &'a Menu) -> Element<'a, Message> {
        let wm = move |m: Msg| self_msg(id, m);
        let mut items: Vec<Element<'a, Message>> = Vec::new();
        let h = std::cell::Cell::new(10.0f32);
        let item = |items: &mut Vec<Element<'a, Message>>,
                    label: &'a str,
                    keys: &'a str,
                    msg: Option<Message>,
                    danger: bool| {
            h.set(h.get() + 30.0);
            items.push(menu_item(label, keys, msg, danger));
        };
        let sep = |items: &mut Vec<Element<'a, Message>>, h: &std::cell::Cell<f32>| {
            h.set(h.get() + 9.0);
            items.push(container(hline()).padding([4, 6]).into());
        };
        let paste_ok = self.clip.is_some();
        match &menu.target {
            MenuTarget::Items if fsops::is_trash(&w.path) => {
                item(&mut items, "Restore", "", Some(wm(Msg::Restore)), false);
                sep(&mut items, &h);
                item(
                    &mut items,
                    "Delete Permanently…",
                    "Delete",
                    Some(wm(Msg::AskDelete)),
                    true,
                );
                sep(&mut items, &h);
                item(
                    &mut items,
                    "Properties",
                    "Alt+Enter",
                    Some(wm(Msg::Properties)),
                    false,
                );
            }
            MenuTarget::Background if fsops::is_trash(&w.path) => {
                item(
                    &mut items,
                    "Empty Trash…",
                    "",
                    (!w.entries.is_empty()).then(|| wm(Msg::EmptyTrash)),
                    true,
                );
                item(&mut items, "Reload", "F5", Some(wm(Msg::Refresh)), false);
            }
            MenuTarget::Items => {
                let sel = w.selection();
                let one_dir = sel.len() == 1 && sel[0].is_dir;
                let any_dir = sel.iter().any(|e| e.is_dir);
                let dir_path = one_dir.then(|| sel[0].path.clone());
                item(
                    &mut items,
                    "Open",
                    "Enter",
                    Some(wm(Msg::OpenSelection)),
                    false,
                );
                if sel.len() == 1 && !sel[0].is_dir {
                    item(&mut items, "Open With…", "", Some(wm(Msg::OpenWith)), false);
                }
                if any_dir {
                    item(
                        &mut items,
                        "Open in New Window",
                        "Middle-click",
                        Some(wm(Msg::OpenNewWindows)),
                        false,
                    );
                }
                if let Some(p) = &dir_path {
                    item(
                        &mut items,
                        "Open Terminal Here",
                        "",
                        Some(wm(Msg::Terminal(p.clone()))),
                        false,
                    );
                }
                sep(&mut items, &h);
                item(&mut items, "Cut", "Ctrl+X", Some(wm(Msg::Cut)), false);
                item(&mut items, "Copy", "Ctrl+C", Some(wm(Msg::Copy)), false);
                if let Some(p) = &dir_path {
                    item(
                        &mut items,
                        "Paste Into Folder",
                        "",
                        paste_ok.then(|| wm(Msg::Paste(p.clone()))),
                        false,
                    );
                }
                sep(&mut items, &h);
                item(
                    &mut items,
                    "Rename…",
                    "F2",
                    (sel.len() == 1).then(|| wm(Msg::RenameStart)),
                    false,
                );
                item(
                    &mut items,
                    "Copy Path",
                    "Ctrl+Shift+C",
                    Some(wm(Msg::CopyPath)),
                    false,
                );
                if let Some(p) = &dir_path {
                    item(
                        &mut items,
                        "Add Bookmark",
                        "",
                        Some(wm(Msg::AddBookmark(p.clone()))),
                        false,
                    );
                }
                sep(&mut items, &h);
                item(&mut items, "Delete", "Delete", Some(wm(Msg::Trash)), true);
                sep(&mut items, &h);
                item(
                    &mut items,
                    "New Folder",
                    "Ctrl+Shift+N",
                    Some(wm(Msg::NewFolder)),
                    false,
                );
                item(
                    &mut items,
                    "Properties",
                    "Alt+Enter",
                    Some(wm(Msg::Properties)),
                    false,
                );
            }
            MenuTarget::Background => {
                item(
                    &mut items,
                    "New Folder",
                    "Ctrl+Shift+N",
                    Some(wm(Msg::NewFolder)),
                    false,
                );
                item(
                    &mut items,
                    "Paste",
                    "Ctrl+V",
                    paste_ok.then(|| wm(Msg::Paste(w.path.clone()))),
                    false,
                );
                sep(&mut items, &h);
                item(
                    &mut items,
                    "Open Terminal Here",
                    "Ctrl+T",
                    Some(wm(Msg::Terminal(w.path.clone()))),
                    false,
                );
                item(
                    &mut items,
                    "Open in New Window",
                    "Ctrl+N",
                    Some(Message::NewWindow(w.path.clone())),
                    false,
                );
                sep(&mut items, &h);
                item(
                    &mut items,
                    if w.show_hidden {
                        "Hide Hidden Files"
                    } else {
                        "Show Hidden Files"
                    },
                    "Ctrl+H",
                    Some(wm(Msg::ToggleHidden)),
                    false,
                );
                item(
                    &mut items,
                    "Copy Path",
                    "Ctrl+Shift+C",
                    Some(wm(Msg::CopyPath)),
                    false,
                );
                item(
                    &mut items,
                    "Add Bookmark",
                    "Ctrl+D",
                    Some(wm(Msg::AddBookmark(w.path.clone()))),
                    false,
                );
                item(&mut items, "Reload", "F5", Some(wm(Msg::Refresh)), false);
                item(
                    &mut items,
                    "Properties",
                    "Alt+Enter",
                    Some(wm(Msg::Properties)),
                    false,
                );
            }
            MenuTarget::Place(p, own) => {
                item(
                    &mut items,
                    "Open",
                    "",
                    Some(wm(Msg::Navigate(p.clone()))),
                    false,
                );
                item(
                    &mut items,
                    "Open in New Window",
                    "Middle-click",
                    Some(Message::NewWindow(p.clone())),
                    false,
                );
                item(
                    &mut items,
                    "Open Terminal Here",
                    "",
                    Some(wm(Msg::Terminal(p.clone()))),
                    false,
                );
                item(
                    &mut items,
                    "Paste Here",
                    "",
                    paste_ok.then(|| wm(Msg::Paste(p.clone()))),
                    false,
                );
                if *own {
                    sep(&mut items, &h);
                    item(
                        &mut items,
                        "Remove Bookmark",
                        "",
                        Some(wm(Msg::RemoveBookmark(p.clone()))),
                        true,
                    );
                }
            }
        }
        let x = menu.pos.x.min(w.size.width - MENU_W - 6.0).max(4.0);
        let h = h.get();
        let y = if menu.pos.y + h > w.size.height - 6.0 {
            (menu.pos.y - h).max(4.0)
        } else {
            menu.pos.y
        };
        let panel = container(column(items).spacing(1))
            .padding(5)
            .width(MENU_W)
            .style(style::menu);
        stack![
            mouse_area(container(space()).width(Fill).height(Fill))
                .on_press(wm(Msg::CloseMenu))
                .on_right_press(wm(Msg::CloseMenu)),
            pin(opaque(panel)).x(x).y(y),
        ]
        .into()
    }
}

fn self_msg(id: window::Id, m: Msg) -> Message {
    Message::W(id, m)
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn on_event(ev: Event, status: event::Status, id: window::Id) -> Option<Message> {
    match ev {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            modifiers,
            text,
            ..
        }) => Some(Message::Key(
            id,
            key,
            modifiers,
            text.map(|t| t.to_string()),
            status == event::Status::Captured,
        )),
        Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => Some(Message::Mods(id, m)),
        Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Message::Cursor(id, position)),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
            Some(Message::MouseDown(id))
        }
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            Some(Message::MouseUp(id))
        }
        Event::Window(window::Event::Unfocused) => Some(Message::Unfocused(id)),
        Event::Window(window::Event::Resized(size)) => Some(Message::Resized(id, size)),
        Event::Window(window::Event::FileDropped(p)) => Some(Message::Dropped(id, p)),
        _ => None,
    }
}

fn hline<'a>() -> Element<'a, Message> {
    rule::horizontal(1)
        .style(|_| rule::Style {
            color: style::BORDER,
            radius: 0.0.into(),
            fill_mode: rule::FillMode::Full,
            snap: true,
        })
        .into()
}

fn file_icon<'a>(e: &Entry, size: f32) -> Element<'a, Message> {
    let h = if e.kind == Kind::Folder {
        icons::FOLDER.clone()
    } else {
        icons::FILE.clone()
    };
    svg(h)
        .width(size)
        .height(size)
        .style(style::tint(style::kind_color(e.kind)))
        .into()
}

fn tool<'a>(
    icon: &'static std::sync::LazyLock<svg::Handle>,
    tip: &'a str,
    msg: Option<Message>,
    on: bool,
) -> Element<'a, Message> {
    let color = if msg.is_some() {
        style::TEXT
    } else {
        iced::Color {
            a: 0.3,
            ..style::MUTED
        }
    };
    let b = button(
        svg((**icon).clone())
            .width(18)
            .height(18)
            .style(style::tint(color)),
    )
    .padding(7)
    .style(style::toggle_button(on))
    .on_press_maybe(msg);
    tooltip(
        b,
        container(text(tip).size(12))
            .padding([4, 8])
            .style(style::menu),
        tooltip::Position::Bottom,
    )
    .gap(4)
    .into()
}

fn breadcrumbs<'a>(id: window::Id, path: &Path) -> Element<'a, Message> {
    let mut parts: Vec<PathBuf> = if fsops::is_trash(path) {
        vec![path.to_path_buf()]
    } else {
        path.ancestors().map(Path::to_path_buf).collect()
    };
    parts.reverse();
    let n = parts.len();
    let mut r = row![].spacing(0).align_y(Center);
    for (i, p) in parts.into_iter().enumerate() {
        let label = if p.parent().is_none() {
            p.display().to_string()
        } else {
            display_name(&p)
        };
        let last = i + 1 == n;
        let b = button(text(label).size(13).wrapping(Wrapping::None))
            .padding([4, 8])
            .style(style::place(last))
            .on_press(self_msg(id, Msg::Navigate(p.clone())));
        let b = mouse_area(b)
            .on_middle_press(Message::NewWindow(p.clone()))
            .on_enter(self_msg(id, Msg::DropHover(Some(p))))
            .on_exit(self_msg(id, Msg::DropHover(None)));
        r = r.push(b);
        if !last && i > 0 {
            r = r.push(text("/").size(13).color(style::MUTED));
        }
    }
    let crumbs = scrollable(r)
        .direction(Direction::Horizontal(
            Scrollbar::new().width(0).scroller_width(0),
        ))
        .anchor_right()
        .width(Fill);
    mouse_area(container(crumbs).padding([2, 4]).width(Fill).style(|_| {
        iced::widget::container::Style {
            background: Some(style::SURFACE.into()),
            border: iced::Border {
                radius: 7.0.into(),
                width: 1.0,
                color: style::BORDER,
            },
            ..Default::default()
        }
    }))
    .on_double_click(self_msg(id, Msg::PathEditStart))
    .on_right_press(self_msg(id, Msg::PathEditStart))
    .into()
}

fn list_header<'a>(id: window::Id, w: &'a Win, widths: [f32; 4]) -> Element<'a, Message> {
    let col = |label: &'a str, key: SortKey, right: bool| -> Element<'a, Message> {
        let mut r = row![text(label).size(12)].spacing(4).align_y(Center);
        if w.sort == key {
            let ic = if w.asc {
                &icons::CHEV_UP
            } else {
                &icons::CHEV_DOWN
            };
            r = r.push(
                svg((**ic).clone())
                    .width(12)
                    .height(12)
                    .style(style::tint(style::MUTED)),
            );
        }
        let c = container(r).width(Fill).align_x(if right {
            Alignment::End
        } else {
            Alignment::Start
        });
        let sort = button(c.clip(true))
            .padding(0)
            .width(widths[key as usize])
            .style(style::header_button)
            .on_press(self_msg(id, Msg::SortBy(key)));
        let divider = mouse_area(
            container(container(rule::vertical(1)).height(14))
                .center_x(10)
                .center_y(HEADER_H),
        )
        .interaction(mouse::Interaction::ResizingHorizontally)
        .on_press(self_msg(id, Msg::ResizeColumn(key)));
        row![sort, divider].align_y(Center).into()
    };
    row![
        space().width(w.list_icon_w() + 10.0),
        col("Name", SortKey::Name, false),
        col("Size", SortKey::Size, true),
    ]
    .push((widths[2] > 0.0).then(|| col("Modified", SortKey::Modified, false)))
    .push((widths[3] > 0.0).then(|| col("Type", SortKey::Kind, false)))
    .padding([0, 8 + PAD as u16])
    .height(HEADER_H)
    .align_y(Center)
    .into()
}

fn place_button<'a>(
    id: window::Id,
    w: &Win,
    name: &str,
    path: &Path,
    icon: PlaceIcon,
    own: bool,
) -> Element<'a, Message> {
    let h = match icon {
        PlaceIcon::Home => &icons::P_HOME,
        PlaceIcon::Desktop => &icons::P_DESKTOP,
        PlaceIcon::Documents => &icons::P_DOCS,
        PlaceIcon::Downloads => &icons::P_DOWNLOADS,
        PlaceIcon::Music => &icons::P_MUSIC,
        PlaceIcon::Pictures => &icons::P_PICTURES,
        PlaceIcon::Videos => &icons::P_VIDEOS,
        PlaceIcon::Drive => &icons::P_DRIVE,
        PlaceIcon::Bookmark => &icons::P_BOOKMARK,
        PlaceIcon::Trash => &icons::P_TRASH,
    };
    let active = w.path == path;
    let b = button(
        row![
            svg((**h).clone())
                .width(16)
                .height(16)
                .style(style::tint(if active {
                    style::ACCENT
                } else {
                    style::MUTED
                })),
            text(name.to_string()).size(13).wrapping(Wrapping::None),
        ]
        .spacing(10)
        .align_y(Center),
    )
    .width(Fill)
    .padding([6, 10])
    .style(style::place(active))
    .on_press(self_msg(id, Msg::Navigate(path.to_path_buf())));
    mouse_area(b)
        .on_middle_press(Message::NewWindow(path.to_path_buf()))
        .on_right_press(self_msg(id, Msg::PlaceMenu(path.to_path_buf(), own)))
        .on_enter(self_msg(id, Msg::DropHover(Some(path.to_path_buf()))))
        .on_exit(self_msg(id, Msg::DropHover(None)))
        .into()
}

fn menu_item<'a>(
    label: &'a str,
    keys: &'a str,
    msg: Option<Message>,
    danger: bool,
) -> Element<'a, Message> {
    button(
        row![
            text(label).size(13).width(Fill),
            text(keys).size(11).color(style::MUTED),
        ]
        .align_y(Center),
    )
    .width(Fill)
    .padding([6, 10])
    .style(style::menu_item(danger))
    .on_press_maybe(msg)
    .into()
}

fn confirm_dialog<'a>(id: window::Id, paths: &[PathBuf]) -> Element<'a, Message> {
    let what = if paths.len() == 1 && fsops::is_trash(&paths[0]) {
        "everything in the Trash".to_string()
    } else if paths.len() == 1 {
        format!("\"{}\"", display_name(&paths[0]))
    } else {
        format!("{} items", paths.len())
    };
    let dialog = container(
        column![
            text(format!("Delete {what} permanently?")).size(16),
            text("This can't be undone. Use Move to Trash to keep a way back.")
                .size(13)
                .color(style::MUTED),
            row![
                space().width(Fill),
                button(text("Cancel").size(13))
                    .padding([7, 14])
                    .style(style::icon_button)
                    .on_press(self_msg(id, Msg::CancelConfirm)),
                button(text("Delete").size(13))
                    .padding([7, 14])
                    .style(style::danger_button)
                    .on_press(self_msg(id, Msg::ConfirmDelete)),
            ]
            .spacing(8),
        ]
        .spacing(12),
    )
    .padding(20)
    .width(400)
    .style(style::menu);
    opaque(
        mouse_area(center(opaque(dialog)).style(style::modal_backdrop))
            .on_press(self_msg(id, Msg::CancelConfirm)),
    )
}

fn select_stem(id: Id, name: &str) -> Task<Message> {
    match name.rfind('.') {
        Some(i) if i > 0 => operation::select_range(id, 0, name[..i].chars().count()),
        _ => operation::select_all(id),
    }
}

fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => p,
    }
}

fn undo(u: Undo) -> Result<String, String> {
    match u {
        Undo::Rename(from, to) => {
            fsops::move_back(&to, &from)?;
            Ok(format!("Undid rename of {}", display_name(&from)))
        }
        Undo::Transfer(true, moved) => {
            for (from, to) in moved.iter().rev() {
                fsops::move_back(to, from)?;
            }
            Ok(format!(
                "Moved {} item{} back",
                moved.len(),
                plural(moved.len())
            ))
        }
        Undo::Transfer(false, moved) => {
            let made: Vec<PathBuf> = moved.into_iter().map(|(_, to)| to).collect();
            fsops::trash(&made)?;
            Ok(format!(
                "Moved {} copied item{} to Trash",
                made.len(),
                plural(made.len())
            ))
        }
        Undo::Trash(paths) => restore_from_trash(&paths),
        Undo::Created(p) => {
            std::fs::remove_dir(&p)
                .map_err(|_| "The new folder isn't empty any more".to_string())?;
            Ok(format!("Removed {}", display_name(&p)))
        }
    }
}

fn restore_from_trash(paths: &[PathBuf]) -> Result<String, String> {
    let mut best: HashMap<PathBuf, Entry> = HashMap::new();
    for e in fsops::list_trash()? {
        if paths.contains(&e.path) && best.get(&e.path).is_none_or(|b| b.modified < e.modified) {
            best.insert(e.path.clone(), e);
        }
    }
    let ids: Vec<std::ffi::OsString> = best.into_values().filter_map(|e| e.trash_id).collect();
    if ids.is_empty() {
        return Err("Those items are no longer in the Trash".into());
    }
    let n = fsops::restore(&ids)?;
    Ok(format!("Restored {n} item{}", plural(n)))
}

fn clash_dialog<'a>(id: window::Id, p: &Pending) -> Element<'a, Message> {
    let n = p.names.len();
    let mut list = p
        .names
        .iter()
        .take(4)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if n > 4 {
        list.push_str(&format!(" and {} more", n - 4));
    }
    let wm = move |m: Msg| self_msg(id, m);
    let dialog = container(
        column![
            text(if n == 1 {
                format!(
                    "\"{}\" already exists in {}",
                    p.names[0],
                    display_name(&p.dest)
                )
            } else {
                format!("{n} items already exist in {}", display_name(&p.dest))
            })
            .size(16),
            text(list).size(13).color(style::MUTED),
            row![
                button(text("Cancel").size(13))
                    .padding([7, 14])
                    .style(style::icon_button)
                    .on_press(wm(Msg::CancelClash)),
                space().width(Fill),
                button(text("Skip").size(13))
                    .padding([7, 14])
                    .style(style::icon_button)
                    .on_press(wm(Msg::Clash(fsops::Conflict::Skip))),
                button(text("Keep Both").size(13))
                    .padding([7, 14])
                    .style(style::accent_button)
                    .on_press(wm(Msg::Clash(fsops::Conflict::KeepBoth))),
                button(text("Replace").size(13))
                    .padding([7, 14])
                    .style(style::danger_button)
                    .on_press(wm(Msg::Clash(fsops::Conflict::Replace))),
            ]
            .spacing(8),
        ]
        .spacing(12),
    )
    .padding(20)
    .width(460)
    .style(style::menu);
    opaque(
        mouse_area(center(opaque(dialog)).style(style::modal_backdrop))
            .on_press(wm(Msg::CancelClash)),
    )
}

fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn when(t: std::io::Result<SystemTime>) -> String {
    match t {
        Ok(t) => {
            let dt: chrono::DateTime<chrono::Local> = t.into();
            dt.format("%d %b %Y %H:%M:%S").to_string()
        }
        Err(_) => "Unknown".into(),
    }
}

fn build_props(dir: &Path, sel: &[Entry]) -> (Props, Vec<PathBuf>) {
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut dirs = Vec::new();
    let title;
    match sel {
        [] | [_] => {
            let path = sel
                .first()
                .map(|e| e.path.clone())
                .unwrap_or_else(|| dir.to_path_buf());
            title = display_name(&path);
            let lmd = std::fs::symlink_metadata(&path);
            let md = std::fs::metadata(&path);
            let is_dir = md.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            let kind = fsops::kind_of(&title, is_dir);
            rows.push(("Type".into(), kind.label().into()));
            rows.push((
                "Location".into(),
                path.parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "/".into()),
            ));
            if let Ok(l) = &lmd
                && l.file_type().is_symlink()
            {
                let target = std::fs::read_link(&path)
                    .map(|t| t.display().to_string())
                    .unwrap_or_default();
                rows.push(("Link to".into(), target));
            }
            if is_dir {
                rows.push(("Size".into(), "Counting…".into()));
                rows.push(("Contains".into(), "Counting…".into()));
                dirs.push(path.clone());
            } else if let Ok(m) = &md {
                rows.push((
                    "Size".into(),
                    format!("{} ({} bytes)", fsops::human_size(m.len()), group(m.len())),
                ));
            }
            if let Ok(m) = &md {
                rows.push(("Modified".into(), when(m.modified())));
                rows.push(("Accessed".into(), when(m.accessed())));
                if let Ok(c) = m.created() {
                    rows.push(("Created".into(), when(Ok(c))));
                }
                rows.push(("Permissions".into(), fsops::mode_string(m)));
            }
        }
        many => {
            title = format!("{} items", many.len());
            let files: Vec<&Entry> = many.iter().filter(|e| !e.is_dir).collect();
            let folders: Vec<&Entry> = many.iter().filter(|e| e.is_dir).collect();
            rows.push((
                "Selected".into(),
                format!(
                    "{} file{}, {} folder{}",
                    files.len(),
                    plural(files.len()),
                    folders.len(),
                    plural(folders.len())
                ),
            ));
            rows.push(("Location".into(), dir.display().to_string()));
            if folders.is_empty() {
                let b: u64 = files.iter().map(|e| e.size).sum();
                rows.push((
                    "Size".into(),
                    format!("{} ({} bytes)", fsops::human_size(b), group(b)),
                ));
            } else {
                rows.push(("Size".into(), "Counting…".into()));
                rows.push(("Contains".into(), "Counting…".into()));
                dirs.extend(folders.iter().map(|e| e.path.clone()));
            }
        }
    }
    let counting = !dirs.is_empty();
    (
        Props {
            title,
            rows,
            counting,
            stop,
        },
        dirs,
    )
}

fn props_dialog<'a>(id: window::Id, p: &Props) -> Element<'a, Message> {
    let mut grid = column![].spacing(8);
    for (k, v) in &p.rows {
        grid = grid.push(
            row![
                text(k.clone()).size(13).color(style::MUTED).width(110),
                text(v.clone()).size(13).width(Fill),
            ]
            .spacing(12),
        );
    }
    let wm = move |m: Msg| self_msg(id, m);
    let dialog = container(
        column![
            text(p.title.clone()).size(17),
            grid,
            row![
                text(if p.counting { "Counting…" } else { "" })
                    .size(12)
                    .color(style::MUTED),
                space().width(Fill),
                button(text("Close").size(13))
                    .padding([7, 14])
                    .style(style::accent_button)
                    .on_press(wm(Msg::CloseProps)),
            ]
            .align_y(Center),
        ]
        .spacing(16),
    )
    .padding(22)
    .width(480)
    .style(style::menu);
    opaque(
        mouse_area(center(opaque(dialog)).style(style::modal_backdrop))
            .on_press(wm(Msg::CloseProps)),
    )
}

fn open_with_dialog<'a>(
    id: window::Id,
    ow: &OpenWith,
    list: &[apps::DesktopApp],
) -> Element<'a, Message> {
    let wm = move |m: Msg| self_msg(id, m);
    let app_button = |i: usize| -> Element<'a, Message> {
        button(text(list[i].name.clone()).size(13).wrapping(Wrapping::None))
            .width(Fill)
            .padding([7, 10])
            .style(style::menu_item(false))
            .on_press(wm(Msg::OpenWithApp(i)))
            .into()
    };
    let mut col = column![].spacing(1);
    if !ow.rec.is_empty() {
        col = col.push(text("Recommended").size(11).color(style::MUTED));
        for &i in &ow.rec {
            col = col.push(app_button(i));
        }
    }
    if ow.all {
        col = col.push(
            container(text("All apps").size(11).color(style::MUTED)).padding(iced::Padding {
                top: 10.0,
                ..Default::default()
            }),
        );
        for &i in &ow.others {
            col = col.push(app_button(i));
        }
    }
    let footer = row![
        button(text("Show All Apps").size(13))
            .padding([7, 14])
            .style(style::icon_button)
            .on_press_maybe((!ow.all).then(|| wm(Msg::OpenWithAll))),
        space().width(Fill),
        button(text("Cancel").size(13))
            .padding([7, 14])
            .style(style::icon_button)
            .on_press(wm(Msg::CloseOpenWith)),
    ]
    .align_y(Center);
    let dialog = container(
        column![
            text(format!("Open \"{}\" with", display_name(&ow.path))).size(16),
            text(ow.mime.clone()).size(12).color(style::MUTED),
            container(scrollable(col).style(style::scroll)).max_height(380),
            footer,
        ]
        .spacing(12),
    )
    .padding(20)
    .width(440)
    .style(style::menu);
    opaque(
        mouse_area(center(opaque(dialog)).style(style::modal_backdrop))
            .on_press(wm(Msg::CloseOpenWith)),
    )
}

fn recall(previews: &mut Vec<(String, image::Handle)>, key: &str) -> Option<image::Handle> {
    let i = previews.iter().position(|(k, _)| k == key)?;
    let hit = previews.remove(i);
    let h = hit.1.clone();
    previews.push(hit);
    Some(h)
}

fn remember(previews: &mut Vec<(String, image::Handle)>, key: String, h: image::Handle) {
    previews.retain(|(k, _)| *k != key);
    previews.push((key, h));
    let mut total: usize = previews.iter().map(|(_, h)| pixel_bytes(h)).sum();
    while total > PREVIEW_MEMORY && previews.len() > 1 {
        total -= pixel_bytes(&previews.remove(0).1);
    }
}

fn pixel_bytes(h: &image::Handle) -> usize {
    match h {
        image::Handle::Rgba { pixels, .. } => pixels.len(),
        _ => 0,
    }
}

fn quick_content(e: &Entry) -> QuickContent {
    match e.kind {
        Kind::Folder => QuickContent::Nothing,
        _ => {
            if e.size > 4 << 20 && !matches!(e.kind, Kind::Text | Kind::Code) {
                return QuickContent::Nothing;
            }
            let Ok(mut f) = std::fs::File::open(&e.path) else {
                return QuickContent::Nothing;
            };
            let mut buf = vec![0u8; 256 * 1024];
            let n = std::io::Read::read(&mut f, &mut buf).unwrap_or(0);
            buf.truncate(n);
            if n == 0 || buf.iter().take(8192).any(|&b| b == 0) {
                return QuickContent::Nothing;
            }
            let s = String::from_utf8_lossy(&buf);
            let mut out: String = s.lines().take(600).collect::<Vec<_>>().join("\n");
            if n == buf.capacity() || s.lines().count() > 600 {
                out.push_str("\n…");
            }
            QuickContent::Text(out)
        }
    }
}

fn quick_view<'a>(id: window::Id, q: &'a Quick) -> Element<'a, Message> {
    let e = &q.entry;
    let wm = move |m: Msg| self_msg(id, m);
    let info = if e.is_dir {
        format!("Folder · {}", fsops::human_time(e.modified))
    } else {
        format!(
            "{} · {} · {}",
            e.kind.label(),
            fsops::human_size(e.size),
            fsops::human_time(e.modified)
        )
    };
    let header = row![
        column![
            text(e.name.clone()).size(16).wrapping(Wrapping::None),
            text(info).size(12).color(style::MUTED),
        ]
        .spacing(2)
        .width(Fill),
        text("Space or Esc to close · arrows for next")
            .size(12)
            .color(style::MUTED),
    ]
    .align_y(Center)
    .spacing(16);
    let shown = match (&q.content, &q.thumb) {
        (Some(QuickContent::Image(h)), _) => Some(h),
        (None | Some(QuickContent::Nothing), Some(h)) => Some(h),
        _ => None,
    };
    let body: Element<'a, Message> = match (shown, &q.content) {
        (Some(h), _) => image(h.clone())
            .content_fit(iced::ContentFit::Contain)
            .width(Fill)
            .height(Fill)
            .into(),
        (None, None) => center(text("Loading…").size(14).color(style::MUTED)).into(),
        (None, Some(QuickContent::Text(s))) => container(
            scrollable(
                container(text(s.clone()).size(13).font(iced::Font::MONOSPACE))
                    .padding(16)
                    .width(Fill),
            )
            .style(style::scroll)
            .height(Fill),
        )
        .style(|_| iced::widget::container::Style {
            background: Some(style::BG.into()),
            border: iced::Border {
                radius: 8.0.into(),
                width: 1.0,
                color: style::BORDER,
            },
            ..Default::default()
        })
        .into(),
        (None, Some(_)) => center(
            column![file_icon(e, 128.0), text(e.name.clone()).size(15)]
                .spacing(14)
                .align_x(Center),
        )
        .into(),
    };
    let panel = container(column![header, body].spacing(16))
        .padding(22)
        .width(Fill)
        .height(Fill)
        .style(style::menu);
    opaque(
        mouse_area(
            container(opaque(panel))
                .padding(40)
                .width(Fill)
                .height(Fill)
                .style(style::modal_backdrop),
        )
        .on_press(wm(Msg::Quick)),
    )
}
