//! The widget: draws the frames of [`Term`] and gives it keys and the mouse.
//! It knows nothing of processes; what a program must read goes to
//! [`View::connect_out`].

use crate::boxes::{self, Shape};
use crate::keys;
use crate::palettes::Colors;
use crate::pty::Size;
use crate::term::{Cursor, Event, Frame, Hit, Layer, Link, Look, Press, Run, Term};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, graphene, gsk, pango};
use libghostty_vt::color::Rgb;
use libghostty_vt::key::{Action, Key};
use libghostty_vt::mouse;
use libghostty_vt::render::RowId;
use libghostty_vt::style::Underline;
use libghostty_vt::terminal::CursorStyle;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::marker::PhantomData;
use std::time::Duration;

/// Around the text.
pub const PADDING: i32 = 8;
/// Lines for one step of a mouse wheel.
const WHEEL: f64 = 3.0;
const BLINK: Duration = Duration::from_millis(600);
/// A cursor that nobody looks at does not keep the computer awake.
const BLINKS: u32 = 16;

type Listener<T> = OnceCell<Box<dyn Fn(T)>>;

/// The font and what a cell of it measures, in pixels.
struct Font {
    context: pango::Context,
    /// normal, bold, italic, both
    faces: [pango::FontDescription; 4],
    w: f32,
    h: f32,
    baseline: f32,
    line: f32,
}

impl Font {
    fn new(context: pango::Context, face: &pango::FontDescription) -> Font {
        context.set_round_glyph_positions(true);
        let faces = [(false, false), (true, false), (false, true), (true, true)].map(|(bold, italic)| {
            let mut f = face.clone();
            if bold {
                f.set_weight(pango::Weight::Bold);
            }
            if italic {
                f.set_style(pango::Style::Italic);
            }
            f
        });
        let layout = pango::Layout::new(&context);
        layout.set_font_description(Some(&faces[0]));
        layout.set_text("MMMMMMMMMM");
        let (w, h) = layout.size();
        let px = |v: i32| v as f32 / pango::SCALE as f32;
        let (w, h) = ((px(w) / 10.0).round().max(1.0), px(h).ceil().max(1.0));
        Font { baseline: px(layout.baseline()).round(), line: (h / 16.0).round().max(1.0), context, faces, w, h }
    }

    fn layout(&self, text: &str, look: &Look) -> pango::Layout {
        let l = pango::Layout::new(&self.context);
        l.set_font_description(Some(&self.faces[usize::from(look.bold) + 2 * usize::from(look.italic)]));
        l.set_text(text);
        l
    }

    /// `run` in a line that begins at 0, 0.
    fn draw(&self, s: &gtk::Snapshot, run: &Run) {
        let color = rgba(run.look.color);
        let (x, cols) = (f32::from(run.x) * self.w, f32::from(run.cols) * self.w);
        if let Some(c) = run.shape() {
            s.save();
            s.translate(&graphene::Point::new(x, 0.0));
            boxes::shapes(c, self.w, self.h).iter().for_each(|shape| draw_shape(s, shape, &color));
            s.restore();
        } else if !run.text.trim().is_empty() {
            self.draw_text(s, &run.text, &run.look, &color, x, cols, run.narrow);
        }
        self.decorate(s, &run.look, &color, x, cols);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(&self, s: &gtk::Snapshot, text: &str, look: &Look, color: &gdk::RGBA, x: f32, cols: f32, narrow: bool) {
        let layout = self.layout(text, look);
        let wide = layout.size().0 as f32 / pango::SCALE as f32;
        if narrow && (wide - cols).abs() > 0.5 && text.chars().nth(1).is_some() {
            // some of it comes from another font: put each in its own cell
            for (i, c) in text.chars().enumerate().filter(|(_, c)| *c != ' ') {
                self.draw_text(s, c.encode_utf8(&mut [0; 4]), look, color, x + i as f32 * self.w, self.w, true);
            }
            return;
        }
        s.save();
        let scale = if wide > cols + 0.5 { cols / wide } else { 1.0 };
        let left = if narrow { 0.0 } else { ((cols - wide * scale) / 2.0).round() };
        s.translate(&graphene::Point::new(x + left, self.baseline - layout.baseline() as f32 / pango::SCALE as f32 * scale));
        if scale < 1.0 {
            s.scale(scale, scale);
        }
        s.append_layout(&layout, color);
        s.restore();
    }

    fn decorate(&self, s: &gtk::Snapshot, look: &Look, color: &gdk::RGBA, x: f32, w: f32) {
        let line = self.line;
        // room for the second or the waves
        let y = (self.baseline + line).min(self.h - 3.0 * line).max(0.0);
        let under = look.underline_color.map_or(*color, rgba);
        let across = |y: f32, dash: &[f32], color: &gdk::RGBA| {
            let p = gsk::PathBuilder::new();
            p.move_to(x, y + line / 2.0);
            p.line_to(x + w, y + line / 2.0);
            let stroke = gsk::Stroke::new(line);
            stroke.set_dash(dash);
            s.append_stroke(&p.to_path(), &stroke, color);
        };
        match look.underline {
            Underline::None => {}
            Underline::Single => rect(s, &under, x, y, w, line),
            Underline::Double => {
                rect(s, &under, x, y, w, line);
                rect(s, &under, x, y + 2.0 * line, w, line);
            }
            Underline::Curly => {
                // two waves a cell, so that they go on in the next run
                let (step, high) = (self.w / 4.0, line * 1.5);
                let p = gsk::PathBuilder::new();
                let middle = y + line;
                p.move_to(x, middle);
                for i in 0..(w / step).round() as i32 {
                    let side = if i % 2 == 0 { -high } else { high };
                    p.rel_quad_to(step / 2.0, side, step, 0.0);
                }
                s.append_stroke(&p.to_path(), &gsk::Stroke::new(line), &under);
            }
            Underline::Dotted => across(y, &[line, line], &under),
            _ => across(y, &[self.w / 2.0, self.w / 2.0], &under),
        }
        if look.strike {
            rect(s, color, x, (self.baseline * 0.68).round(), w, line);
        }
        if look.overline {
            rect(s, color, x, 0.0, w, line);
        }
    }
}

fn rgba(c: Rgb) -> gdk::RGBA {
    gdk::RGBA::new(f32::from(c.r) / 255.0, f32::from(c.g) / 255.0, f32::from(c.b) / 255.0, 1.0)
}

fn rect(s: &gtk::Snapshot, color: &gdk::RGBA, x: f32, y: f32, w: f32, h: f32) {
    s.append_color(color, &graphene::Rect::new(x, y, w, h));
}

fn draw_shape(s: &gtk::Snapshot, shape: &Shape, color: &gdk::RGBA) {
    let through = |points: &[(f32, f32)]| {
        let p = gsk::PathBuilder::new();
        for (i, (x, y)) in points.iter().enumerate() {
            if i == 0 { p.move_to(*x, *y) } else { p.line_to(*x, *y) }
        }
        p
    };
    match shape {
        Shape::Rect(x, y, w, h, alpha) => rect(s, &color.with_alpha(*alpha), *x, *y, *w, *h),
        Shape::Fill(points) => {
            let p = through(points);
            p.close();
            s.append_fill(&p.to_path(), gsk::FillRule::Winding, color);
        }
        Shape::Stroke(points, line) => s.append_stroke(&through(points).to_path(), &gsk::Stroke::new(*line), color),
        Shape::Arc { from, corner, to, radius, line } => {
            let p = gsk::PathBuilder::new();
            p.move_to(from.0, from.1);
            p.line_to(corner.0, corner.1 + radius * (from.1 - corner.1).signum());
            p.quad_to(corner.0, corner.1, corner.0 + radius * (to.0 - corner.0).signum(), corner.1);
            p.line_to(to.0, to.1);
            s.append_stroke(&p.to_path(), &gsk::Stroke::new(*line), color);
        }
    }
}

mod imp {
    use super::*;

    #[derive(glib::Properties, Default)]
    #[properties(wrapper_type = super::View)]
    pub struct View {
        #[property(get, set = Self::set_hadjustment, nullable, override_interface = gtk::Scrollable)]
        hadjustment: RefCell<Option<gtk::Adjustment>>,
        #[property(get, set = Self::set_vadjustment, nullable, override_interface = gtk::Scrollable)]
        pub vadjustment: RefCell<Option<gtk::Adjustment>>,
        #[property(name = "hscroll-policy", type = gtk::ScrollablePolicy, get = |_| gtk::ScrollablePolicy::Minimum, set = Self::set_policy, override_interface = gtk::Scrollable)]
        hscroll_policy: PhantomData<gtk::ScrollablePolicy>,
        #[property(name = "vscroll-policy", type = gtk::ScrollablePolicy, get = |_| gtk::ScrollablePolicy::Minimum, set = Self::set_policy, override_interface = gtk::Scrollable)]
        vscroll_policy: PhantomData<gtk::ScrollablePolicy>,
        adjusted: RefCell<Option<glib::SignalHandlerId>>,
        /// we move the scrollbar, not the user
        pub adjusting: Cell<bool>,
        /// how much of the top line is scrolled out, in pixels
        pub part: Cell<f32>,

        pub term: RefCell<Option<Term>>,
        pub(super) font: RefCell<Option<Font>>,
        pub face: RefCell<Option<pango::FontDescription>>,
        pub zoom: Cell<f64>,
        pub(super) lines: RefCell<HashMap<RowId, (u64, Option<gsk::RenderNode>)>>,
        pub textures: RefCell<HashMap<u32, (u64, gdk::Texture)>>,

        pub im: gtk::IMMulticontext,
        /// text that an input method is still working on
        pub preedit: RefCell<String>,
        /// what an input method made of the key we are busy with
        pub committed: RefCell<Option<String>>,
        pub im_at: Cell<(i32, i32)>,

        pub pointer: Cell<(f64, f64)>,
        pub down: Cell<Option<mouse::Button>>,
        pub selecting: Cell<bool>,
        pub block: Cell<bool>,
        pub autoscroll: RefCell<Option<glib::SourceId>>,
        pub wheel: Cell<f64>,
        pub link: RefCell<Option<Link>>,
        pub ctrl: Cell<bool>,

        pub cursor_off: Cell<bool>,
        pub blinks: Cell<u32>,
        pub blinking: RefCell<Option<glib::SourceId>>,
        pub flash: Cell<bool>,
        pub waiting: Cell<bool>,
        pub animating: Cell<bool>,

        /// what screen readers know of the text
        pub spoken: RefCell<Vec<char>>,
        pub spoken_caret: Cell<u32>,

        pub on_out: Listener<Vec<u8>>,
        pub on_event: Listener<Event>,
        pub on_size: Listener<Size>,
        pub on_menu: Listener<(f64, f64)>,
        pub on_paste: Listener<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for View {
        const NAME: &'static str = "SplashTerminalView";
        type Type = super::View;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Accessible, gtk::AccessibleText, gtk::Scrollable);

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("terminal");
            class.set_accessible_role(gtk::AccessibleRole::Terminal);
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for View {
        fn constructed(&self) {
            self.parent_constructed();
            self.zoom.set(1.0);
            let o = self.obj();
            o.set_focusable(true);
            o.set_hexpand(true);
            o.set_vexpand(true);
            o.set_overflow(gtk::Overflow::Hidden);
            o.set_cursor_from_name(Some("text"));
            o.controllers();
        }

        fn dispose(&self) {
            for timer in [&self.autoscroll, &self.blinking] {
                if let Some(t) = timer.take() {
                    t.remove();
                }
            }
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl View {
        /// We always fill what there is.
        fn set_policy(&self, _: gtk::ScrollablePolicy) {}

        fn set_hadjustment(&self, a: Option<gtk::Adjustment>) {
            // lines are as long as the window is wide
            self.hadjustment.replace(a);
        }

        fn set_vadjustment(&self, a: Option<gtk::Adjustment>) {
            if let (Some(old), Some(id)) = (self.vadjustment.take(), self.adjusted.take()) {
                old.disconnect(id);
            }
            if let Some(a) = &a {
                let weak = self.obj().downgrade();
                self.adjusted.replace(Some(a.connect_value_changed(move |a| {
                    if let Some(o) = weak.upgrade() {
                        o.scrolled(a.value());
                    }
                })));
            }
            self.vadjustment.replace(a);
            self.obj().sync_scrollbar();
        }
    }

    impl WidgetImpl for View {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let font = self.font.borrow();
            let (w, h) = font.as_ref().map_or((8.0, 16.0), |f| (f.w, f.h));
            let size = |cell: f32, n: i32| (cell * n as f32) as i32 + 2 * PADDING;
            let (least, natural) = if orientation == gtk::Orientation::Horizontal { (size(w, 4), size(w, 80)) } else { (size(h, 2), size(h, 24)) };
            (least, natural, -1, -1)
        }

        fn size_allocate(&self, w: i32, h: i32, _: i32) {
            self.obj().fit(w, h);
            // the menu belongs to us
            let mut child = self.obj().first_child();
            while let Some(c) = child {
                if let Some(p) = c.downcast_ref::<gtk::Popover>() {
                    p.present();
                }
                child = c.next_sibling();
            }
        }

        fn system_setting_changed(&self, setting: &gtk::SystemSetting) {
            self.parent_system_setting_changed(setting);
            if matches!(setting, gtk::SystemSetting::Dpi | gtk::SystemSetting::FontConfig | gtk::SystemSetting::FontName) {
                self.obj().new_font();
            }
        }

        fn realize(&self) {
            self.parent_realize();
            self.im.set_client_widget(Some(&*self.obj()));
        }

        fn unrealize(&self) {
            self.im.set_client_widget(None::<&gtk::Widget>);
            // they belong to the renderer that goes
            self.lines.borrow_mut().clear();
            self.textures.borrow_mut().clear();
            self.parent_unrealize();
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            self.obj().draw(s);
        }
    }

    impl ScrollableImpl for View {}
    impl AccessibleImpl for View {}

    impl AccessibleTextImpl for View {
        fn contents(&self, start: u32, end: u32) -> Option<glib::Bytes> {
            let text = self.spoken.borrow();
            let end = (end as usize).min(text.len());
            let mut part: String = text[(start as usize).min(end)..end].iter().collect();
            // GTK reads it as a C string
            part.push('\0');
            Some(glib::Bytes::from_owned(part.into_bytes()))
        }

        fn caret_position(&self) -> u32 {
            self.spoken_caret.get()
        }

        fn selection(&self) -> Vec<gtk::AccessibleTextRange> {
            vec![]
        }

        fn attributes(&self, _: u32) -> Vec<(gtk::AccessibleTextRange, glib::GString, glib::GString)> {
            vec![]
        }

        fn default_attributes(&self) -> Vec<(glib::GString, glib::GString)> {
            vec![]
        }

        /// From the start of the word or line to the next one.
        fn contents_at(&self, offset: u32, granularity: gtk::AccessibleTextGranularity) -> Option<(u32, u32, glib::Bytes)> {
            let (from, to) = {
                let text = self.spoken.borrow();
                let at = (offset as usize).min(text.len());
                let ends = |c: char| match granularity {
                    gtk::AccessibleTextGranularity::Character => true,
                    gtk::AccessibleTextGranularity::Word => c.is_whitespace(),
                    _ => c == '\n',
                };
                let from = text[..at].iter().rposition(|c| ends(*c)).map_or(0, |i| i + 1);
                let to = text[at..].iter().position(|c| ends(*c)).map_or(text.len(), |i| at + i + 1);
                (from as u32, to as u32)
            };
            Some((from, to, self.contents(from, to)?))
        }
    }
}

glib::wrapper! {
    pub struct View(ObjectSubclass<imp::View>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::AccessibleText, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}

impl Default for View {
    fn default() -> View {
        glib::Object::new()
    }
}

impl View {
    /// `scrollback`: how many lines to keep above the window.
    pub fn new(scrollback: usize) -> View {
        let v = View::default();
        match Term::new(Size { cols: 80, rows: 24, cell: (8, 16) }, scrollback) {
            Ok(t) => drop(v.imp().term.replace(Some(t))),
            Err(e) => glib::g_critical!("splash", "no terminal: {e}"),
        }
        v
    }

    pub fn connect_out(&self, f: impl Fn(Vec<u8>) + 'static) {
        let _ = self.imp().on_out.set(Box::new(f));
    }

    pub fn connect_event(&self, f: impl Fn(Event) + 'static) {
        let _ = self.imp().on_event.set(Box::new(f));
    }

    /// Columns and rows changed.
    pub fn connect_size(&self, f: impl Fn(Size) + 'static) {
        let _ = self.imp().on_size.set(Box::new(f));
    }

    /// The user asks for the menu, at this place.
    pub fn connect_menu(&self, f: impl Fn((f64, f64)) + 'static) {
        let _ = self.imp().on_menu.set(Box::new(f));
    }

    /// Text that may run commands by itself and was not pasted.
    pub fn connect_unsafe_paste(&self, f: impl Fn(String) + 'static) {
        let _ = self.imp().on_paste.set(Box::new(f));
    }

    /// Does something with the terminal, and then what follows from it.
    pub fn with<T: Default>(&self, f: impl FnOnce(&mut Term) -> T) -> T {
        let result = self.imp().term.borrow_mut().as_mut().map(f).unwrap_or_default();
        self.follow();
        result
    }

    /// Reads without any effects.
    pub fn peek<T: Default>(&self, f: impl FnOnce(&Term) -> T) -> T {
        self.imp().term.borrow().as_ref().map(f).unwrap_or_default()
    }

    pub fn feed(&self, data: &[u8]) {
        self.with(|t| t.feed(data));
    }

    fn follow(&self) {
        let i = self.imp();
        let Some((out, events, held)) = i.term.borrow_mut().as_mut().map(|t| (t.take_out(), t.take_events(), t.is_held())) else { return };
        if !out.is_empty()
            && let Some(f) = i.on_out.get()
        {
            f(out);
        }
        if let Some(f) = i.on_event.get() {
            events.into_iter().for_each(f);
        }
        if held && !i.waiting.replace(true) {
            // should the program forget to go on
            let weak = self.downgrade();
            glib::timeout_add_local_once(Duration::from_millis(1050), move || {
                if let Some(v) = weak.upgrade() {
                    v.imp().waiting.set(false);
                    v.follow();
                }
            });
        }
        self.sync_scrollbar();
        self.queue_draw();
    }

    // ---- looks

    pub fn set_colors(&self, colors: &Colors, dark: bool) {
        self.with(|t| t.set_colors(colors, dark));
    }

    pub fn set_cursor_style(&self, shape: CursorStyle, blink: bool) {
        self.with(|t| t.set_cursor(shape, blink));
        self.show_cursor();
    }

    pub fn set_font(&self, face: &pango::FontDescription) {
        self.imp().face.replace(Some(face.clone()));
        self.new_font();
    }

    pub fn zoom(&self) -> f64 {
        self.imp().zoom.get()
    }

    pub fn set_zoom(&self, zoom: f64) {
        self.imp().zoom.set(zoom);
        self.new_font();
    }

    fn new_font(&self) {
        let i = self.imp();
        let Some(mut face) = i.face.borrow().clone() else { return };
        let size = f64::from(face.size()) * i.zoom.get();
        if face.is_size_absolute() { face.set_absolute_size(size) } else { face.set_size(size as i32) }
        i.font.replace(Some(Font::new(self.create_pango_context(), &face)));
        i.lines.borrow_mut().clear();
        if self.width() > 0 {
            self.fit(self.width(), self.height());
        }
        self.queue_resize();
    }

    /// The size of a cell.
    pub fn cell(&self) -> (f64, f64) {
        self.imp().font.borrow().as_ref().map_or((8.0, 16.0), |f| (f.w.into(), f.h.into()))
    }

    /// As many columns and rows as there is room for.
    fn fit(&self, w: i32, h: i32) {
        let (cw, ch) = self.cell();
        let count = |room: i32, cell: f64| (f64::from(room - 2 * PADDING) / cell).floor().clamp(2.0, 2000.0) as u16;
        let size = Size { cols: count(w, cw), rows: count(h, ch).max(1), cell: (cw as u32, ch as u32) };
        if self.peek(|t| Some(t.size())) == Some(size) {
            return self.sync_scrollbar();
        }
        self.with(|t| t.resize(size));
        if let Some(f) = self.imp().on_size.get() {
            f(size);
        }
    }

    // ---- scrolling

    fn sync_scrollbar(&self) {
        let i = self.imp();
        let Some(a) = i.vadjustment.borrow().clone() else { return };
        let (_, ch) = self.cell();
        let bar = self.peek(|t| Some(t.scrollbar()));
        let Some(bar) = bar.filter(|b| b.len > 0) else { return };
        if bar.offset + bar.len >= bar.total {
            i.part.set(0.0);
        }
        let px = |lines: u64| lines as f64 * ch;
        i.adjusting.set(true);
        a.configure(px(bar.offset) + f64::from(i.part.get()), 0.0, px(bar.total), ch * WHEEL, px(bar.len), px(bar.len));
        i.adjusting.set(false);
    }

    fn scrolled(&self, value: f64) {
        let i = self.imp();
        if i.adjusting.get() {
            return;
        }
        let (_, ch) = self.cell();
        let line = (value / ch).floor();
        i.part.set((value - line * ch).round() as f32);
        if let Some(t) = i.term.borrow_mut().as_mut() {
            t.scroll_to(line.max(0.0) as u64);
        }
        self.queue_draw();
    }

    /// By this many windows.
    pub fn scroll_pages(&self, pages: f64) {
        if let Some(a) = self.vadjustment() {
            a.set_value(a.value() + pages * a.page_size());
        }
    }

    pub fn scroll_to_end(&self, bottom: bool) {
        if let Some(a) = self.vadjustment() {
            a.set_value(if bottom { a.upper() } else { 0.0 });
        }
    }

    // ---- drawing

    fn draw(&self, s: &gtk::Snapshot) {
        let i = self.imp();
        let mut term = i.term.borrow_mut();
        let font = i.font.borrow();
        let (Some(term), Some(font)) = (term.as_mut(), font.as_ref()) else { return };
        let changed = term.refresh();
        let hits = if term.is_searching() {
            if changed {
                term.search_more(Duration::from_millis(2));
            }
            term.hits()
        } else {
            vec![]
        };
        let focused = self.has_focus();
        let (width, height) = (self.width() as f32, self.height() as f32);
        self.load_images(term);
        term.frame(|f| {
            rect(s, &rgba(f.back), 0.0, 0.0, width, height);
            s.save();
            s.push_clip(&graphene::Rect::new(0.0, 0.0, width, height));
            s.translate(&graphene::Point::new(PADDING as f32, PADDING as f32 - i.part.get()));
            self.draw_pictures(s, f, font, Layer::BelowBack);
            self.draw_backs(s, f, font, &hits);
            self.draw_pictures(s, f, font, Layer::BelowText);

            let mut cache = i.lines.borrow_mut();
            // a hollow cursor and links are drawn over it, never into it
            cache.retain(|id, _| f.lines.iter().any(|l| l.id == *id));
            for l in &f.lines {
                let entry = cache.get(&l.id).filter(|(version, _)| *version == l.version).cloned();
                let (_, node) = entry.unwrap_or_else(|| {
                    let part = gtk::Snapshot::new();
                    l.runs.iter().for_each(|r| font.draw(&part, r));
                    let fresh = (l.version, part.to_node());
                    cache.insert(l.id, fresh.clone());
                    fresh
                });
                if let Some(node) = node {
                    s.save();
                    s.translate(&graphene::Point::new(0.0, l.y as f32 * font.h));
                    s.append_node(node);
                    s.restore();
                }
            }
            if i.ctrl.get()
                && let Some((_, spans)) = &*i.link.borrow()
            {
                for (y, from, to) in spans {
                    let y = (*y as f32 * font.h + font.baseline + font.line).round();
                    rect(s, &rgba(f.text), f32::from(*from) * font.w, y, f32::from(to - from + 1) * font.w, font.line);
                }
            }
            self.draw_cursor(s, f, font, focused);
            self.draw_pictures(s, f, font, Layer::AboveText);
            s.pop();
            s.restore();
            if i.flash.get() {
                rect(s, &rgba(f.text).with_alpha(0.15), 0.0, 0.0, width, height);
            }
        });
        if changed {
            self.speak(term);
        }
    }

    fn draw_backs(&self, s: &gtk::Snapshot, f: &Frame, font: &Font, hits: &[Hit]) {
        let fill = |color: &gdk::RGBA, y: i32, from: u16, to: u16| {
            rect(s, color, f32::from(from) * font.w, y as f32 * font.h, f32::from(to - from) * font.w, font.h);
        };
        for l in &f.lines {
            for (from, to, c) in &l.backs {
                fill(&rgba(*c), l.y, *from, *to);
            }
        }
        // libadwaita has a call for this since 1.6
        #[allow(deprecated)]
        let accent = self.style_context().lookup_color("accent_bg_color").unwrap_or(gdk::RGBA::new(0.2, 0.5, 0.9, 1.0));
        for l in &f.lines {
            if let Some((from, to)) = l.selected {
                fill(&accent.with_alpha(0.35), l.y, from, to + 1);
            }
        }
        for h in hits {
            // the yellow of a marker pen; the chosen one stands out
            let color = if h.current { gdk::RGBA::new(1.0, 0.55, 0.0, 0.7) } else { gdk::RGBA::new(1.0, 0.8, 0.0, 0.35) };
            fill(&color, h.y, h.from, h.to + 1);
        }
    }

    fn draw_cursor(&self, s: &gtk::Snapshot, f: &Frame, font: &Font, focused: bool) {
        let i = self.imp();
        let Some(c) = &f.cursor else { return };
        let (x, y) = (f32::from(c.x) * font.w, f32::from(c.y) * font.h);
        self.place_input_method(x, y, font);
        let color = rgba(f.cursor_color);
        let preedit = i.preedit.borrow();
        if !preedit.is_empty() {
            let look = Look { color: f.back, bold: false, italic: false, underline: Underline::Single, underline_color: None, strike: false, overline: false };
            let wide = (font.layout(&preedit, &look).size().0 as f32 / pango::SCALE as f32).ceil();
            // near the edge it goes back over the line
            let x = x.min((self.width() - 2 * PADDING) as f32 - wide).max(0.0);
            rect(s, &color, x, y, wide, font.h);
            s.save();
            s.translate(&graphene::Point::new(x, y));
            font.draw_text(s, &preedit, &look, &rgba(f.back), 0.0, wide, false);
            font.decorate(s, &look, &rgba(f.back), 0.0, wide);
            s.restore();
            return;
        }
        if i.cursor_off.get() && focused {
            return;
        }
        let w = f32::from(c.cols) * font.w;
        match c.shape {
            _ if !focused => hollow(s, &color, x, y, w, font),
            CursorStyle::BlockHollow => hollow(s, &color, x, y, w, font),
            CursorStyle::Bar => rect(s, &color, x, y, font.line + 1.0, font.h),
            CursorStyle::Underline => rect(s, &color, x, y + font.h - font.line - 1.0, w, font.line + 1.0),
            _ => {
                rect(s, &color, x, y, w, font.h);
                if let Some(run) = under(f, c) {
                    s.push_clip(&graphene::Rect::new(x, y, w, font.h));
                    s.save();
                    s.translate(&graphene::Point::new(0.0, y));
                    font.draw(s, &run);
                    s.restore();
                    s.pop();
                }
            }
        }
    }

    fn load_images(&self, term: &mut Term) {
        let i = self.imp();
        let mut textures = i.textures.borrow_mut();
        let wanted: HashMap<u32, u64> = term.frame(|f| f.pictures.iter().map(|p| (p.image, p.generation)).collect());
        textures.retain(|id, _| wanted.contains_key(id));
        if wanted.is_empty() {
            return;
        }
        for (id, generation) in wanted {
            if textures.get(&id).is_some_and(|(g, _)| *g == generation) {
                continue;
            }
            let Some(p) = term.pixels(id).filter(|p| p.width > 0 && p.height > 0) else { continue };
            let bytes = glib::Bytes::from_owned(p.data);
            let t = gdk::MemoryTexture::new(p.width as i32, p.height as i32, gdk::MemoryFormat::R8g8b8a8, &bytes, p.width as usize * 4);
            textures.insert(id, (generation, t.upcast()));
        }
        if let Some(next) = term.animate()
            && !i.animating.replace(true)
        {
            let weak = self.downgrade();
            glib::timeout_add_local_once(next, move || {
                if let Some(v) = weak.upgrade() {
                    v.imp().animating.set(false);
                    v.queue_draw();
                }
            });
        }
    }

    fn draw_pictures(&self, s: &gtk::Snapshot, f: &Frame, font: &Font, layer: Layer) {
        let textures = self.imp().textures.borrow();
        for p in f.pictures.iter().filter(|p| p.layer == layer) {
            let Some((_, t)) = textures.get(&p.image) else { continue };
            let at = graphene::Rect::new(p.col as f32 * font.w + p.offset.0 as f32, p.row as f32 * font.h + p.offset.1 as f32, p.size.0 as f32, p.size.1 as f32);
            let (sx, sy, sw, sh) = p.source;
            if sw == 0 || sh == 0 {
                continue;
            }
            // the whole image, so large that the wanted part fills the place
            let (kx, ky) = (at.width() / sw as f32, at.height() / sh as f32);
            s.push_clip(&at);
            s.append_scaled_texture(t, gsk::ScalingFilter::Trilinear, &graphene::Rect::new(at.x() - sx as f32 * kx, at.y() - sy as f32 * ky, t.width() as f32 * kx, t.height() as f32 * ky));
            s.pop();
        }
    }

    /// Tells screen readers what is different.
    fn speak(&self, term: &Term) {
        let i = self.imp();
        let (text, caret) = term.frame(|f| {
            let (mut text, mut caret) = (Vec::new(), 0);
            for l in f.lines.iter().filter(|l| l.y >= 0) {
                if let Some(c) = f.cursor.as_ref().filter(|c| i32::from(c.y) == l.y) {
                    caret = text.len() + l.cols.iter().take_while(|x| **x < c.x).count();
                }
                let end = l.text.iter().rposition(|c| *c != ' ').map_or(0, |i| i + 1);
                text.extend_from_slice(&l.text[..end]);
                if !l.wrapped {
                    text.push('\n');
                }
            }
            (text, caret as u32)
        });
        let (from, old_to, new_to) = {
            let old = i.spoken.borrow();
            let from = old.iter().zip(&text).take_while(|(a, b)| a == b).count();
            let same = old[from..].iter().rev().zip(text[from..].iter().rev()).take_while(|(a, b)| a == b).count();
            (from as u32, (old.len() - same) as u32, (text.len() - same) as u32)
        };
        // the old text must still be there when it is said to go
        if old_to > from {
            self.update_contents(gtk::AccessibleTextContentChange::Remove, from, old_to);
        }
        i.spoken.replace(text);
        if new_to > from {
            self.update_contents(gtk::AccessibleTextContentChange::Insert, from, new_to);
        }
        if i.spoken_caret.replace(caret) != caret {
            self.update_caret_position();
        }
    }

    // ---- the cursor

    /// Visible now, and it starts to blink again.
    fn show_cursor(&self) {
        let i = self.imp();
        i.cursor_off.set(false);
        i.blinks.set(0);
        if let Some(t) = i.blinking.take() {
            t.remove();
        }
        self.queue_draw();
        if !self.has_focus() || !self.settings().is_gtk_cursor_blink() {
            return;
        }
        let weak = self.downgrade();
        i.blinking.replace(Some(glib::timeout_add_local(BLINK, move || {
            let Some(v) = weak.upgrade() else { return glib::ControlFlow::Break };
            let i = v.imp();
            let blinks = v.peek(|t| t.frame(|f| f.cursor.as_ref().is_some_and(|c| c.blinking)));
            let off = blinks && !i.cursor_off.get();
            if i.cursor_off.replace(off) != off {
                v.queue_draw();
            }
            i.blinks.set(i.blinks.get() + 1);
            if i.blinks.get() >= BLINKS && !off {
                i.blinking.take();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        })));
    }

    /// Light for a moment: the bell, for who does not hear it.
    pub fn flash(&self) {
        self.imp().flash.set(true);
        self.queue_draw();
        let weak = self.downgrade();
        glib::timeout_add_local_once(Duration::from_millis(120), move || {
            if let Some(v) = weak.upgrade() {
                v.imp().flash.set(false);
                v.queue_draw();
            }
        });
    }

    // ---- copy and paste

    pub fn selected(&self) -> Option<String> {
        self.peek(Term::selected)
    }

    pub fn copy(&self) {
        if let Some(text) = self.selected() {
            self.clipboard().set_text(&text);
        }
    }

    /// From the clipboard, or from what was selected last.
    pub fn paste(&self, primary: bool) {
        let from = if primary { self.primary_clipboard() } else { self.clipboard() };
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            if let (Ok(Some(text)), Some(v)) = (from.read_text_future().await, weak.upgrade()) {
                v.paste_text(&text, false);
            }
        });
    }

    /// `sure`: the user saw that it can run commands.
    pub fn paste_text(&self, text: &str, sure: bool) {
        if self.with(|t| {
            let done = t.paste(text, sure);
            if done {
                t.scroll_to_bottom();
            }
            done
        }) {
            self.show_cursor();
        } else if let Some(f) = self.imp().on_paste.get() {
            f(text.into());
        }
    }

    // ---- input

    /// The address under the pointer.
    pub fn link(&self) -> Option<String> {
        self.imp().link.borrow().as_ref().map(|(uri, _)| uri.clone())
    }

    fn inside(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (x - f64::from(PADDING), y - f64::from(PADDING) + f64::from(self.imp().part.get()))
    }

    /// Whether the mouse is for the program. With Shift it is for us.
    fn for_program(&self, state: gdk::ModifierType) -> bool {
        self.peek(Term::wants_mouse) && !state.contains(gdk::ModifierType::SHIFT_MASK)
    }

    fn controllers(&self) {
        let weak = self.downgrade();
        macro_rules! with_view {
            (|$v:ident $(, $arg:ident)*| $body:expr) => {{
                let weak = weak.clone();
                move |$($arg),*| if let Some($v) = weak.upgrade() { $body } else { Default::default() }
            }};
        }
        let im = &self.imp().im;
        im.connect_commit(with_view!(|v, _im, text| v.committed(text)));
        im.connect_preedit_changed(with_view!(|v, im| {
            v.imp().preedit.replace(im.preedit_string().0.into());
            v.queue_draw();
        }));
        im.connect_preedit_end(with_view!(|v, _im| {
            v.imp().preedit.take();
            v.queue_draw();
        }));

        let keys = gtk::EventControllerKey::new();
        let w = weak.clone();
        keys.connect_key_pressed(move |c, sym, code, state| w.upgrade().map_or(glib::Propagation::Proceed, |v| v.pressed(c.current_event(), sym, code, state)));
        keys.connect_key_released(with_view!(|v, c, sym, code, state| {
            if let Some(e) = c.current_event() {
                v.imp().im.filter_keypress(&e);
                v.key(&e, sym, code, state, Action::Release, keys::text(sym));
            }
        }));
        let w = weak.clone();
        keys.connect_modifiers(move |_, state| {
            if let Some(v) = w.upgrade() {
                v.hover(state);
            }
            glib::Propagation::Proceed
        });
        self.add_controller(keys);

        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(with_view!(|v, _c| {
            v.imp().im.focus_in();
            v.with(|t| t.focus(true));
            v.show_cursor();
        }));
        focus.connect_leave(with_view!(|v, _c| {
            v.imp().im.focus_out();
            v.with(|t| t.focus(false));
            v.show_cursor();
        }));
        self.add_controller(focus);

        let click = gtk::GestureClick::builder().button(0).build();
        click.connect_pressed(with_view!(|v, g, _n, x, y| v.button(g, (x, y))));
        click.connect_released(with_view!(|v, g, _n, x, y| v.let_go(g.current_event_state(), (x, y))));
        // dragged further than a click: the motion controller goes on
        click.connect_unpaired_release(with_view!(|v, g, x, y, _b, _s| v.let_go(g.current_event_state(), (x, y))));
        self.add_controller(click);

        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(with_view!(|v, c, x, y| v.moved((x, y), c.current_event_state())));
        motion.connect_leave(with_view!(|v, _c| {
            v.imp().link.take();
            v.queue_draw();
        }));
        self.add_controller(motion);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = weak.clone();
        scroll.connect_scroll(move |c, _, dy| w.upgrade().map_or(glib::Propagation::Proceed, |v| v.wheel(dy, c.unit(), c.current_event_state())));
        self.add_controller(scroll);

        let hold = gtk::GestureLongPress::builder().touch_only(true).build();
        hold.connect_pressed(with_view!(|v, _g, x, y| v.menu((x, y))));
        self.add_controller(hold);

        let drop = gtk::DropTarget::builder().actions(gdk::DragAction::COPY).build();
        drop.set_types(&[gdk::FileList::static_type(), gio::File::static_type(), glib::Type::STRING]);
        let w = weak.clone();
        drop.connect_drop(move |_, value, _, _| {
            let Some(v) = w.upgrade() else { return false };
            let files = value.get::<gdk::FileList>().map(|l| l.files()).or_else(|_| value.get::<gio::File>().map(|f| vec![f]));
            let text = match files {
                Ok(files) => files.iter().filter_map(FileExt::path).map(|p| crate::pty::quote(&p) + " ").collect(),
                Err(_) => value.get::<String>().unwrap_or_default(),
            };
            v.grab_focus();
            v.paste_text(&text, false);
            !text.is_empty()
        });
        self.add_controller(drop);
    }

    /// Text from an input method, or from a dead key.
    fn committed(&self, text: &str) {
        let i = self.imp();
        i.preedit.take();
        if let Some(c) = i.committed.borrow_mut().as_mut() {
            c.push_str(text);
            return;
        }
        // not from a key: an emoji that was picked, or handwriting
        self.with(|t| {
            t.send(text.as_bytes());
            t.scroll_to_bottom();
        });
    }

    fn pressed(&self, event: Option<gdk::Event>, sym: gdk::Key, code: u32, state: gdk::ModifierType) -> glib::Propagation {
        let Some(event) = event else { return glib::Propagation::Proceed };
        let i = self.imp();
        let composing = !i.preedit.borrow().is_empty();
        i.committed.replace(Some(String::new()));
        let taken = i.im.filter_keypress(&event);
        let made = i.committed.take().unwrap_or_default();
        if taken && made.is_empty() {
            // half of an é
            return glib::Propagation::Stop;
        }
        let plain = keys::text(sym);
        if taken && (composing || made.chars().nth(1).is_some() || (Some(&made) != plain.as_ref() && plain.is_some())) {
            // words, which no key stands for
            self.committed(&made);
            self.show_cursor();
            return glib::Propagation::Stop;
        }
        let text = if taken { Some(made) } else { plain };
        if self.key(&event, sym, code, state, Action::Press, text) { glib::Propagation::Stop } else { glib::Propagation::Proceed }
    }

    fn key(&self, event: &gdk::Event, sym: gdk::Key, code: u32, state: gdk::ModifierType, action: Action, text: Option<String>) -> bool {
        let Some(e) = event.downcast_ref::<gdk::KeyEvent>() else { return false };
        let layout = e.layout() as i32;
        let unshifted = self.display().map_keycode(code).and_then(|all| all.into_iter().find(|(k, _)| k.group() == layout && k.level() == 0)).and_then(|(_, k)| k.to_unicode()).filter(|c| !c.is_control());
        let p = Press { key: keys::key(sym, code), action, mods: keys::mods(state), consumed: keys::mods(e.consumed_modifiers()), text, unshifted };
        self.type_key(&p)
    }

    /// Whether the program got anything.
    pub fn type_key(&self, p: &Press) -> bool {
        let modifier = matches!(p.key, Key::ShiftLeft | Key::ShiftRight | Key::ControlLeft | Key::ControlRight | Key::AltLeft | Key::AltRight | Key::MetaLeft | Key::MetaRight | Key::CapsLock | Key::NumLock);
        let sent = self.with(|t| {
            let sent = t.key(p);
            if sent && p.action != Action::Release && !modifier {
                t.scroll_to_bottom();
                t.select_none();
            }
            sent
        });
        if sent {
            self.show_cursor();
        }
        sent
    }

    fn button(&self, g: &gtk::GestureClick, at: (f64, f64)) {
        let i = self.imp();
        self.grab_focus();
        let state = g.current_event_state();
        let button = g.current_button();
        i.pointer.set(at);
        if self.for_program(state) {
            let b = match button {
                1 => mouse::Button::Left,
                2 => mouse::Button::Middle,
                3 => mouse::Button::Right,
                _ => return,
            };
            i.down.set(Some(b));
            return self.with(|t| t.mouse(mouse::Action::Press, Some(b), true, keys::mods(state), self.inside(at)));
        }
        match button {
            1 if state.contains(gdk::ModifierType::CONTROL_MASK) && self.open_link() => {}
            1 => {
                i.selecting.set(true);
                let more = state.contains(gdk::ModifierType::SHIFT_MASK) && self.selected().is_some();
                self.with(|t| if more { t.select_to(self.inside(at), false); } else { t.select_from(self.inside(at)) });
            }
            2 => self.paste(true),
            3 => self.menu(at),
            _ => {}
        }
    }

    fn let_go(&self, state: gdk::ModifierType, at: (f64, f64)) {
        let i = self.imp();
        if let Some(b) = i.down.take() {
            self.with(|t| t.mouse(mouse::Action::Release, Some(b), false, keys::mods(state), self.inside(at)));
        }
        if i.selecting.replace(false) {
            if let Some(t) = i.autoscroll.take() {
                t.remove();
            }
            self.with(|t| t.select_end(self.inside(at)));
            if let Some(text) = self.selected() {
                self.primary_clipboard().set_text(&text);
            }
        }
    }

    fn moved(&self, at: (f64, f64), state: gdk::ModifierType) {
        let i = self.imp();
        // GTK also tells when the window under the pointer changed
        if i.pointer.replace(at) == at {
            return;
        }
        if i.selecting.get() {
            i.block.set(state.contains(gdk::ModifierType::ALT_MASK));
            let beyond = self.with(|t| t.select_to(self.inside(at), i.block.get()));
            if !beyond {
                if let Some(t) = i.autoscroll.take() {
                    t.remove();
                }
            } else if i.autoscroll.borrow().is_none() {
                let weak = self.downgrade();
                i.autoscroll.replace(Some(glib::timeout_add_local(Duration::from_millis(40), move || {
                    let Some(v) = weak.upgrade() else { return glib::ControlFlow::Break };
                    let i = v.imp();
                    if v.with(|t| t.select_scroll(v.inside(i.pointer.get()), i.block.get())) {
                        return glib::ControlFlow::Continue;
                    }
                    i.autoscroll.take();
                    glib::ControlFlow::Break
                })));
            }
            return;
        }
        if self.for_program(state) || i.down.get().is_some() {
            self.with(|t| t.mouse(mouse::Action::Motion, i.down.get(), i.down.get().is_some(), keys::mods(state), self.inside(at)));
        }
        self.hover(state);
    }

    /// The pointer and the link under it.
    fn hover(&self, state: gdk::ModifierType) {
        let i = self.imp();
        let link = self.peek(|t| t.link_at(self.inside(i.pointer.get()))).filter(|(uri, _)| crate::links::opens(uri));
        let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
        let open = ctrl && link.is_some();
        let before = i.ctrl.replace(ctrl);
        if i.link.replace(link) != *i.link.borrow() || before != ctrl {
            self.queue_draw();
        }
        let name = if open {
            "pointer".into()
        } else if self.for_program(state) {
            pointer_name(self.peek(|t| Some(t.pointer())))
        } else {
            "text".into()
        };
        if self.cursor().and_then(|c| c.name()).is_none_or(|n| n != name) {
            self.set_cursor_from_name(Some(&name));
        }
    }

    pub fn open_link(&self) -> bool {
        let Some(uri) = self.link() else { return false };
        let window = self.root().and_downcast::<gtk::Window>();
        gtk::UriLauncher::new(&uri).launch(window.as_ref(), gio::Cancellable::NONE, move |r| {
            if let Err(e) = r {
                glib::g_message!("splash", "cannot open {uri}: {e}");
            }
        });
        true
    }

    fn menu(&self, at: (f64, f64)) {
        self.imp().pointer.set(at);
        self.hover(gdk::ModifierType::empty());
        if let Some(f) = self.imp().on_menu.get() {
            f(at);
        }
    }

    fn wheel(&self, dy: f64, unit: gdk::ScrollUnit, state: gdk::ModifierType) -> glib::Propagation {
        let i = self.imp();
        if !self.for_program(state) && !self.peek(Term::is_alternate) {
            // the scrolled window around us does it, with its own feeling
            i.wheel.set(0.0);
            return glib::Propagation::Proceed;
        }
        let lines = if unit == gdk::ScrollUnit::Wheel { dy * WHEEL } else { dy / self.cell().1 };
        let all = i.wheel.get() + lines;
        i.wheel.set(all.fract());
        let whole = all.trunc() as i32;
        if whole != 0 {
            self.with(|t| t.wheel(whole, keys::mods(state), self.inside(i.pointer.get())));
        }
        glib::Propagation::Stop
    }

    /// The list of words appears where one types.
    fn place_input_method(&self, x: f32, y: f32, font: &Font) {
        let i = self.imp();
        let at = (x as i32 + PADDING, y as i32 + PADDING);
        if i.im_at.replace(at) != at {
            i.im.set_cursor_location(&gdk::Rectangle::new(at.0, at.1, font.w as i32, font.h as i32));
        }
    }
}

fn hollow(s: &gtk::Snapshot, color: &gdk::RGBA, x: f32, y: f32, w: f32, font: &Font) {
    let line = font.line;
    rect(s, color, x, y, w, line);
    rect(s, color, x, y + font.h - line, w, line);
    rect(s, color, x, y + line, line, font.h - 2.0 * line);
    rect(s, color, x + w - line, y + line, line, font.h - 2.0 * line);
}

/// The character under a block cursor, in the colour of the background.
fn under(f: &Frame, c: &Cursor) -> Option<Run> {
    let line = f.lines.iter().find(|l| l.y == i32::from(c.y))?;
    let run = line.runs.iter().find(|r| (r.x..r.x + r.cols).contains(&c.x))?;
    let mut run = run.clone();
    if run.narrow {
        run.text = run.text.chars().nth(usize::from(c.x - run.x))?.into();
        (run.x, run.cols) = (c.x, 1);
    }
    run.look.color = f.back;
    run.look.underline_color = None;
    Some(run)
}

/// The names of CSS, which are also those of the program.
fn pointer_name(p: Option<crate::term::Pointer>) -> String {
    let name = format!("{:?}", p.unwrap_or(crate::term::Pointer::Text));
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        let edge = c.is_uppercase() && i > 0;
        // NeResize is ne-resize
        if edge {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointers() {
        use crate::term::Pointer as P;
        assert_eq!(pointer_name(Some(P::NeResize)), "ne-resize");
        assert_eq!(pointer_name(Some(P::NotAllowed)), "not-allowed");
        assert_eq!(pointer_name(None), "text");
    }
}
