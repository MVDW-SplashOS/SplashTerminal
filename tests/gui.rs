//! The windows under Xvfb, with a real shell in a home of its own.

use adw::prelude::*;
use gtk::{gio, glib};
use libghostty_vt::key::{Action, Key, Mods};
use splash_terminal::args::Args;
use splash_terminal::gui::{self, Window};
use splash_terminal::settings::Settings;
use splash_terminal::tab::Tab;
use splash_terminal::term::Press;
use splash_terminal::ui;
use std::rc::Rc;
use std::time::{Duration, Instant};

fn settle(ms: u64) {
    let ctx = glib::MainContext::default();
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        while ctx.iteration(false) {}
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[track_caller]
fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "waited in vain: {what}");
        settle(10);
    }
}

/// `SPLASH_SHOTS=<dir>`: keep pictures of the windows.
fn shot(w: &impl IsA<gtk::Widget>, name: &str) {
    if let Some(dir) = std::env::var_os("SPLASH_SHOTS") {
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        w.queue_draw();
        assert!((0..40).any(|_| {
            settle(50);
            ui::screenshot(w, &path)
        }));
    }
}

/// Warnings and criticals from GTK fail the test.
fn strict() {
    glib::log_set_writer_func(|level, fields| {
        if matches!(level, glib::LogLevel::Critical | glib::LogLevel::Warning) {
            let msg = fields.iter().find(|f| f.key() == "MESSAGE").and_then(|f| f.value_str()).unwrap_or("").to_string();
            // the test display has no portals and no notification daemon; the
            // last is of GTK 4.24 on Xwayland
            if !["portal", "Vulkan", "EGL", "a11y", "accessib", "dconf", "org.freedesktop.Notifications", "session bus", "gdk_frame_timings_submitted"].iter().any(|s| msg.contains(s)) {
                eprintln!("GTK complained: {msg}\n{}", std::backtrace::Backtrace::force_capture());
                std::process::abort();
            }
        }
        glib::LogWriterOutput::Handled
    });
}

#[track_caller]
fn act(w: &Window, name: &str) {
    gtk::prelude::WidgetExt::activate_action(&w.window, name, None).unwrap_or_else(|_| panic!("no action {name}"));
}

fn text(t: &Tab) -> String {
    t.view.peek(|v| v.everything())
}

#[track_caller]
fn shows(t: &Tab, wanted: &str) {
    let end = Instant::now() + Duration::from_secs(10);
    while !text(t).contains(wanted) {
        assert!(Instant::now() < end, "no {wanted:?} in:\n{}", text(t));
        settle(10);
    }
}

/// The shell waits for a line.
fn prompt(t: &Tab) {
    until("a prompt", || text(t).trim_end().ends_with('$'));
    settle(30);
}

fn press(t: &Tab, key: Key, mods: Mods, c: Option<char>) {
    t.view.type_key(&Press { key, action: Action::Press, mods, consumed: Mods::empty(), text: c.map(Into::into), unshifted: c });
}

#[track_caller]
fn say(t: &Tab, line: &str) {
    t.view.paste_text(line, true);
    press(t, Key::Enter, Mods::empty(), None);
}

#[track_caller]
fn dialog(w: &Window) -> adw::AlertDialog {
    until("a question", || w.window.visible_dialog().is_some());
    w.window.visible_dialog().unwrap().downcast().unwrap()
}

#[track_caller]
fn answer(w: &Window, response: &str) {
    let d = dialog(w);
    d.emit_by_name::<()>("response", &[&response]);
    d.force_close();
    settle(300);
}

fn main() {
    strict();
    let home = std::env::temp_dir().join(format!("splash-terminal-{}", std::process::id()));
    std::fs::create_dir_all(home.join("Projects")).unwrap();
    // an sh that is really bash would wait for enter after a paste
    std::fs::write(home.join("inputrc"), "set enable-bracketed-paste off\n").unwrap();
    for (name, value) in [("HOME", home.clone()), ("XDG_CONFIG_HOME", home.join("config")), ("XDG_DATA_HOME", home.join("data")), ("SHELL", std::env::var_os("SPLASH_SHELL").unwrap_or("/bin/sh".into()).into()), ("PS1", "$ ".into()), ("INPUTRC", home.join("inputrc"))] {
        // no other thread runs yet
        unsafe { std::env::set_var(name, value) };
    }
    unsafe { std::env::remove_var("ENV") };
    glib::set_prgname(Some("splash-terminal"));
    adw::init().expect("a display");
    let app = adw::Application::builder().application_id("com.splashos.Terminal.Test").flags(gio::ApplicationFlags::NON_UNIQUE).build();
    app.connect_startup(gui::startup);
    app.register(gio::Cancellable::NONE).unwrap();
    let settings = Settings::shared();
    settings.set("font", "DejaVu Sans Mono 11");
    settings.set("bell", false);

    let w = gui::open(&app, Args { folder: Some(home.clone()), ..Args::default() });
    let t = w.current().unwrap();
    shows(&t, "$");
    the_shell(&w, &t);
    drawing(&w, &t);
    settings_apply(&w, &t);
    searching(&w, &t);
    scrolling(&w, &t);
    zooming(&w, &t);
    pasting(&w, &t);
    menus(&w, &t);
    let t = tabs(&app, &w, t);
    ends(&app, &w, &t);
    closing(w, t);
    let _ = std::fs::remove_dir_all(home);
    println!("gui: all passed");
}

fn the_shell(w: &Rc<Window>, t: &Rc<Tab>) {
    say(t, "stty size");
    let s = t.view.peek(|v| Some(v.size())).unwrap();
    shows(t, &format!("{} {}\n", s.rows, s.cols));
    // the folder is in the title of the window and the next tab
    say(t, "cd Projects && printf '\\033]2;in projects\\007'");
    until("the title", || w.window.title().is_some_and(|t| t == "in projects"));
    until("the folder", || t.folder().is_some_and(|f| f.ends_with("Projects")));
    assert_eq!(splash_terminal::tab::short(&t.folder().unwrap()), "~/Projects");
    say(t, "printf '\\033]2;\\007'");
    until("no title", || t.title() == "~/Projects");
    // keys
    prompt(t);
    press(t, Key::X, Mods::empty(), Some('x'));
    shows(t, "$ x");
    // it also throws away what is typed before the shell sees it
    press(t, Key::C, Mods::CTRL, Some('c'));
    prompt(t);
    say(t, "echo do''ne");
    shows(t, "\ndone\n");
    // the window grows, and the program hears it
    let cols = s.cols;
    w.window.set_default_size(1100, 640);
    until("more columns", || t.view.peek(|v| v.size().cols > cols));
    settle(200);
    let s = t.view.peek(|v| Some(v.size())).unwrap();
    say(t, "stty size");
    shows(t, &format!("{} {}\n", s.rows, s.cols));
    // a lot, both ways
    say(t, "clear; seq 1 200000 | tail -n 3; echo 'e'nd");
    shows(t, "200000\nend");
    t.view.paste_text(&format!("cat > big <<'X'\n{}\nX\n", "0123456789abcdef\n".repeat(20_000).trim_end()), true);
    say(t, "wc -c < big; echo r''ead");
    shows(t, "\nread");
    // (some shells say it behind the prompt)
    assert!(text(t).contains("340000
"), "everything arrived");
}

/// What programs with a lot to show use, for the pictures.
const SHOW: &str = r#"clear; printf '\033[1;34m~/Projects\033[0m \033[32m$\033[0m ls\n'
printf '\033[1;34mdata\033[0m  \033[1;34msrc\033[0m  Cargo.toml  \033[1;32mbuild.sh\033[0m  README.md\n\n'
printf '\033[1mbold\033[0m \033[3mitalic\033[0m \033[2mfaint\033[0m \033[4mline\033[0m \033[4:2mdouble\033[0m \033[4:3m\033[58;2;255;80;80mwave\033[0m \033[4:4mdots\033[0m \033[4:5mdashes\033[0m \033[9mstruck\033[0m \033[7mreverse\033[0m\n'
for i in 0 1 2 3 4 5 6 7; do printf "\033[4${i}m    "; done; printf '\033[0m\n'
for i in 0 1 2 3 4 5 6 7; do printf "\033[10${i}m    "; done; printf '\033[0m\n\n'
printf '╭────────┬────────╮  ┏━━━━┳━━━━┓  ╔════╦════╗  ░▒▓█▓▒░\n│ rounded│ light  │  ┃ hea┃vy  ┃  ║ dou║ble ║  ▁▂▃▄▅▆▇█\n├────────┼────────┤  ┣━━━━╋━━━━┫  ╠════╬════╣  ▖▗▘▙▚▛▜▝▞▟\n╰────────┴────────╯  ┗━━━━┻━━━━┛  ╚════╩════╝  ⣿⣷⣶⣤⣀\n\n'
printf 'wide 漢字 かな 한글  emoji 🎉 👩‍💻 🇳🇱  accents é ñ ế  arrows → ⇒ ✓\n'
printf 'https://example.com/docs?page=1 and \033]8;;https://example.org\007a link\033]8;;\007\n'
printf '\033_Ga=T,f=24,s=2,v=2,c=8,r=3;/2ZmZv9mmf9m//9m\033\\\n\n'
"#;

fn drawing(w: &Rc<Window>, t: &Rc<Tab>) {
    std::fs::write(glib::home_dir().join("show.sh"), SHOW).unwrap();
    say(t, "sh ~/show.sh");
    shows(t, "a link");
    settle(300);
    shot(&w.window, "light");
    // the same without focus and with other cursors
    for (shape, name) in [("bar", "\\033[6 q"), ("underline", "\\033[4 q"), ("block", "\\033[2 q")] {
        Settings::shared().set("cursor", shape);
        say(t, &format!("printf '{name}'"));
        settle(50);
    }
    w.search.entry.grab_focus();
    settle(100);
    t.view.grab_focus();
    t.view.flash();
    settle(200);
    // a full-screen program, and back
    say(t, "printf '\\033[?1049h\\033[Hfull screen'; read x; printf '\\033[?1049l'");
    until("the other screen", || t.view.peek(|v| v.is_alternate()));
    press(t, Key::Enter, Mods::empty(), None);
    until("the first screen", || !t.view.peek(|v| v.is_alternate()));
    // what screen readers get
    use gtk::subclass::prelude::*;
    settle(100);
    let spoken: String = t.view.imp().spoken.borrow().iter().collect();
    assert!(spoken.contains("bold italic faint"), "{spoken}");
    let (from, to, word) = t.view.imp().contents_at(spoken.find("italic").unwrap() as u32 + 1, gtk::AccessibleTextGranularity::Word).unwrap();
    assert_eq!((to - from, String::from_utf8_lossy(&word)), (7, "italic \0".into()), "{spoken}");
    let caret = t.view.imp().caret_position() as usize;
    assert!(caret > 0 && caret <= spoken.chars().count());
}

fn settings_apply(w: &Rc<Window>, t: &Rc<Tab>) {
    let s = Settings::shared();
    let back = || t.view.peek(|v| v.frame(|f| (f.back.r, f.back.g, f.back.b)));
    let style = adw::StyleManager::default();
    s.set("style", "dark");
    until("dark colours", || style.is_dark() && back() == (0x16, 0x1a, 0x24));
    shot(&w.window, "dark");
    s.set("palette", "nord");
    until("other colours", || back() == (0x2e, 0x34, 0x40));
    // the preferences do the same
    let d = splash_terminal::preferences::show(Some(w.window.upcast_ref()));
    settle(400);
    shot(&w.window, "preferences");
    let mut switches = Vec::new();
    find::<adw::SwitchRow>(d.upcast_ref(), &mut switches);
    let blink = switches.iter().find(|r| r.title() == "Blinking").unwrap();
    blink.set_active(!blink.is_active());
    assert!(!s.bool("blink"));
    let mut buttons = Vec::new();
    find::<gtk::ToggleButton>(d.upcast_ref(), &mut buttons);
    buttons.retain(|b| b.has_css_class("palette"));
    assert_eq!(buttons.len(), splash_terminal::palettes::ALL.len());
    buttons[0].set_active(true);
    assert_eq!(s.string("palette"), "splash");
    let mut lists = Vec::new();
    find::<adw::ComboRow>(d.upcast_ref(), &mut lists);
    lists.iter().find(|r| r.title() == "Style").unwrap().set_selected(1);
    assert_eq!(s.string("style"), "light");
    let mut spins = Vec::new();
    find::<adw::SpinRow>(d.upcast_ref(), &mut spins);
    spins[0].set_value(5000.0);
    assert_eq!(s.int("scrollback"), 5000);
    d.force_close();
    // and so does the Settings app, by way of the file
    let path = glib::user_config_dir().join("splashos/settings/com.splashos.Terminal.json");
    std::fs::write(path.with_extension("new"), r#"{"font":"DejaVu Sans Mono 11","bell":false,"palette":"gruvbox","style":"light"}"#).unwrap();
    std::fs::rename(path.with_extension("new"), &path).unwrap();
    until("the colours from outside", || back() == (0xfb, 0xf1, 0xc7));
    s.set("palette", "splash");
    settle(200);
}

fn find<T: IsA<gtk::Widget>>(from: &gtk::Widget, out: &mut Vec<T>) {
    let mut child = from.first_child();
    while let Some(c) = child {
        if let Some(t) = c.downcast_ref::<T>() {
            out.push(t.clone());
        }
        find(&c, out);
        child = c.next_sibling();
    }
}

fn searching(w: &Rc<Window>, t: &Rc<Tab>) {
    say(t, "clear; for i in 1 2 3 4 5 6 7 8 9; do echo needle $i; seq 1 20; done");
    shows(t, "needle 9");
    settle(200);
    act(w, "win.find");
    settle(300);
    w.search.entry.set_text("NEEDLE");
    // the line one typed has it as well, unless it was cleared
    until("results", || w.search.status.label().starts_with("1 of "));
    let all: usize = w.search.status.label().rsplit(' ').next().unwrap().parse().unwrap();
    assert!(all >= 9, "{all}");
    let at = t.view.vadjustment().unwrap().value();
    (0..4).for_each(|_| w.search.step(true));
    assert_eq!(w.search.status.label(), format!("5 of {all}"));
    assert!(t.view.vadjustment().unwrap().value() < at, "it goes there");
    settle(100);
    shot(&w.window, "search");
    w.search.step(false);
    assert_eq!(w.search.status.label(), format!("4 of {all}"));
    w.search.entry.set_text("nowhere");
    until("no results", || w.search.status.label() == "No results" && w.search.entry.has_css_class("error"));
    w.search.close();
    settle(300);
    assert!(!t.view.peek(|v| v.is_searching()));
    assert!(t.view.has_focus());
}

fn scrolling(w: &Rc<Window>, t: &Rc<Tab>) {
    say(t, "clear; seq 1 500; echo l''ast");
    shows(t, "\nlast");
    settle(100);
    let a = t.view.vadjustment().unwrap();
    let bottom = a.upper() - a.page_size();
    let top = |t: &Tab| t.view.peek(|v| v.frame(|f| f.lines.first().map(|l| l.text.iter().collect::<String>().trim().to_owned()))).unwrap();
    assert_eq!(a.value(), bottom);
    act(w, "win.scroll-top");
    settle(100);
    assert_eq!(a.value(), 0.0);
    // half a line
    let ch = t.view.cell().1;
    let line = (a.upper() / ch) as i32 - 300;
    a.set_value(f64::from(line) * ch + (ch / 2.0).floor());
    settle(100);
    let here = top(t);
    assert!(here.parse::<i32>().is_ok(), "{here}");
    // stays there when something is written
    t.view.feed(b"more\r\nand more\r\n");
    settle(100);
    assert_eq!((top(t), a.value()), (here, f64::from(line) * ch + (ch / 2.0).floor()));
    act(w, "win.scroll-down");
    act(w, "win.scroll-up");
    // a key goes back to where one types
    press(t, Key::Enter, Mods::empty(), None);
    settle(50);
    assert_eq!(a.value(), a.upper() - a.page_size());
    act(w, "win.scroll-up");
    settle(50);
    assert!(a.value() < a.upper() - a.page_size());
    act(w, "win.scroll-bottom");
    settle(50);
}

fn zooming(w: &Rc<Window>, t: &Rc<Tab>) {
    let (cell, cols) = (t.view.cell(), t.view.peek(|v| v.size().cols));
    act(w, "win.zoom-in");
    act(w, "win.zoom-in");
    settle(100);
    assert_eq!(t.view.zoom(), 1.25);
    assert!(t.view.cell().1 > cell.1 && t.view.peek(|v| v.size().cols) < cols);
    act(w, "win.zoom-out");
    assert_eq!(t.view.zoom(), 1.1);
    act(w, "win.zoom-normal");
    settle(100);
    assert_eq!((t.view.cell(), t.view.peek(|v| v.size().cols)), (cell, cols));
}

fn pasting(w: &Rc<Window>, t: &Rc<Tab>) {
    say(t, "clear");
    until("an empty screen", || text(t).trim_end() == "$");
    settle(50);
    let clipboard = t.view.clipboard();
    clipboard.set_text("echo pasted");
    act(w, "win.paste");
    shows(t, "$ echo pasted");
    // more lines are commands
    clipboard.set_text("\necho two\necho three\n");
    act(w, "win.paste");
    dialog(w);
    settle(300);
    shot(&w.window, "paste");
    answer(w, "cancel");
    assert!(!text(t).contains("three"));
    act(w, "win.paste");
    answer(w, "paste");
    // the command, and what it says (some shells print it behind the prompt)
    until("both ran", || text(t).matches("three").count() == 2);
    // copy
    t.view.with(|v| v.select_all());
    act(w, "win.copy");
    let copied = glib::MainContext::default().block_on(clipboard.read_text_future()).unwrap().unwrap();
    assert!(copied.matches("three").count() == 2 && copied.lines().count() > 4, "{copied}");
    // the program fills it too
    say(t, "printf '\\033]52;c;aGVsbG8=\\007'");
    until("the program's text", || glib::MainContext::default().block_on(clipboard.read_text_future()).ok().flatten().is_some_and(|t| t == "hello"));
}

fn menus(w: &Rc<Window>, t: &Rc<Tab>) {
    act(w, "win.menu");
    settle(400);
    shot(&w.window, "menu");
    let mut popovers = Vec::new();
    find::<gtk::PopoverMenu>(w.window.upcast_ref(), &mut popovers);
    popovers.iter().for_each(|p| p.popdown());
    settle(300);
    act(w, "win.fullscreen");
    settle(300);
    act(w, "win.fullscreen");
    settle(300);
    t.view.grab_focus();
    say(t, "sh ~/show.sh");
    shows(t, "a link");
    act(w, "win.reset");
    act(w, "win.clear");
    until("an empty screen", || !text(t).contains("a link"));
    gtk::prelude::ActionGroupExt::activate_action(w.window.application().unwrap().upcast_ref::<gtk::Application>(), "shortcuts", None);
    settle(300);
    shot(&w.window, "shortcuts");
    w.window.visible_dialog().expect("the shortcuts").force_close();
    settle(200);
}

fn tabs(app: &adw::Application, w: &Rc<Window>, first: Rc<Tab>) -> Rc<Tab> {
    act(w, "win.new-tab");
    let second = w.current().unwrap();
    assert!(!Rc::ptr_eq(&first, &second) && w.tabs.n_pages() == 2);
    shows(&second, "$");
    until("the same folder", || second.folder() == first.folder());
    act(w, "win.previous-tab");
    assert!(Rc::ptr_eq(&w.current().unwrap(), &first));
    // what one does not see asks for attention, until one looks
    second.view.feed(b"\x07\x1b]9;4;1;30\x07");
    let page = w.tabs.nth_page(1);
    assert!(page.needs_attention() && page.is_loading());
    second.view.feed(b"\x1b]9;4;0\x07");
    act(w, "win.next-tab");
    assert!(!page.needs_attention() && !page.is_loading());
    act(w, "win.move-left");
    assert_eq!(w.tabs.page_position(&page), 0);
    settle(200);
    shot(&w.window, "tabs");
    act(w, "win.overview");
    settle(600);
    shot(&w.window, "overview");
    act(w, "win.overview");
    settle(600);
    // to a window of its own, with its program
    say(&second, "me=moved");
    let other = Window::new(app);
    w.tabs.transfer_page(&page, &other.tabs, 0);
    other.window.present();
    settle(200);
    assert!(Rc::ptr_eq(&other.current().unwrap(), &second) && w.tabs.n_pages() == 1);
    say(&second, "echo it is $me");
    shows(&second, "it is moved");
    // the last tab takes the window with it
    say(&second, "exit 3");
    until("the window is gone", || app.windows().len() == 1);
    // in the window that is there
    let same = gui::open(app, Args { tab: true, title: Some("Mine".into()), ..Args::default() });
    assert!(Rc::ptr_eq(&same, w) && w.tabs.selected_page().unwrap().title() == "Mine");
    act(w, "win.close-tab");
    until("closed without a question", || w.tabs.n_pages() == 1);
    first
}

fn ends(app: &adw::Application, w: &Rc<Window>, first: &Rc<Tab>) {
    // a command that fails stays to be read
    let run = |script: &str| w.add(Args { command: Some(vec!["/bin/sh".into(), "-c".into(), script.into()]), ..Args::default() });
    let t = run("echo $$ of no use; exit 7");
    until("the end", || t.banner.is_revealed());
    assert_eq!(t.banner.title(), "The command ended with status 7");
    assert!(text(&t).contains("of no use"));
    settle(200);
    shot(&w.window, "ended");
    t.banner.emit_by_name::<()>("button-clicked", &[]);
    assert!(!t.banner.is_revealed());
    until("the second end", || t.banner.is_revealed() && text(&t).matches("of no use").count() == 2);
    act(w, "win.close-tab");
    let t = run("kill -9 $$");
    until("a signal", || t.banner.is_revealed());
    assert_eq!(t.banner.title(), "The command was stopped by signal 9");
    act(w, "win.close-tab");
    let t = w.add(Args { command: Some(vec!["/no/such/program".into()]), ..Args::default() });
    until("no program", || t.banner.is_revealed());
    assert!(t.banner.title().starts_with("Cannot run /no/such/program"), "{}", t.banner.title());
    act(w, "win.close-tab");
    run("true");
    until("one that is done closes", || w.tabs.n_pages() == 1);
    assert!(Rc::ptr_eq(&w.current().unwrap(), first));
    assert_eq!(app.windows().len(), 1);
}

/// Closes the window until it asks. Once should do; more is said, because
/// then something else took the first.
fn close_window(w: &Window) {
    let mut tries = 0;
    until("a question about the window", || {
        tries += 1;
        w.window.close();
        settle(300);
        w.window.visible_dialog().is_some()
    });
    if tries > 1 {
        let left: Vec<_> = w.window.dialogs().iter::<adw::Dialog>().flatten().map(|d| d.title()).collect();
        eprintln!("the window asked at try {tries}; busy: {}; dialogs: {left:?}; libadwaita 1.{}", w.current().is_some_and(|t| t.busy().is_some()), adw::minor_version());
    }
}

fn closing(w: Rc<Window>, t: Rc<Tab>) {
    say(&t, "clear; sleep 1234");
    until("a command", || t.busy().is_some());
    t.look();
    assert_eq!((t.busy().as_deref(), t.title().as_str()), (Some("sleep 1234"), "sleep"));
    act(&w, "win.close-tab");
    dialog(&w);
    settle(300);
    shot(&w.window, "close");
    answer(&w, "cancel");
    assert_eq!(w.tabs.n_pages(), 1);
    close_window(&w);
    answer(&w, "cancel");
    assert!(w.window.is_visible());
    // stopping it takes everything along
    let weak = (Rc::downgrade(&t), t.view.downgrade(), w.window.downgrade());
    drop(t);
    close_window(&w);
    answer(&w, "close");
    let window = Rc::downgrade(&w);
    drop(w);
    until("the window is freed", || window.upgrade().is_none() && weak.2.upgrade().is_none());
    until("the tab is freed", || weak.0.upgrade().is_none());
    until("the view is freed", || weak.1.upgrade().is_none());
    until("the command is stopped", || !std::process::Command::new("pgrep").args(["-f", "^sleep 1234$"]).output().is_ok_and(|o| o.status.success()));
}
