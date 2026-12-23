//! libghostty-vt with what a window needs around it, and no GTK: bytes go in,
//! and out come frames to draw, answers for the program and events.

use crate::boxes;
use crate::links;
use crate::palettes::{Colors, rgb};
use crate::pty::Size;
use libghostty_vt::alloc::{Allocator, Bytes};
use libghostty_vt::color::{Palette, PaletteIndex, Rgb};
use libghostty_vt::effect::{self, ClipboardLocation, ClipboardMime, DeviceAttributeFeature, ProgressState};
use libghostty_vt::error::{Error, Result};
use libghostty_vt::fmt::{Format, Formatter};
use libghostty_vt::key::{self, Mods};
use libghostty_vt::kitty::graphics::ImageFormat;
use libghostty_vt::mode::Mode;
use libghostty_vt::mouse;
use libghostty_vt::paste;
use libghostty_vt::point::{Coordinate, Point, Space};
use libghostty_vt::render::{CellIterator, Dirty, ImageIterator, ImageLayer, ImageProtocol, Overscan, RenderState, RowId, RowIterator};
use libghostty_vt::report::{ColorScheme, SizeReportSize};
use libghostty_vt::screen::{CellWide, Screen};
use libghostty_vt::search::{MatchBuffer, Search, Status};
use libghostty_vt::selection::Selection;
use libghostty_vt::selection::gesture::{Autoscroll, AutoscrollTickEvent, DragEvent, Geometry, Gesture, PressEvent, ReleaseEvent};
use libghostty_vt::style::{StyleColor, Underline};
use libghostty_vt::sys::{DecodePng, DecodedImage, PNG_DECODER};
use libghostty_vt::terminal::{CursorStyle, ScrollViewport, Scrollbar, Terminal};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub use libghostty_vt::mouse::Shape as Pointer;

/// A program that asks to hold the picture gets this long.
const HOLD: Duration = Duration::from_secs(1);

/// What the program wants from the window around it.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Title(String),
    Bell,
    /// put this on the clipboard, or on the primary one
    Copy { primary: bool, text: String },
    Notify { title: String, body: String },
    /// none: no longer busy; -1: busy for an unknown time
    Progress(Option<i32>),
}

/// How a piece of text looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub color: Rgb,
    pub bold: bool,
    pub italic: bool,
    pub underline: Underline,
    pub underline_color: Option<Rgb>,
    pub strike: bool,
    pub overline: bool,
}

/// Text that is drawn in one go, from column `x` over `cols` columns.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub x: u16,
    pub cols: u16,
    pub text: String,
    pub look: Look,
    /// one character a column; otherwise one character for all of it
    pub narrow: bool,
}

impl Run {
    /// A character that we draw ourselves.
    pub fn shape(&self) -> Option<char> {
        let mut chars = self.text.chars();
        chars.next().filter(|c| chars.next().is_none() && boxes::ours(*c))
    }
}

#[derive(Clone, Debug)]
pub struct Line {
    pub id: RowId,
    /// 0 is the top of the window; the line below the last may be there too
    pub y: i32,
    /// other than before: draw it again
    pub version: u64,
    pub runs: Vec<Run>,
    /// from, up to, colour
    pub backs: Vec<(u16, u16, Rgb)>,
    /// first and last column of the selection
    pub selected: Option<(u16, u16)>,
    pub text: Vec<char>,
    /// the column of each character in `text`
    pub cols: Vec<u16>,
    /// goes on in the next line
    pub wrapped: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cursor {
    pub x: u16,
    pub y: u16,
    pub cols: u16,
    pub shape: CursorStyle,
    pub blinking: bool,
    pub password: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    BelowBack,
    BelowText,
    AboveText,
}

/// An image on the screen: in cells and pixels, and which part of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub image: u32,
    pub generation: u64,
    pub layer: Layer,
    pub z: i32,
    pub col: i32,
    pub row: i32,
    pub offset: (u32, u32),
    pub size: (u32, u32),
    pub source: (u32, u32, u32, u32),
}

/// Red, green, blue and alpha of an image.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// A search result in a line of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub y: i32,
    pub from: u16,
    pub to: u16,
    pub current: bool,
}

/// An address, and the cells it covers in the window: line, first column,
/// last column.
pub type Link = (String, Vec<(i32, u16, u16)>);

/// Everything there is to draw.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub lines: Vec<Line>,
    pub cursor: Option<Cursor>,
    pub back: Rgb,
    pub text: Rgb,
    pub cursor_color: Rgb,
    pub pictures: Vec<Picture>,
}

/// Turns the state of the terminal into frames.
struct Camera {
    state: RenderState<'static>,
    rows: RowIterator<'static>,
    cells: CellIterator<'static>,
    images: ImageIterator<'static>,
    frame: Frame,
    versions: u64,
    generation: Option<u64>,
}

impl Camera {
    fn new() -> Result<Camera> {
        let mut state = RenderState::new()?;
        // half a line can be visible while scrolling
        state.set_overscan(Overscan { above: 0, below: 1 })?;
        Ok(Camera { state, rows: RowIterator::new()?, cells: CellIterator::new()?, images: ImageIterator::new()?, frame: Frame::default(), versions: 0, generation: None })
    }

    /// Whether there is anything new to draw.
    fn shoot(&mut self, terminal: &Terminal<'_>) -> Result<bool> {
        let now = self.state.update(terminal)?;
        let dirty = now.dirty()?;
        let colors = now.colors()?;
        let frame = &mut self.frame;
        frame.back = colors.background;
        frame.text = colors.foreground;
        frame.cursor_color = colors.cursor.unwrap_or(colors.foreground);

        let c = now.cursor()?;
        let cursor = c.viewport.filter(|_| c.visible).map(|at| Cursor { x: at.x - u16::from(at.at_wide_tail), y: at.y, cols: 1, shape: c.visual_style, blinking: c.blinking, password: c.password_input });
        let moved = cursor.as_ref().map(|c| (c.x, c.y, c.shape, c.blinking)) != frame.cursor.as_ref().map(|c| (c.x, c.y, c.shape, c.blinking));
        frame.cursor = cursor;

        let generation = now.image_placements_generation()?;
        let pictures = self.generation.replace(generation) != Some(generation);
        if pictures {
            frame.pictures.clear();
            let mut all = self.images.update(&now)?;
            while let Some(p) = all.next() {
                let (Ok(ImageProtocol::Kitty), Ok(layer)) = (p.protocol(), p.layer()) else { continue };
                let layer = match layer {
                    ImageLayer::BelowBackground => Layer::BelowBack,
                    ImageLayer::BelowText => Layer::BelowText,
                    _ => Layer::AboveText,
                };
                frame.pictures.push(Picture {
                    image: p.image_id()?,
                    generation: p.image_generation()?,
                    layer,
                    z: p.z()?,
                    col: p.viewport_col()?,
                    row: p.viewport_row()?,
                    offset: (p.cell_offset_x()?, p.cell_offset_y()?),
                    size: (p.pixel_width()?, p.pixel_height()?),
                    source: (p.source_x()?, p.source_y()?, p.source_width()?, p.source_height()?),
                });
            }
            frame.pictures.sort_by_key(|p| p.z);
        }

        if dirty != Dirty::Clean {
            let mut old: std::collections::HashMap<RowId, Line> = frame.lines.drain(..).map(|l| (l.id, l)).collect();
            let mut rows = self.rows.update(&now)?;
            while let Some(row) = rows.next() {
                let (id, y) = (row.id()?, row.viewport_y()?);
                let selected = row.selection()?.map(|s| (s.start_x, s.end_x));
                let before = old.remove(&id);
                if dirty == Dirty::Partial && !row.dirty()? && let Some(line) = before {
                    frame.lines.push(Line { y, selected, ..line });
                    continue;
                }
                let mut line = Line { id, y, version: 0, runs: vec![], backs: vec![], selected, text: vec![], cols: vec![], wrapped: row.raw_row()?.is_wrapped()? };
                let mut cells = self.cells.update(row)?;
                let (mut x, mut text) = (0u16, String::new());
                while let Some(cell) = cells.next() {
                    let raw = cell.raw_cell()?;
                    let cols = match raw.wide()? {
                        CellWide::Wide => 2,
                        CellWide::Narrow => 1,
                        // belongs to the one before
                        _ => continue,
                    };
                    let style = if cell.has_styling()? { cell.style()? } else { Default::default() };
                    let mut back = cell.bg_color()?;
                    let mut color = cell.fg_color()?.unwrap_or(colors.foreground);
                    if style.inverse {
                        let b = back.unwrap_or(colors.background);
                        back = Some(color);
                        color = b;
                    }
                    if style.faint {
                        color = mix(color, back.unwrap_or(colors.background));
                    }
                    if let Some(b) = back {
                        match line.backs.last_mut() {
                            Some((_, to, last)) if *to == x && *last == b => *to = x + cols,
                            _ => line.backs.push((x, x + cols, b)),
                        }
                    }
                    if cell.graphemes_len()? > 0 { cell.graphemes_utf8(&mut text)? } else { text.replace_range(.., " ") }
                    // where images are shown by placeholder
                    if text.starts_with('\u{10eeee}') {
                        text.replace_range(.., " ");
                    }
                    for c in text.chars() {
                        line.text.push(c);
                        line.cols.push(x);
                    }
                    let look = Look {
                        color,
                        bold: style.bold,
                        italic: style.italic,
                        underline: style.underline,
                        underline_color: match style.underline_color {
                            StyleColor::None => None,
                            StyleColor::Rgb(c) => Some(c),
                            StyleColor::Palette(PaletteIndex(i)) => colors.palette.get(usize::from(i)).copied(),
                        },
                        strike: style.strikethrough,
                        overline: style.overline,
                    };
                    let plain = look.underline == Underline::None && !look.strike && !look.overline;
                    let narrow = cols == 1 && text.chars().count() == 1 && !text.starts_with(boxes::ours);
                    let blank = text == " " && plain;
                    if !style.invisible {
                        match line.runs.last_mut() {
                            Some(r) if narrow && r.narrow && r.look == look && r.x + r.cols == x => {
                                r.text.push_str(&text);
                                r.cols += 1;
                            }
                            _ if blank => {}
                            _ => line.runs.push(Run { x, cols, text: text.clone(), look, narrow }),
                        }
                    }
                    x += cols;
                }
                for r in line.runs.iter_mut().filter(|r| r.narrow && r.look.underline == Underline::None && !r.look.strike && !r.look.overline) {
                    let used = r.text.trim_end_matches(' ').len();
                    r.cols -= (r.text.len() - used) as u16;
                    r.text.truncate(used);
                }
                // scrolling marks every line as new, most are not
                line.version = match before {
                    Some(b) if b.runs == line.runs && b.backs == line.backs => b.version,
                    _ => {
                        self.versions += 1;
                        self.versions
                    }
                };
                frame.lines.push(line);
            }
        }
        now.clean()?;
        if let Some(c) = &mut frame.cursor
            && let Some(line) = frame.lines.iter().find(|l| l.y == i32::from(c.y))
            && line.runs.iter().any(|r| r.x == c.x && !r.narrow && r.cols == 2)
        {
            c.cols = 2;
        }
        Ok(dirty != Dirty::Clean || moved || pictures)
    }
}

/// Halfway between two colours.
fn mix(a: Rgb, b: Rgb) -> Rgb {
    let m = |a: u8, b: u8| u8::midpoint(a, b);
    Rgb { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b) }
}

/// What libghostty's callbacks can reach.
struct Shared {
    out: Vec<u8>,
    events: Vec<Event>,
    size: Size,
    dark: bool,
    camera: Camera,
    held: Option<Instant>,
}

struct Handler(Rc<RefCell<Shared>>);

impl Handler {
    fn event(&self, e: Event) {
        self.0.borrow_mut().events.push(e);
    }
}

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

impl effect::OnPtyWrite for Handler {
    fn on_pty_write(&mut self, _: &Terminal<'_>, data: &[u8]) {
        self.0.borrow_mut().out.extend_from_slice(data);
    }
}

impl effect::OnBell for Handler {
    fn on_bell(&mut self, _: &Terminal<'_>) {
        self.event(Event::Bell);
    }
}

impl effect::OnTitleChanged for Handler {
    fn on_title_changed(&mut self, t: &Terminal<'_>) {
        self.event(Event::Title(t.title().map(|t| lossy(t).chars().filter(|c| !c.is_control()).collect()).unwrap_or_default()));
    }
}

impl effect::OnSize for Handler {
    fn on_size(&mut self, _: &Terminal<'_>) -> Option<SizeReportSize> {
        let s = self.0.borrow().size;
        Some(SizeReportSize { rows: s.rows, columns: s.cols, cell_width: s.cell.0, cell_height: s.cell.1 })
    }
}

impl effect::OnColorScheme for Handler {
    fn on_color_scheme(&mut self, _: &Terminal<'_>) -> Option<ColorScheme> {
        Some(if self.0.borrow().dark { ColorScheme::Dark } else { ColorScheme::Light })
    }
}

impl effect::OnXtversion for Handler {
    fn on_xtversion<'t>(&mut self, _: &'t Terminal<'_>) -> Option<&'t [u8]> {
        Some(concat!("splash-terminal ", env!("CARGO_PKG_VERSION")).as_bytes())
    }
}

impl effect::OnDeviceAttributes for Handler {
    fn on_device_attributes(&mut self, _: &Terminal<'_>) -> Option<effect::DeviceAttributes> {
        Some(effect::DeviceAttributes {
            primary: effect::PrimaryDeviceAttributes::new(effect::ConformanceLevel::VT220, &[DeviceAttributeFeature::ANSI_COLOR]),
            secondary: effect::SecondaryDeviceAttributes { device_type: effect::DeviceType::VT220, firmware_version: 1, rom_cartridge: 0 },
            tertiary: Default::default(),
        })
    }
}

/// Programs may fill the clipboard. There is no handler for reading it:
/// any text shown with `cat` could ask for that.
impl effect::OnClipboardWrite for Handler {
    fn on_clipboard_write<'t>(&mut self, _: &'t Terminal<'_>, write: effect::ClipboardWrite<'t>) -> effect::Replied {
        let text = write.contents().find(|c| c.mime.starts_with(b"text/plain")).and_then(|c| str::from_utf8(c.data).ok());
        let Some(text) = text.filter(|t| !t.is_empty()) else {
            return write.reply(Err(effect::ClipboardWriteError::Unsupported)).finish();
        };
        self.event(Event::Copy { primary: write.location() != ClipboardLocation::Standard, text: text.into() });
        write.reply(Ok(())).finish()
    }
}

impl effect::OnDesktopNotification for Handler {
    fn on_desktop_notification<'t>(&mut self, _: &'t Terminal<'_>, n: effect::DesktopNotification<'t>) {
        self.event(Event::Notify { title: lossy(n.title()), body: lossy(n.body()) });
    }
}

impl effect::OnProgressReport for Handler {
    fn on_progress_report<'t>(&mut self, _: &'t Terminal<'_>, p: effect::ProgressReport<'t>) {
        let Ok(state) = p.state() else { return };
        self.event(Event::Progress(match state {
            ProgressState::Remove => None,
            ProgressState::Indeterminate => Some(-1),
            _ => Some(p.progress().map_or(-1, |p| i32::from(p.min(100)))),
        }));
    }
}

impl effect::OnRenderHold for Handler {
    /// The picture stays as it is at the start of a hold.
    fn on_render_hold(&mut self, terminal: &Terminal<'_>, held: bool) {
        let mut s = self.0.borrow_mut();
        if held {
            let _ = s.camera.shoot(terminal);
        }
        s.held = held.then(Instant::now);
    }
}

struct Png;

impl DecodePng for Png {
    fn decode_png<'a>(&self, alloc: &'a Allocator<'_>, data: &[u8]) -> Option<DecodedImage<'a>> {
        let mut d = png::Decoder::new_with_limits(std::io::Cursor::new(data), png::Limits { bytes: 256 << 20 });
        d.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        let mut r = d.read_info().ok()?;
        let mut buf = vec![0; r.output_buffer_size()?];
        let info = r.next_frame(&mut buf).ok()?;
        let rgba = to_rgba(&buf[..info.buffer_size()], (info.width * info.height) as usize)?;
        let mut data = Bytes::new_zeroed_in(alloc, rgba.len()).ok()?;
        data.copy_from_slice(&rgba);
        Some(DecodedImage { width: info.width, height: info.height, data })
    }
}

/// From grey, grey with alpha, RGB or RGBA.
fn to_rgba(data: &[u8], pixels: usize) -> Option<Vec<u8>> {
    if pixels == 0 || !data.len().is_multiple_of(pixels) {
        return None;
    }
    Some(match data.len() / pixels {
        1 => data.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        2 => data.as_chunks::<2>().0.iter().flat_map(|[g, a]| [*g, *g, *g, *a]).collect(),
        3 => data.as_chunks::<3>().0.iter().flat_map(|[r, g, b]| [*r, *g, *b, 255]).collect(),
        4 => data.to_vec(),
        _ => return None,
    })
}

/// A key as the window saw it.
#[derive(Clone, Debug)]
pub struct Press {
    pub key: key::Key,
    pub action: key::Action,
    pub mods: Mods,
    /// used up by the keyboard layout to make `text`
    pub consumed: Mods,
    pub text: Option<String>,
    pub unshifted: Option<char>,
}

pub struct Term {
    // before the terminal, which they point into
    search: Option<Search<'static>>,
    gesture: Gesture<'static>,
    vt: Terminal<'static>,
    shared: Rc<RefCell<Shared>>,
    press: PressEvent<'static>,
    drag: DragEvent<'static>,
    release: ReleaseEvent<'static>,
    tick: AutoscrollTickEvent<'static>,
    keys: key::Encoder<'static>,
    key: key::Event<'static>,
    mice: mouse::Encoder<'static>,
    mouse: mouse::Event<'static>,
    matches: MatchBuffer,
    /// where the chosen search result begins, on the whole screen
    current: Option<Coordinate>,
    started: Instant,
}

impl Term {
    pub fn new(size: Size, scrollback: usize) -> Result<Term> {
        // once, and before anything else; later ones fail, which is fine
        let _ = PNG_DECODER.install(&Png);
        let mut vt = Terminal::new(size.cols, size.rows)?;
        // whole pages are thrown away, so "none" takes the other limit
        vt.set_scrollback_max_bytes((scrollback == 0).then_some(0))?.set_scrollback_max_lines(scrollback)?.set_terminfo_name(&b"xterm-256color"[..])?;
        // Images come over the pipe. Not from files: a text could make us
        // read any, and with the temporary medium even delete them.
        vt.set_kitty_image_storage_limit(128 << 20)?;
        vt.resize(size.cols, size.rows, size.cell.0, size.cell.1)?;
        let shared = Rc::new(RefCell::new(Shared { out: vec![], events: vec![], size, dark: false, camera: Camera::new()?, held: None }));
        vt.register_effects(Handler(shared.clone()))?
            .with_on_pty_write()?
            .with_on_bell()?
            .with_on_title_changed()?
            .with_on_size()?
            .with_on_color_scheme()?
            .with_on_xtversion()?
            .with_on_device_attributes()?
            .with_on_clipboard_write()?
            .with_on_desktop_notification()?
            .with_on_progress_report()?
            .with_on_render_hold()?;
        let mut press = PressEvent::new()?;
        press.set_repeat_interval(Duration::from_millis(400))?.set_repeat_distance(f64::from(size.cell.0))?;
        Ok(Term {
            search: None,
            gesture: Gesture::new()?,
            vt,
            shared,
            press,
            drag: DragEvent::new()?,
            release: ReleaseEvent::new()?,
            tick: AutoscrollTickEvent::new()?,
            keys: key::Encoder::new()?,
            key: key::Event::new()?,
            mice: mouse::Encoder::new()?,
            mouse: mouse::Event::new()?,
            matches: MatchBuffer::new(),
            current: None,
            started: Instant::now(),
        })
    }

    /// What the program wrote.
    pub fn feed(&mut self, data: &[u8]) {
        self.vt.vt_write(data);
    }

    /// What the program must read.
    pub fn take_out(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.shared.borrow_mut().out)
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.shared.borrow_mut().events)
    }

    pub fn size(&self) -> Size {
        self.shared.borrow().size
    }

    pub fn resize(&mut self, size: Size) {
        self.shared.borrow_mut().size = size;
        let _ = self.vt.resize(size.cols, size.rows, size.cell.0, size.cell.1);
        let _ = self.press.set_repeat_distance(f64::from(size.cell.0));
    }

    pub fn set_colors(&mut self, c: &Colors, dark: bool) {
        let mut palette = Palette::default();
        for (i, ansi) in c.ansi.iter().enumerate() {
            palette.set(PaletteIndex(i as u8), rgb(*ansi));
        }
        let _ = self.set_all_colors(c, palette);
        let changed = std::mem::replace(&mut self.shared.borrow_mut().dark, dark) != dark;
        if changed && self.vt.mode(Mode::COLOR_SCHEME_REPORT).unwrap_or(false) {
            let mut buf = [0; 32];
            let scheme = if dark { ColorScheme::Dark } else { ColorScheme::Light };
            if let Ok(n) = scheme.encode(&mut buf) {
                self.send(&buf[..n]);
            }
        }
    }

    fn set_all_colors(&mut self, c: &Colors, palette: Palette) -> Result<()> {
        self.vt.set_default_bg_color(rgb(c.back))?.set_default_fg_color(rgb(c.text))?.set_default_cursor_color(rgb(c.cursor))?.set_default_color_palette(palette)?;
        Ok(())
    }

    /// The cursor when the program does not choose one.
    pub fn set_cursor(&mut self, shape: CursorStyle, blink: bool) {
        let _ = self.vt.set_default_cursor_style(shape).and_then(|t| t.enable_default_cursor_blink(blink).map(|_| ()));
    }

    /// Text for the program as it is.
    pub fn send(&mut self, data: &[u8]) {
        self.shared.borrow_mut().out.extend_from_slice(data);
    }

    // ---- drawing

    /// Brings the frame up to date; whether anything changed.
    pub fn refresh(&mut self) -> bool {
        let held = self.shared.borrow().held;
        if let Some(since) = held {
            if since.elapsed() < HOLD {
                return false;
            }
            // it forgot, or it died; this ends the hold
            let _ = self.vt.set_mode(Mode::SYNC_OUTPUT, false).map(|_| ());
            self.shared.borrow_mut().held = None;
        }
        self.shared.borrow_mut().camera.shoot(&self.vt).unwrap_or(false)
    }

    pub fn is_held(&self) -> bool {
        self.shared.borrow().held.is_some()
    }

    pub fn frame<T>(&self, f: impl FnOnce(&Frame) -> T) -> T {
        f(&self.shared.borrow().camera.frame)
    }

    /// Next frames of moving images; how long until the next one.
    pub fn animate(&mut self) -> Option<Duration> {
        let now = self.started.elapsed().as_millis() as u64;
        let next = self.vt.kitty_graphics().ok()?.tick_animation(now).ok()??;
        Some(Duration::from_millis(next.saturating_sub(now).max(10)))
    }

    pub fn pixels(&self, image: u32) -> Option<Pixels> {
        let graphics = self.vt.kitty_graphics().ok()?;
        let i = graphics.image(image)?;
        let (width, height) = (i.width().ok()?, i.height().ok()?);
        if i.format().ok()? == ImageFormat::Png {
            return None;
        }
        Some(Pixels { width, height, data: to_rgba(i.data().ok()??, width as usize * height as usize)? })
    }

    // ---- scrolling

    /// How many lines there are, which one is on top, how many fit.
    pub fn scrollbar(&self) -> Scrollbar {
        self.vt.scrollbar().unwrap_or(Scrollbar { total: 0, offset: 0, len: 0 })
    }

    pub fn scroll_to(&mut self, line: u64) {
        let _ = self.vt.scroll_viewport(ScrollViewport::Row(line as usize));
    }

    pub fn scroll_to_bottom(&mut self) {
        let _ = self.vt.scroll_viewport(ScrollViewport::Bottom);
    }

    /// To a prompt before or after; only with a shell that marks them.
    pub fn scroll_prompts(&mut self, by: isize) {
        let _ = self.vt.scroll_viewport(ScrollViewport::DeltaPrompt(by));
    }

    /// Whether a full-screen program such as less or vim is on.
    pub fn is_alternate(&self) -> bool {
        self.vt.active_screen().is_ok_and(|s| s == Screen::Alternate)
    }

    // ---- keys and text

    /// The bytes for a key go out. Whether there were any.
    pub fn key(&mut self, p: &Press) -> bool {
        let mut bytes = Vec::new();
        self.key.set_action(p.action).set_key(p.key).set_mods(p.mods).set_consumed_mods(p.consumed).set_unshifted_codepoint(p.unshifted.unwrap_or('\0')).set_utf8(p.text.clone());
        let _ = self.keys.set_options_from_terminal(&self.vt).encode_to_vec(&self.key, &mut bytes);
        self.send(&bytes);
        !bytes.is_empty()
    }

    /// False: it could run commands by itself, ask the user first.
    pub fn paste(&mut self, text: &str, sure: bool) -> bool {
        let mime = [ClipboardMime::new(b"text/plain")];
        let options = paste::Options::new().with_allow_unsafe(sure);
        let data = text.as_bytes();
        !matches!(self.vt.paste(options, &mime, |_, w| w.write_all(data)), Err(Error::Rejected))
    }

    pub fn focus(&mut self, has: bool) {
        if self.vt.mode(Mode::FOCUS_EVENT).unwrap_or(false) {
            self.send(if has { b"\x1b[I" } else { b"\x1b[O" });
        }
    }

    pub fn reset(&mut self, clear: bool) {
        if clear {
            self.vt.reset();
        } else {
            // soft: keeps what is on the screen
            self.vt.vt_write(b"\x1b[!p");
        }
    }

    // ---- mouse

    /// Whether the program gets the mouse.
    pub fn wants_mouse(&self) -> bool {
        self.vt.is_mouse_tracking().unwrap_or(false)
    }

    pub fn pointer(&self) -> Pointer {
        self.vt.mouse_shape().unwrap_or(Pointer::Text)
    }

    /// A button or a move for the program. `at` is in pixels.
    pub fn mouse(&mut self, action: mouse::Action, button: Option<mouse::Button>, down: bool, mods: Mods, at: (f64, f64)) {
        let s = self.size();
        self.mouse.set_action(action).set_button(button).set_mods(mods).set_position(mouse::Position { x: at.0 as f32, y: at.1 as f32 });
        let size = mouse::EncoderSize { screen_width: u32::from(s.cols) * s.cell.0, screen_height: u32::from(s.rows) * s.cell.1, cell_width: s.cell.0, cell_height: s.cell.1, ..Default::default() };
        let mut bytes = Vec::new();
        self.mice.set_options_from_terminal(&self.vt).set_any_button_pressed(down).set_track_last_cell(true);
        if self.mice.set_size(size).is_ok() {
            let _ = self.mice.encode_to_vec(&self.mouse, &mut bytes);
        }
        self.send(&bytes);
    }

    /// The wheel over a full-screen program: buttons, or arrow keys for one
    /// that knows no mouse. Whether it was for the program.
    pub fn wheel(&mut self, lines: i32, mods: Mods, at: (f64, f64)) -> bool {
        let up = lines < 0;
        if self.wants_mouse() {
            let button = if up { mouse::Button::Four } else { mouse::Button::Five };
            for _ in 0..lines.abs() {
                self.mouse(mouse::Action::Press, Some(button), false, mods, at);
            }
            return true;
        }
        if !self.is_alternate() || !self.vt.mode(Mode::ALT_SCROLL).unwrap_or(false) {
            return false;
        }
        let key = if up { key::Key::ArrowUp } else { key::Key::ArrowDown };
        for _ in 0..lines.abs() {
            self.key(&Press { key, action: key::Action::Press, mods: Mods::empty(), consumed: Mods::empty(), text: None, unshifted: None });
        }
        true
    }

    fn cell_at(&self, at: (f64, f64)) -> Coordinate {
        let s = self.size();
        let cell = |v: f64, size: u32, count: u16| ((v / f64::from(size)).max(0.0) as u32).min(u32::from(count) - 1);
        Coordinate { x: cell(at.0, s.cell.0, s.cols) as u16, y: cell(at.1, s.cell.1, s.rows) }
    }

    fn geometry(&self) -> Geometry {
        let s = self.size();
        Geometry { columns: u32::from(s.cols), cell_width: s.cell.0, padding_left: 0, screen_height: u32::from(s.rows) * s.cell.1 }
    }

    // ---- selection; two presses take a word, three a line

    pub fn select_from(&mut self, at: (f64, f64)) {
        let cell = self.cell_at(at);
        let r = (|| -> Result<()> {
            self.press.set_position(at.0, at.1)?.set_time(self.started.elapsed())?;
            let selection = self.press.apply(&mut self.gesture, &self.vt, self.vt.grid_ref(Point::Viewport(cell))?)?;
            self.vt.set_selection(selection)?;
            Ok(())
        })();
        // without a selection there is nothing to undo
        let _ = r;
    }

    /// Whether the window must scroll along: see [`Term::select_scroll`].
    pub fn select_to(&mut self, at: (f64, f64), block: bool) -> bool {
        let (cell, geometry) = (self.cell_at(at), self.geometry());
        let r = (|| -> Result<bool> {
            self.drag.set_position(at.0, at.1)?.set_rectangle(block)?;
            let selection = self.drag.apply(&mut self.gesture, &self.vt, self.vt.grid_ref(Point::Viewport(cell))?, geometry)?;
            self.vt.set_selection(selection)?;
            Ok(self.gesture.query(&self.vt).autoscroll()? != Autoscroll::None)
        })();
        r.unwrap_or(false)
    }

    /// One more line while the pointer is above or below the window.
    pub fn select_scroll(&mut self, at: (f64, f64), block: bool) -> bool {
        let r = (|| -> Result<bool> {
            if self.gesture.query(&self.vt).autoscroll()? == Autoscroll::None {
                return Ok(false);
            }
            let (cell, geometry) = (self.cell_at(at), self.geometry());
            self.tick.set_position(at.0, at.1)?.set_rectangle(block)?;
            let selection = self.tick.apply(&mut self.gesture, &self.vt, cell, geometry)?;
            self.vt.set_selection(selection)?;
            Ok(true)
        })();
        r.unwrap_or(false)
    }

    pub fn select_end(&mut self, at: (f64, f64)) {
        let cell = self.cell_at(at);
        let to = self.vt.grid_ref(Point::Viewport(cell)).ok();
        let _ = self.release.apply(&mut self.gesture, &self.vt, to);
    }

    pub fn select_all(&mut self) {
        let _ = self.vt.select_all().and_then(|s| self.vt.set_selection(s).map(|_| ()));
    }

    pub fn select_none(&mut self) {
        let _ = self.vt.set_selection(None);
    }

    pub fn selected(&self) -> Option<String> {
        let selection = self.vt.selection().ok()??;
        self.text(Some(selection)).filter(|t| !t.is_empty())
    }

    /// Everything on the screen and above it.
    pub fn everything(&self) -> String {
        self.text(None).unwrap_or_default()
    }

    fn text(&self, selection: Option<Selection<'_>>) -> Option<String> {
        let mut f = Formatter::new(&self.vt).ok()?;
        f.set_format(Format::Plain).ok()?.set_unwrap(true).ok()?.set_trim(true).ok()?.set_selection(selection).ok()?;
        Some(lossy(&f.format_alloc(None).ok()?))
    }

    // ---- links

    /// The address under this place.
    pub fn link_at(&self, at: (f64, f64)) -> Option<Link> {
        let cell = self.cell_at(at);
        if let Some(uri) = self.hyperlink(cell) {
            // the program marked it: as far as it goes in this line
            let same = |x: &u16| self.hyperlink(Coordinate { x: *x, y: cell.y }).as_deref() == Some(&uri);
            let from = (0..=cell.x).rev().take_while(same).last()?;
            let to = (cell.x..self.size().cols).take_while(same).last()?;
            return Some((uri, vec![(cell.y as i32, from, to)]));
        }
        self.frame(|f| {
            let mut i = f.lines.iter().position(|l| l.y == cell.y as i32)?;
            while i > 0 && f.lines[i - 1].wrapped {
                i -= 1;
            }
            // the whole line, over all its rows
            let (mut text, mut places) = (Vec::new(), Vec::new());
            for l in &f.lines[i..] {
                text.extend_from_slice(&l.text);
                places.extend(l.cols.iter().map(|x| (l.y, *x)));
                if !l.wrapped {
                    break;
                }
            }
            let here = (cell.y as i32, cell.x);
            let (from, to) = links::find(&text).into_iter().find(|(from, to)| places[*from..*to].contains(&here))?;
            let mut spans: Vec<(i32, u16, u16)> = Vec::new();
            for (y, x) in &places[from..to] {
                match spans.last_mut() {
                    Some(s) if s.0 == *y => s.2 = *x,
                    _ => spans.push((*y, *x, *x)),
                }
            }
            Some((text[from..to].iter().collect(), spans))
        })
    }

    fn hyperlink(&self, at: Coordinate) -> Option<String> {
        let cell = self.vt.grid_ref(Point::Viewport(at)).ok()?;
        if !cell.cell().ok()?.has_hyperlink().ok()? {
            return None;
        }
        let mut buf = vec![0; 2048];
        let n = match cell.hyperlink_uri(&mut buf) {
            Err(Error::OutOfSpace { required }) => {
                buf.resize(required, 0);
                cell.hyperlink_uri(&mut buf)
            }
            n => n,
        };
        n.ok().filter(|n| *n > 0).map(|n| lossy(&buf[..n]))
    }

    // ---- search

    /// Looks for `needle` from now on; an empty one stops it.
    pub fn search(&mut self, needle: &str) {
        self.current = None;
        if needle.is_empty() {
            self.search = None;
            return;
        }
        if self.search.is_none() {
            self.search = Search::new(&self.vt).ok();
        }
        if let Some(s) = &mut self.search {
            let _ = s.set_needle(&mut self.vt, needle);
        }
    }

    pub fn is_searching(&self) -> bool {
        self.search.is_some()
    }

    /// Goes on for as long as `budget`. Whether there is more to do.
    pub fn search_more(&mut self, budget: Duration) -> bool {
        let Some(s) = &mut self.search else { return false };
        let end = Instant::now() + budget;
        if s.feed(&self.vt).is_err() {
            return false;
        }
        loop {
            match s.tick() {
                Ok(Status::Running) => {}
                Ok(Status::FeedRequired) if s.feed(&self.vt).is_ok() => {}
                _ => return false,
            }
            if Instant::now() >= end {
                return true;
            }
        }
    }

    /// Goes to the next result: up, as the newest is at the bottom, or down.
    pub fn search_step(&mut self, up: bool) -> bool {
        let Some(s) = &mut self.search else { return false };
        let found = if up { s.select_next(&self.vt) } else { s.select_prev(&self.vt) };
        let start = found.ok().flatten().and_then(|m| m.selection().ok()).and_then(|m| self.vt.point_from_grid_ref(m.start(), Space::Screen).ok().flatten());
        self.current = start;
        start.is_some()
    }

    /// Which result is chosen (the newest is 1) and how many there are.
    pub fn search_status(&self) -> (Option<usize>, usize) {
        let Some(s) = &self.search else { return (None, 0) };
        (s.selected_index().ok().flatten().map(|i| i + 1), s.total_matches().unwrap_or(0))
    }

    /// The results in the window.
    pub fn hits(&mut self) -> Vec<Hit> {
        let Some(s) = &self.search else { return vec![] };
        let (top, rows, cols) = (self.scrollbar().offset as i64, i64::from(self.size().rows), self.size().cols);
        let mut hits = Vec::new();
        let place = |r| self.vt.point_from_grid_ref(r, Space::Screen).ok().flatten();
        let Ok(matches) = s.viewport_matches(&self.vt, &mut self.matches) else { return hits };
        for m in matches {
            let (Some(from), Some(to)) = (place(m.start()), place(m.end())) else { continue };
            for y in from.y..=to.y {
                let line = i64::from(y) - top;
                if (0..=rows).contains(&line) {
                    hits.push(Hit { y: line as i32, from: if y == from.y { from.x } else { 0 }, to: if y == to.y { to.x } else { cols - 1 }, current: self.current == Some(from) });
                }
            }
        }
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palettes;
    use libghostty_vt::key::{Action, Key};

    const SIZE: Size = Size { cols: 20, rows: 5, cell: (10, 20) };

    fn term() -> Term {
        let mut t = Term::new(SIZE, 1000).unwrap();
        t.set_colors(&palettes::ALL[0].dark, true);
        t
    }

    fn shown(t: &mut Term) -> Vec<String> {
        t.refresh();
        t.frame(|f| f.lines.iter().map(|l| l.text.iter().collect::<String>().trim_end().to_owned()).collect())
    }

    fn at(x: f64, y: f64) -> (f64, f64) {
        (x * 10.0 + 1.0, y * 20.0 + 5.0)
    }

    #[test]
    fn runs_and_colours() {
        let mut t = term();
        t.feed("ab \x1b[1;31mred\x1b[0m \x1b[7min\x1b[0m 漢x\r\n\x1b[4:3;58;2;1;2;3mw \x1b[0m┌e\u{301}\x1b[8msecret".as_bytes());
        assert!(t.refresh());
        assert!(!t.refresh(), "nothing new");
        let dark = &palettes::ALL[0].dark;
        t.frame(|f| {
            assert_eq!((f.back, f.text), (rgb(dark.back), rgb(dark.text)));
            let l = &f.lines[0];
            let runs: Vec<_> = l.runs.iter().map(|r| (r.x, r.cols, r.text.as_str(), r.narrow)).collect();
            assert_eq!(runs, [(0, 2, "ab", true), (3, 3, "red", true), (7, 2, "in", true), (10, 2, "漢", false), (12, 1, "x", true)]);
            assert!(l.runs[1].look.bold);
            assert_eq!(l.runs[1].look.color, rgb(dark.ansi[1]));
            assert_eq!((l.runs[2].look.color, l.backs.as_slice()), (rgb(dark.back), &[(7, 9, rgb(dark.text))][..]));
            let l = &f.lines[1];
            assert_eq!(l.runs[0].text, "w ", "the line goes on under a space");
            assert_eq!((l.runs[0].look.underline, l.runs[0].look.underline_color), (Underline::Curly, Some(Rgb { r: 1, g: 2, b: 3 })));
            assert_eq!(l.runs[1].shape(), Some('┌'));
            assert_eq!((l.runs[2].text.as_str(), l.runs[2].narrow), ("e\u{301}", false));
            assert_eq!(l.runs.len(), 3, "hidden text stays hidden");
        });
    }

    #[test]
    fn only_changed_lines_are_new() {
        let mut t = term();
        t.feed(b"one\r\ntwo\r\nthree");
        t.refresh();
        let versions = |t: &Term| t.frame(|f| f.lines.iter().map(|l| (l.text.iter().take(3).collect::<String>(), l.version)).collect::<Vec<_>>());
        let before = versions(&t);
        t.feed(b"\x1b[2;1HTWO");
        assert!(t.refresh());
        let after = versions(&t);
        assert_eq!(before[0], after[0]);
        assert_ne!(before[1], after[1]);
        // a scroll moves lines, it does not change them
        t.feed(b"\x1b[5;1H\r\n");
        t.refresh();
        assert_eq!(versions(&t)[0], after[1]);
    }

    #[test]
    fn the_cursor() {
        let mut t = term();
        t.set_cursor(CursorStyle::Bar, true);
        t.feed("漢\x1b[1;1H".as_bytes());
        t.refresh();
        let c = |t: &Term| t.frame(|f| f.cursor.clone());
        assert_eq!(c(&t).map(|c| (c.x, c.y, c.cols, c.shape, c.blinking)), Some((0, 0, 2, CursorStyle::Bar, true)));
        t.feed(b"\x1b[4 q");
        t.refresh();
        assert_eq!(c(&t).map(|c| (c.shape, c.blinking)), Some((CursorStyle::Underline, false)));
        t.feed(b"\x1b[0 q\x1b[?25l");
        assert!(t.refresh());
        assert_eq!(c(&t), None);
    }

    #[test]
    fn answers_and_events() {
        let mut t = term();
        t.feed(b"\x1b[6n");
        assert_eq!(t.take_out(), b"\x1b[1;1R");
        t.feed(b"\x1b]2;my \x01title\x07\x07\x1b]52;c;aMOp\x07\x1b]9;done\x07\x1b]777;notify;T;B\x07\x1b]9;4;1;40\x07\x1b]9;4;3\x07\x1b]9;4;0\x07");
        assert_eq!(
            t.take_events(),
            [
                Event::Title("my title".into()),
                Event::Bell,
                Event::Copy { primary: false, text: "hé".into() },
                Event::Notify { title: "".into(), body: "done".into() },
                Event::Notify { title: "T".into(), body: "B".into() },
                Event::Progress(Some(40)),
                Event::Progress(Some(-1)),
                Event::Progress(None),
            ]
        );
        // nobody reads the clipboard
        t.feed(b"\x1b]52;c;?\x07");
        assert!(!t.take_out().windows(4).any(|w| w == b"aMOp"));
        assert!(t.take_events().is_empty());
        t.feed(b"\x1b[14t\x1b[>0q\x1b[?996n");
        let out = lossy(&t.take_out());
        assert!(out.contains("4;100;200t") && out.contains("splash-terminal") && out.contains("\x1b[?997;1n"), "{out:?}");
        // light and dark, for who wants to know
        t.set_colors(&palettes::ALL[0].light, false);
        assert!(t.take_out().is_empty());
        t.feed(b"\x1b[?2031h");
        t.set_colors(&palettes::ALL[0].dark, true);
        assert_eq!(t.take_out(), b"\x1b[?997;1n");
    }

    #[test]
    fn a_held_picture() {
        let mut t = term();
        t.feed(b"old\x1b[?2026h\x1b[2J\x1b[Hhalf");
        assert!(t.is_held());
        assert_eq!(shown(&mut t)[0], "old");
        t.feed(b" new\x1b[?2026l");
        assert_eq!(shown(&mut t)[0], "half new");
        // one that never ends
        t.feed(b"\x1b[?2026h!");
        t.shared.borrow_mut().held = Instant::now().checked_sub(HOLD);
        assert_eq!(shown(&mut t)[0], "half new!");
        assert!(!t.is_held());
    }

    fn press(key: Key, mods: Mods, text: Option<&str>, unshifted: Option<char>) -> Press {
        Press { key, action: Action::Press, mods, consumed: Mods::empty(), text: text.map(Into::into), unshifted }
    }

    #[test]
    fn keys() {
        let mut t = term();
        let mut sent = |p: Press| {
            t.key(&p);
            lossy(&t.take_out())
        };
        assert_eq!(sent(press(Key::A, Mods::empty(), Some("a"), Some('a'))), "a");
        assert_eq!(sent(press(Key::C, Mods::CTRL, Some("c"), Some('c'))), "\x03");
        assert_eq!(sent(press(Key::Enter, Mods::empty(), None, None)), "\r");
        assert_eq!(sent(press(Key::B, Mods::ALT, Some("b"), Some('b'))), "\x1bb");
        assert_eq!(sent(press(Key::ArrowUp, Mods::CTRL, None, None)), "\x1b[1;5A");
        assert_eq!(sent(press(Key::ShiftLeft, Mods::SHIFT, None, None)), "");
        t.feed(b"\x1b[?1h");
        t.key(&press(Key::ArrowUp, Mods::empty(), None, None));
        assert_eq!(t.take_out(), b"\x1bOA");
        t.focus(true);
        assert!(t.take_out().is_empty());
        t.feed(b"\x1b[?1004h");
        t.focus(true);
        t.focus(false);
        assert_eq!(t.take_out(), b"\x1b[I\x1b[O");
    }

    #[test]
    fn pasting() {
        let mut t = term();
        assert!(t.paste("ls", false));
        assert_eq!(t.take_out(), b"ls");
        assert!(!t.paste("rm x\nrm y\n", false), "asks first");
        assert!(t.take_out().is_empty());
        assert!(t.paste("a\nb", true));
        assert_eq!(t.take_out(), b"a\rb");
        t.feed(b"\x1b[?2004h");
        assert!(t.paste("a\nb", false), "the shell waits for enter");
        assert_eq!(t.take_out(), b"\x1b[200~a\nb\x1b[201~");
        assert!(!t.paste("a\x1b[201~b", false), "text that would get out of it");
    }

    #[test]
    fn selecting() {
        let mut t = term();
        t.feed(b"hello big world\r\nnext line that is much longer than twenty");
        t.select_from(at(0.0, 0.0));
        t.select_to(at(4.8, 0.0), false);
        t.select_end(at(4.8, 0.0));
        assert_eq!(t.selected().unwrap(), "hello");
        t.refresh();
        assert_eq!(t.frame(|f| f.lines[0].selected), Some((0, 4)));
        // a word, a line over all its rows
        std::thread::sleep(Duration::from_millis(450));
        t.select_from(at(7.0, 0.0));
        assert_eq!(t.selected(), None);
        t.select_end(at(7.0, 0.0));
        t.select_from(at(7.0, 0.0));
        assert_eq!(t.selected().unwrap(), "big");
        t.select_end(at(7.0, 0.0));
        t.select_from(at(7.0, 0.0));
        assert_eq!(t.selected().unwrap(), "hello big world");
        t.select_all();
        assert_eq!(t.selected().unwrap(), "hello big world\nnext line that is much longer than twenty");
        t.select_none();
        assert_eq!(t.selected(), None);
        assert_eq!(t.everything(), "hello big world\nnext line that is much longer than twenty");
    }

    #[test]
    fn selecting_scrolls_along() {
        let mut t = term();
        (1..=40).for_each(|i| t.feed(format!("line {i}\r\n").as_bytes()));
        t.select_from(at(0.0, 2.0));
        assert!(t.select_to((5.0, -8.0), false));
        let before = t.scrollbar().offset;
        assert!(t.select_scroll((5.0, -8.0), false));
        assert_eq!(t.scrollbar().offset, before - 1);
        t.select_end((5.0, -8.0));
        assert!(!t.select_scroll((5.0, -8.0), false));
        assert!(t.selected().unwrap().contains("line 37"));
    }

    #[test]
    fn scrolling() {
        let mut t = term();
        (1..=20).for_each(|i| t.feed(format!("\r\nline {i}").as_bytes()));
        let s = t.scrollbar();
        assert_eq!((s.total, s.offset, s.len), (21, 16, 5));
        t.scroll_to(3);
        // one more than fits: half of it can be visible
        assert_eq!(shown(&mut t), ["line 3", "line 4", "line 5", "line 6", "line 7", "line 8"]);
        // new output does not move what one reads
        t.feed(b"\r\nmore");
        assert_eq!(shown(&mut t)[0], "line 3");
        t.scroll_to_bottom();
        assert_eq!(shown(&mut t).last().unwrap(), "more");
        // the limit
        let mut t = Term::new(SIZE, 0).unwrap();
        (1..=20).for_each(|_| t.feed(b"\r\nx"));
        assert_eq!(t.scrollbar().total, 5);
    }

    #[test]
    fn prompts() {
        let mut t = term();
        for i in 0..4 {
            t.feed(format!("\x1b]133;A\x07$ \x1b]133;B\x07cmd{i}\r\n\x1b]133;C\x07a\r\nb\r\nc\r\nd\r\n\x1b]133;D;0\x07").as_bytes());
        }
        t.scroll_prompts(-1);
        assert_eq!(shown(&mut t)[0], "$ cmd3");
        t.scroll_prompts(-1);
        assert_eq!(shown(&mut t)[0], "$ cmd2");
        t.scroll_prompts(1);
        assert_eq!(shown(&mut t)[0], "$ cmd3");
    }

    #[test]
    fn the_mouse() {
        let mut t = term();
        assert!(!t.wants_mouse() && !t.wheel(1, Mods::empty(), at(0.0, 0.0)));
        t.feed(b"\x1b[?1049h");
        assert!(t.is_alternate() && t.wheel(-2, Mods::empty(), at(0.0, 0.0)));
        assert_eq!(t.take_out(), b"\x1b[A\x1b[A");
        t.feed(b"\x1b[?1002h\x1b[?1006h");
        assert!(t.wants_mouse());
        t.mouse(mouse::Action::Press, Some(mouse::Button::Left), true, Mods::empty(), at(2.0, 1.0));
        t.mouse(mouse::Action::Motion, Some(mouse::Button::Left), true, Mods::empty(), at(3.0, 1.0));
        t.mouse(mouse::Action::Motion, Some(mouse::Button::Left), true, Mods::empty(), at(3.3, 1.0));
        t.mouse(mouse::Action::Release, Some(mouse::Button::Left), false, Mods::empty(), at(3.0, 1.0));
        t.wheel(1, Mods::empty(), at(0.0, 0.0));
        assert_eq!(lossy(&t.take_out()), "\x1b[<0;3;2M\x1b[<32;4;2M\x1b[<0;4;2m\x1b[<65;1;1M");
        assert_eq!(t.pointer(), Pointer::Text);
        t.feed(b"\x1b]22;pointer\x07");
        assert_eq!(t.pointer(), Pointer::Pointer);
    }

    #[test]
    fn links_under_the_mouse() {
        let mut t = term();
        t.feed("漢 http://a.example/long/way\r\n\x1b]8;;https://b.example\x07here\x1b]8;;\x07 no".as_bytes());
        t.refresh();
        // over two rows, after a wide character
        let expected = Some(("http://a.example/long/way".into(), vec![(0, 3, 19), (1, 0, 7)]));
        assert_eq!(t.link_at(at(5.0, 0.0)), expected);
        assert_eq!(t.link_at(at(2.0, 1.0)), expected);
        assert_eq!(t.link_at(at(0.0, 0.0)), None);
        assert_eq!(t.link_at(at(1.0, 2.0)), Some(("https://b.example".into(), vec![(2, 0, 3)])));
        assert_eq!(t.link_at(at(5.0, 2.0)), None);
    }

    #[test]
    fn searching() {
        let mut t = term();
        (1..=30).for_each(|i| t.feed(format!("\r\nRow {i} {}", if i % 10 == 0 { "ten" } else { "" }).as_bytes()));
        t.search("TEN");
        while t.search_more(Duration::from_millis(5)) {}
        assert_eq!(t.search_status(), (None, 3));
        assert!(t.search_step(true));
        assert_eq!(t.search_status(), (Some(1), 3));
        assert_eq!(t.hits(), [Hit { y: 4, from: 7, to: 9, current: true }]);
        assert!(t.search_step(true));
        assert_eq!(t.search_status(), (Some(2), 3));
        t.search_more(Duration::from_millis(5));
        assert!(shown(&mut t).contains(&"Row 20 ten".into()));
        assert!(t.hits().iter().any(|h| h.current));
        assert!(t.search_step(false));
        assert_eq!(t.search_status(), (Some(1), 3));
        t.search("nowhere");
        while t.search_more(Duration::from_millis(5)) {}
        assert_eq!((t.search_status(), t.search_step(true)), ((None, 0), false));
        t.search("");
        assert!(!t.is_searching() && t.hits().is_empty());
    }

    #[test]
    fn pictures() {
        let mut t = term();
        // two by one pixels, red and half of blue, over 2 by 1 cells
        t.feed(b"\x1b_Ga=T,f=32,s=2,v=1,c=2,r=1,i=7;/wAA/wAA/4A=\x1b\\");
        assert!(t.refresh());
        let p = t.frame(|f| f.pictures.clone());
        assert_eq!((p.len(), p[0].image, p[0].col, p[0].row, p[0].size, p[0].source), (1, 7, 0, 0, (20, 20), (0, 0, 2, 1)));
        let px = t.pixels(7).unwrap();
        assert_eq!((px.width, px.height, px.data.as_slice()), (2, 1, &[255, 0, 0, 255, 0, 0, 255, 128][..]));
        assert!(t.pixels(8).is_none() && t.animate().is_none());
        // a PNG, in grey
        let mut data = Vec::new();
        {
            let mut e = png::Encoder::new(&mut data, 1, 1);
            e.set_color(png::ColorType::Grayscale);
            e.write_header().unwrap().write_image_data(&[9]).unwrap();
        }
        let mut sent = b"\x1b_Ga=T,f=100,i=9;".to_vec();
        sent.extend(base64(&data).bytes());
        sent.extend(b"\x1b\\");
        t.feed(&sent);
        t.refresh();
        assert_eq!(t.pixels(9).unwrap().data, [9, 9, 9, 255]);
        // a file is not read
        let path = std::env::temp_dir().join(format!("splash-terminal-image-{}", std::process::id()));
        std::fs::write(&path, [0; 4]).unwrap();
        t.feed(format!("\x1b_Ga=T,f=32,s=1,v=1,i=11,t=f;{}\x1b\\", base64(path.to_str().unwrap().as_bytes())).as_bytes());
        assert!(t.pixels(11).is_none());
        std::fs::remove_file(path).unwrap();
        assert!(to_rgba(&[1, 2, 3], 2).is_none() && to_rgba(&[], 0).is_none() && to_rgba(&[0; 5], 1).is_none());
        assert_eq!(to_rgba(&[1, 2], 1).unwrap(), [1, 1, 1, 2]);
        assert_eq!(to_rgba(&[1, 2, 3], 1).unwrap(), [1, 2, 3, 255]);
    }

    fn base64(data: &[u8]) -> String {
        glib::base64_encode(data).into()
    }

    #[test]
    fn resetting() {
        let mut t = term();
        t.feed(b"text\x1b[?1000h\x1b[?25l");
        t.reset(false);
        assert_eq!(shown(&mut t)[0], "text");
        t.reset(true);
        assert_eq!(shown(&mut t)[0], "");
        assert!(!t.wants_mouse());
        assert_eq!(t.frame(|f| f.back), rgb(palettes::ALL[0].dark.back), "the colours stay");
    }
}
