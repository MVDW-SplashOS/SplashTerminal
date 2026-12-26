//! A tab: a program on a pseudo-terminal, and the view of it.

use crate::palettes;
use crate::pty::{self, Pty, Running, Size};
use crate::settings::Settings;
use crate::term::Event;
use crate::view::View;
use adw::prelude::*;
use gtk::{gio, glib, pango};
use libghostty_vt::terminal::CursorStyle;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

/// After drawing, which has 120, so that a flood of text cannot stop it.
const READING: i32 = 130;
/// Commands of this long are worth a message when they are done.
const LONG: Duration = Duration::from_secs(10);

/// What the window must do for a tab.
pub enum Wish {
    /// title, folder, running command or progress changed
    Look,
    Close,
    Bell,
    Copied,
    Notify { title: String, body: String },
    Menu((f64, f64)),
    UnsafePaste(String),
}

type Wisher = Box<dyn Fn(&Rc<Tab>, Wish)>;

pub struct Tab {
    pub root: gtk::Box,
    pub view: View,
    pub banner: adw::Banner,
    progress: gtk::ProgressBar,
    pub percent: Cell<Option<i32>>,
    pty: RefCell<Option<Pty>>,
    argv: Vec<OsString>,
    custom: bool,
    folder: RefCell<Option<PathBuf>>,
    started: Cell<Instant>,
    waiting: RefCell<VecDeque<u8>>,
    writer: RefCell<Option<glib::SourceId>>,
    reader: RefCell<Option<glib::SourceId>>,
    size: Cell<Option<Size>>,
    /// what the program calls itself, or the user's own name for it
    title: RefCell<String>,
    fixed: Option<String>,
    running: RefCell<Option<(Running, Instant)>>,
    root_shell: Cell<bool>,
    /// the program is done, and the tab can go
    over: Cell<bool>,
    wish: OnceCell<Wisher>,
}

impl Tab {
    pub fn new(command: Option<Vec<OsString>>, folder: Option<PathBuf>, title: Option<String>, zoom: f64) -> Rc<Tab> {
        let settings = Settings::shared();
        let custom = command.or_else(|| pty::split(&settings.string("command")));
        let argv = custom.clone().unwrap_or_else(|| vec![pty::shell().into()]);
        let view = View::new(settings.int("scrollback").try_into().unwrap_or(0));
        view.set_zoom(zoom);
        let scrolled = gtk::ScrolledWindow::builder().child(&view).hscrollbar_policy(gtk::PolicyType::Never).build();
        // the frame knows where the scrollbar is by lines, not by touch
        scrolled.set_kinetic_scrolling(true);
        let progress = gtk::ProgressBar::builder().valign(gtk::Align::Start).visible(false).can_target(false).build();
        progress.add_css_class("osd");
        let overlay = gtk::Overlay::builder().child(&scrolled).build();
        overlay.add_overlay(&progress);
        let banner = adw::Banner::builder().button_label("_Restart").use_markup(false).build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&banner);
        root.append(&overlay);
        let t = Rc::new(Tab {
            root,
            view,
            banner,
            progress,
            percent: Cell::default(),
            pty: RefCell::default(),
            argv,
            custom: custom.is_some(),
            folder: RefCell::new(folder),
            started: Cell::new(Instant::now()),
            waiting: RefCell::default(),
            writer: RefCell::default(),
            reader: RefCell::default(),
            size: Cell::default(),
            title: RefCell::default(),
            fixed: title,
            running: RefCell::default(),
            root_shell: Cell::default(),
            over: Cell::default(),
            wish: OnceCell::new(),
        });
        t.connect();
        t.apply_settings();
        t
    }

    pub fn connect_wish(&self, f: impl Fn(&Rc<Tab>, Wish) + 'static) {
        let _ = self.wish.set(Box::new(f));
    }

    fn wish(self: &Rc<Self>, w: Wish) {
        if let Some(f) = self.wish.get() {
            f(self, w);
        }
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let on = move |f: fn(&Rc<Tab>)| {
            let weak = weak.clone();
            move || weak.upgrade().iter().for_each(f)
        };
        let weak = || Rc::downgrade(self);
        let with = |w: &Weak<Tab>, f: &dyn Fn(&Rc<Tab>)| w.upgrade().iter().for_each(f);
        let w = weak();
        self.view.connect_out(move |data| with(&w, &|t| t.write(&data)));
        let w = weak();
        self.view.connect_event(move |e| with(&w, &|t| t.event(e.clone())));
        let w = weak();
        self.view.connect_menu(move |at| with(&w, &|t| t.wish(Wish::Menu(at))));
        let w = weak();
        self.view.connect_unsafe_paste(move |text| with(&w, &|t| t.wish(Wish::UnsafePaste(text.clone()))));
        let w = weak();
        self.view.connect_size(move |size| {
            with(&w, &|t| {
                t.size.set(Some(size));
                match &*t.pty.borrow() {
                    Some(p) => return p.resize(size),
                    None if t.reader.borrow().is_some() || t.banner.is_revealed() => return,
                    None => {}
                }
                // now that the size is known; a program that starts with
                // another one draws its first screen twice
                t.start();
            });
        });
        let restart = on(|t| {
            t.banner.set_revealed(false);
            t.view.with(|v| v.feed(b"\x1b[!p\r\n"));
            t.start();
            t.view.grab_focus();
        });
        self.banner.connect_button_clicked(move |_| restart());
        let w = weak();
        glib::timeout_add_local(Duration::from_secs(1), move || {
            let Some(t) = w.upgrade() else { return glib::ControlFlow::Break };
            t.look();
            glib::ControlFlow::Continue
        });
        let w = weak();
        Settings::shared().connect(move || w.upgrade().inspect(|t| t.apply_settings()).is_some());
        let w = weak();
        let style = adw::StyleManager::default();
        let id = RefCell::new(None);
        let id = Rc::new(id);
        let mine = id.clone();
        id.replace(Some(style.connect_dark_notify(move |style| match w.upgrade() {
            Some(t) => t.apply_colors(),
            None => {
                if let Some(id) = mine.take() {
                    style.disconnect(id);
                }
            }
        })));
    }

    fn apply_colors(&self) {
        let palette = palettes::find(&Settings::shared().string("palette"));
        let dark = adw::StyleManager::default().is_dark();
        self.view.set_colors(if dark { &palette.dark } else { &palette.light }, dark);
    }

    fn apply_settings(&self) {
        let s = Settings::shared();
        self.apply_colors();
        self.view.set_font(&font(&s.string("font")));
        let shape = match s.string("cursor").as_str() {
            "bar" => CursorStyle::Bar,
            "underline" => CursorStyle::Underline,
            _ => CursorStyle::Block,
        };
        self.view.set_cursor_style(shape, s.bool("blink"));
    }

    // ---- the program

    fn start(self: &Rc<Self>) {
        let Some(size) = self.size.get() else { return };
        self.started.set(Instant::now());
        let pty = match Pty::spawn(&self.argv, self.folder.borrow().clone(), size) {
            Ok(p) => p,
            Err(e) => {
                let name = self.argv.first().map(|a| a.to_string_lossy().into_owned()).unwrap_or_default();
                return self.stopped(&format!("Cannot run {name}: {e}"));
            }
        };
        let (fd, pid) = (pty.raw_fd(), pty.pid);
        self.pty.replace(Some(pty));
        let weak = Rc::downgrade(self);
        let id = glib::unix_fd_add_local_full(fd, glib::Priority::from(READING), glib::IOCondition::IN | glib::IOCondition::HUP | glib::IOCondition::ERR, move |_, _| {
            let Some(t) = weak.upgrade() else { return glib::ControlFlow::Break };
            if t.read(Duration::from_millis(8)) {
                return glib::ControlFlow::Continue;
            }
            t.reader.take();
            glib::ControlFlow::Break
        });
        self.reader.replace(Some(id));
        let weak = Rc::downgrade(self);
        glib::child_watch_add_local(glib::Pid(pid), move |_, status| {
            if let Some(t) = weak.upgrade() {
                t.exited(status);
            }
        });
        self.wish(Wish::Look);
    }

    /// Whether there can be more.
    fn read(&self, budget: Duration) -> bool {
        let end = Instant::now() + budget;
        let mut buf = [0; 65536];
        loop {
            // the kernel gives a few KB at a time; for the view one big piece
            // is less work than many
            let (mut n, mut open, mut empty) = (0, true, false);
            while n < buf.len() && open && !empty {
                match self.pty.borrow().as_ref().map(|p| p.read(&mut buf[n..])) {
                    Some(Ok(0)) => empty = true,
                    Some(Ok(more)) => n += more,
                    _ => open = false,
                }
            }
            if n > 0 {
                self.view.feed(&buf[..n]);
            }
            // a program that writes a lot is back in no time: without waiting
            // for it, every few KB would cost the drawing of a window
            let flood = n >= 4000 && self.pty.borrow().as_ref().is_some_and(|p| p.wait(1));
            if !open || Instant::now() >= end || (empty && !flood) {
                return open;
            }
        }
    }

    fn write(self: &Rc<Self>, data: &[u8]) {
        self.waiting.borrow_mut().extend(data);
        if self.writer.borrow().is_none() && !self.write_some() {
            let Some(fd) = self.pty.borrow().as_ref().map(Pty::raw_fd) else { return };
            let weak = Rc::downgrade(self);
            let id = glib::unix_fd_add_local(fd, glib::IOCondition::OUT | glib::IOCondition::HUP | glib::IOCondition::ERR, move |_, _| {
                let Some(t) = weak.upgrade() else { return glib::ControlFlow::Break };
                if t.write_some() {
                    t.writer.take();
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
            self.writer.replace(Some(id));
        }
    }

    /// Whether all of it went out, or nobody reads it any more.
    fn write_some(&self) -> bool {
        let pty = self.pty.borrow();
        let mut waiting = self.waiting.borrow_mut();
        while !waiting.is_empty() {
            match pty.as_ref().map(|p| p.write(waiting.as_slices().0)) {
                Some(Ok(0)) => return false,
                Some(Ok(n)) => drop(waiting.drain(..n)),
                _ => waiting.clear(),
            }
        }
        true
    }

    fn exited(self: &Rc<Self>, status: i32) {
        // its last words
        self.read(Duration::from_millis(100));
        self.hang_up();
        let code = if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { 128 + libc::WTERMSIG(status) };
        // a shell ends with the status of its last command, which says nothing
        let odd = self.custom || self.started.get().elapsed() < Duration::from_secs(1);
        if code == 0 || !odd {
            self.over.set(true);
            return self.wish(Wish::Close);
        }
        self.stopped(&if libc::WIFEXITED(status) { format!("The command ended with status {code}") } else { format!("The command was stopped by signal {}", libc::WTERMSIG(status)) });
    }

    fn stopped(self: &Rc<Self>, why: &str) {
        self.banner.set_title(why);
        self.banner.set_revealed(true);
        self.running.take();
        self.wish(Wish::Look);
    }

    /// Lets go of the program; it hears that its window is gone.
    pub fn hang_up(&self) {
        for source in [self.reader.take(), self.writer.take()].into_iter().flatten() {
            source.remove();
        }
        self.waiting.borrow_mut().clear();
        if let Some(p) = self.pty.take() {
            let folder = p.cwd();
            if folder.is_some() {
                self.folder.replace(folder);
            }
            p.hang_up();
        }
    }

    // ---- what it shows

    fn event(self: &Rc<Self>, e: Event) {
        match e {
            Event::Title(t) => {
                self.title.replace(t);
                self.look();
                self.wish(Wish::Look);
            }
            Event::Bell => self.wish(Wish::Bell),
            Event::Copy { primary, text } => {
                if primary {
                    self.view.primary_clipboard().set_text(&text);
                } else {
                    self.view.clipboard().set_text(&text);
                    self.wish(Wish::Copied);
                }
            }
            Event::Notify { title, body } => {
                let title = if title.is_empty() { self.title() } else { title };
                self.wish(Wish::Notify { title, body });
            }
            Event::Progress(p) => {
                self.percent.set(p);
                self.progress.set_visible(p.is_some());
                match p {
                    Some(-1) => self.progress.pulse(),
                    Some(p) => self.progress.set_fraction(f64::from(p) / 100.0),
                    None => {}
                }
                self.wish(Wish::Look);
            }
        }
    }

    /// Looks at what runs; the kernel does not tell.
    pub fn look(self: &Rc<Self>) {
        let (now, root, cwd) = match &*self.pty.borrow() {
            Some(p) => (p.running(), p.root(), p.cwd()),
            None => return,
        };
        let mut changed = self.root_shell.replace(root) != root;
        if cwd.is_some() && cwd != *self.folder.borrow() {
            self.folder.replace(cwd);
            changed = true;
        }
        if self.percent.get() == Some(-1) {
            self.progress.pulse();
        }
        let before = self.running.borrow().clone();
        if before.as_ref().map(|(r, _)| r.pid) != now.as_ref().map(|r| r.pid) {
            self.running.replace(now.clone().map(|r| (r, Instant::now())));
            changed = true;
            // to the prompt, and not to the next in a script
            if let (Some((r, since)), None) = (before, &now)
                && since.elapsed() >= LONG
                && Settings::shared().bool("notify")
            {
                self.wish(Wish::Notify { title: "Command Finished".into(), body: r.line() });
            }
        }
        if changed {
            self.wish(Wish::Look);
        }
    }

    pub fn title(&self) -> String {
        if let Some(t) = self.fixed.clone().or_else(|| Some(self.title.borrow().clone())).filter(|t| !t.trim().is_empty()) {
            return t;
        }
        if let Some((r, _)) = &*self.running.borrow() {
            return r.name().into();
        }
        self.folder().as_deref().map_or("Terminal".into(), short)
    }

    pub fn folder(&self) -> Option<PathBuf> {
        self.folder.borrow().clone()
    }

    /// The command that closing would stop.
    pub fn busy(&self) -> Option<String> {
        self.pty.borrow().as_ref().and_then(Pty::running).map(|r| r.line())
    }

    pub fn is_over(&self) -> bool {
        self.over.get()
    }

    pub fn is_root(&self) -> bool {
        self.root_shell.get()
    }

    pub fn is_remote(&self) -> bool {
        self.running.borrow().as_ref().is_some_and(|(r, _)| r.remote())
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        self.hang_up();
    }
}

/// ~/Projects
pub fn short(folder: &Path) -> String {
    let home = glib::home_dir();
    match folder.strip_prefix(&home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => folder.display().to_string(),
    }
}

/// The user's font, or the one the desktop uses for code.
pub fn font(name: &str) -> pango::FontDescription {
    let system = || {
        let source = gio::SettingsSchemaSource::default()?;
        source.lookup("org.gnome.desktop.interface", true)?.has_key("monospace-font-name").then(|| gio::Settings::new("org.gnome.desktop.interface").string("monospace-font-name").to_string())
    };
    let name = if name.trim().is_empty() { system().unwrap_or_default() } else { name.into() };
    let mut f = pango::FontDescription::from_string(if name.is_empty() { "Monospace 11" } else { &name });
    if f.size() == 0 {
        f.set_size(11 * pango::SCALE);
    }
    if f.family().is_none() {
        f.set_family("Monospace");
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let home = glib::home_dir();
        assert_eq!(short(&home), "~");
        assert_eq!(short(&home.join("a/b")), "~/a/b");
        assert_eq!(short("/usr".as_ref()), "/usr");
        let f = font("Noto Sans Mono 9");
        assert_eq!((f.family().unwrap().as_str(), f.size()), ("Noto Sans Mono", 9 * pango::SCALE));
        assert_eq!(font("Noto Sans Mono").size(), 11 * pango::SCALE);
    }
}
