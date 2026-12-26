//! The windows: tabs, the menus and everything they can do.

use crate::args::{self, Args};
use crate::search::SearchBar;
use crate::settings::Settings;
use crate::tab::{Tab, Wish, short};
use crate::{APP_ID, preferences, ui};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Every shortcut: the action, its keys, what it does, and its group in the
/// dialog that shows them. The letters have Shift: without it they belong to
/// the programs.
#[rustfmt::skip]
const SHORTCUTS: &[(&str, &[&str], &str, &str)] = &[
    ("win.new-tab", &["<Control><Shift>t"], "New Tab", "Tabs"),
    ("win.close-tab", &["<Control><Shift>w"], "Close Tab", "Tabs"),
    ("win.overview", &["<Control><Shift>o"], "View All Tabs", "Tabs"),
    ("win.previous-tab", &["<Control>Page_Up"], "Previous Tab", "Tabs"),
    ("win.next-tab", &["<Control>Page_Down"], "Next Tab", "Tabs"),
    ("win.move-left", &["<Control><Shift>Page_Up"], "Move Tab Left", "Tabs"),
    ("win.move-right", &["<Control><Shift>Page_Down"], "Move Tab Right", "Tabs"),
    ("win.copy", &["<Control><Shift>c"], "Copy", "Text"),
    ("win.paste", &["<Control><Shift>v"], "Paste", "Text"),
    ("win.select-all", &["<Control><Shift>a"], "Select All", "Text"),
    ("win.find", &["<Control><Shift>f"], "Search", "Text"),
    ("win.zoom-in", &["<Control>plus", "<Control>equal", "<Control>KP_Add"], "Larger Text", "View"),
    ("win.zoom-out", &["<Control>minus", "<Control>KP_Subtract"], "Smaller Text", "View"),
    ("win.zoom-normal", &["<Control>0", "<Control>KP_0"], "Normal Size", "View"),
    ("win.scroll-up", &["<Shift>Page_Up"], "Scroll Up", "View"),
    ("win.scroll-down", &["<Shift>Page_Down"], "Scroll Down", "View"),
    ("win.scroll-top", &["<Shift>Home"], "Scroll to the Top", "View"),
    ("win.scroll-bottom", &["<Shift>End"], "Scroll to the Bottom", "View"),
    ("win.previous-prompt", &["<Control><Shift>Up"], "Previous Command", "View"),
    ("win.next-prompt", &["<Control><Shift>Down"], "Next Command", "View"),
    ("win.fullscreen", &["F11"], "Fullscreen", "View"),
    ("app.new-window", &["<Control><Shift>n"], "New Window", "General"),
    ("win.menu", &["F10"], "Main Menu", "General"),
    ("app.preferences", &["<Control>comma"], "Preferences", "General"),
    ("app.shortcuts", &["<Control>question"], "Keyboard Shortcuts", "General"),
    ("win.close", &["<Control><Shift>q"], "Close Window", "General"),
];

const ZOOMS: [f64; 13] = [0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

thread_local! {
    static WINDOWS: RefCell<Vec<Rc<Window>>> = const { RefCell::new(Vec::new()) };
    static TABS: RefCell<Vec<(gtk::Box, Rc<Tab>)>> = const { RefCell::new(Vec::new()) };
}

pub fn startup(app: &adw::Application) {
    glib::set_application_name("Terminal");
    gtk::Window::set_default_icon_name(APP_ID);
    ui::style(include_str!("style.css"));
    ui::about!(app, APP_ID, "Terminal");
    let a = app.clone();
    ui::action(app, app, "app", "new-window", &[], move || {
        let folder = current(&a).and_then(|w| w.current()).and_then(|t| t.folder());
        open(&a, Args { folder, ..Args::default() });
    });
    let a = app.clone();
    ui::action(app, app, "app", "preferences", &[], move || {
        preferences::show(a.active_window().as_ref());
    });
    let a = app.clone();
    ui::action(app, app, "app", "shortcuts", &[], move || shortcuts(a.active_window().as_ref()));
    for (action, keys, ..) in SHORTCUTS {
        app.set_accels_for_action(action, keys);
    }
    // from a notification
    let show = gio::SimpleAction::new("show-tab", Some(glib::VariantTy::UINT64));
    show.connect_activate(|_, id| {
        let id = id.and_then(|v| v.get::<u64>());
        let tab = TABS.with_borrow(|t| t.iter().map(|(_, t)| t.clone()).find(|t| Some(number(t)) == id));
        if let Some(t) = tab
            && let Some(w) = window_of(&t)
        {
            w.show(&t);
            w.window.present();
        }
    });
    app.add_action(&show);
    let style = || {
        adw::StyleManager::default().set_color_scheme(match Settings::shared().string("style").as_str() {
            "light" => adw::ColorScheme::ForceLight,
            "dark" => adw::ColorScheme::ForceDark,
            _ => adw::ColorScheme::Default,
        });
    };
    style();
    Settings::shared().connect(move || {
        style();
        true
    });
}

pub fn command_line(app: &adw::Application, line: &gio::ApplicationCommandLine) -> i32 {
    let given = args::unsealed(line.arguments());
    for a in given.iter().take_while(|a| *a != "--") {
        match a.to_str() {
            Some("--version") => {
                line.print_literal(concat!("splash-terminal ", env!("CARGO_PKG_VERSION"), "\n"));
                return 0;
            }
            Some("-h" | "--help") => {
                line.print_literal(args::HELP);
                return 0;
            }
            Some("-e" | "-x") => break,
            _ => {}
        }
    }
    match args::parse(given, line.cwd().as_deref()) {
        Ok(a) => {
            open(app, a);
            0
        }
        Err(e) => {
            line.printerr_literal(&format!("{e}\n\n{}", args::HELP));
            2
        }
    }
}

fn current(app: &adw::Application) -> Option<Rc<Window>> {
    let active = app.active_window();
    WINDOWS.with_borrow(|w| w.iter().find(|w| Some(w.window.upcast_ref::<gtk::Window>()) == active.as_ref()).or(w.last()).cloned())
}

/// A window, or a tab in one, with a program.
pub fn open(app: &adw::Application, a: Args) -> Rc<Window> {
    let w = current(app).filter(|_| a.tab).unwrap_or_else(|| Window::new(app));
    w.add(a);
    w.window.present();
    w
}

fn tab_of(page: &adw::TabPage) -> Option<Rc<Tab>> {
    let child = page.child();
    TABS.with_borrow(|t| t.iter().find(|(root, _)| *root == child).map(|(_, t)| t.clone()))
}

fn window_of(tab: &Tab) -> Option<Rc<Window>> {
    let root = tab.root.root().and_downcast::<adw::ApplicationWindow>()?;
    WINDOWS.with_borrow(|w| w.iter().find(|w| w.window == root).cloned())
}

/// Names a tab in a notification.
fn number(tab: &Rc<Tab>) -> u64 {
    Rc::as_ptr(tab) as u64
}

pub struct Window {
    pub window: adw::ApplicationWindow,
    pub tabs: adw::TabView,
    pub overview: adw::TabOverview,
    pub search: Rc<SearchBar>,
    app: adw::Application,
    title: adw::WindowTitle,
    toasts: adw::ToastOverlay,
    menu: gtk::MenuButton,
    zoom_label: gtk::Button,
    tools: adw::ToolbarView,
    zoom: Cell<f64>,
    popover: RefCell<Option<gtk::PopoverMenu>>,
    menu_page: RefCell<Option<adw::TabPage>>,
    /// the user agreed to stop what runs
    sure: Cell<bool>,
}

impl Window {
    pub fn new(app: &adw::Application) -> Rc<Window> {
        let state = ui::Settings::open("splash-terminal");
        let title = adw::WindowTitle::new("Terminal", "");
        let tabs = adw::TabView::new();
        // Ctrl+Tab stays; Home, End, Space and A belong to the programs
        tabs.set_shortcuts(adw::TabViewShortcuts::CONTROL_TAB | adw::TabViewShortcuts::CONTROL_SHIFT_TAB | adw::TabViewShortcuts::ALT_DIGITS | adw::TabViewShortcuts::ALT_ZERO);

        let (menu_model, zoom_label) = main_menu();
        let popover = gtk::PopoverMenu::from_model(Some(&menu_model));
        popover.add_child(&zoom_row(&zoom_label), "zoom");
        let menu = gtk::MenuButton::builder().icon_name("open-menu-symbolic").tooltip_text("Main Menu").primary(false).popover(&popover).build();
        let new = ui::icon_button("tab-new-symbolic", "New Tab");
        new.set_action_name(Some("win.new-tab"));
        let find = gtk::ToggleButton::builder().icon_name("system-search-symbolic").tooltip_text("Search").build();
        let all = adw::TabButton::builder().view(&tabs).tooltip_text("View All Tabs").action_name("win.overview").build();
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        header.pack_start(&new);
        header.pack_end(&menu);
        header.pack_end(&all);
        header.pack_end(&find);
        let search = SearchBar::new();
        search.bar.bind_property("search-mode-enabled", &find, "active").bidirectional().sync_create().build();
        let bar = adw::TabBar::builder().view(&tabs).build();
        let tools = adw::ToolbarView::builder().content(&tabs).top_bar_style(adw::ToolbarStyle::Raised).build();
        tools.add_top_bar(&header);
        tools.add_top_bar(&bar);
        tools.add_top_bar(&search.bar);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&tools));
        let overview = adw::TabOverview::builder().view(&tabs).child(&toasts).enable_new_tab(true).build();
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Terminal")
            .content(&overview)
            .default_width(state.int("width", 820))
            .default_height(state.int("height", 560))
            .maximized(state.bool("maximized", false))
            .width_request(360)
            .height_request(290)
            .build();
        window.add_css_class("terminal");
        let w = Rc::new(Window {
            window,
            tabs,
            overview,
            search,
            app: app.clone(),
            title,
            toasts,
            menu,
            zoom_label,
            tools,
            zoom: Cell::new(1.0),
            popover: RefCell::default(),
            menu_page: RefCell::default(),
            sure: Cell::default(),
        });
        w.actions();
        w.connect();
        WINDOWS.with_borrow_mut(|all| all.push(w.clone()));
        w
    }

    // ---- tabs

    pub fn add(self: &Rc<Self>, a: Args) -> Rc<Tab> {
        let tab = Tab::new(a.command, a.folder, a.title, self.zoom.get());
        tab.connect_wish(|t, wish| {
            if let Some(w) = window_of(t) {
                w.wish(t, wish);
            }
        });
        TABS.with_borrow_mut(|all| all.push((tab.root.clone(), tab.clone())));
        let page = self.tabs.append(&tab.root);
        page.set_title("Terminal");
        self.tabs.set_selected_page(&page);
        tab.view.grab_focus();
        tab
    }

    pub fn current(&self) -> Option<Rc<Tab>> {
        self.tabs.selected_page().as_ref().and_then(tab_of)
    }

    fn page(&self, tab: &Tab) -> Option<adw::TabPage> {
        let pages = self.tabs.pages();
        (0..self.tabs.n_pages()).filter_map(|i| pages.item(i as u32).and_downcast::<adw::TabPage>()).find(|p| p.child() == *tab.root.upcast_ref::<gtk::Widget>())
    }

    fn show(&self, tab: &Tab) {
        if let Some(p) = self.page(tab) {
            self.tabs.set_selected_page(&p);
        }
    }

    fn all(&self) -> Vec<Rc<Tab>> {
        let pages = self.tabs.pages();
        (0..self.tabs.n_pages()).filter_map(|i| pages.item(i as u32).and_downcast::<adw::TabPage>()).filter_map(|p| tab_of(&p)).collect()
    }

    fn wish(self: &Rc<Self>, tab: &Rc<Tab>, wish: Wish) {
        let Some(page) = self.page(tab) else { return };
        let watched = page.is_selected() && self.window.is_active();
        match wish {
            Wish::Look => self.look(tab, &page),
            Wish::Close => {
                // nothing runs any more, so nobody is asked
                self.tabs.close_page(&page);
            }
            Wish::Bell => {
                if Settings::shared().bool("bell") {
                    WidgetExt::display(&self.window).beep();
                }
                if watched { tab.view.flash() } else { page.set_needs_attention(true) }
            }
            Wish::Copied => self.toasts.add_toast(adw::Toast::builder().title("Copied to clipboard").timeout(2).build()),
            Wish::Notify { title, body } => {
                if watched {
                    return;
                }
                page.set_needs_attention(true);
                let n = gio::Notification::new(&title);
                n.set_body(Some(&body).filter(|b| !b.is_empty()).map(|b| b.as_str()));
                n.set_default_action_and_target_value("app.show-tab", Some(&number(tab).to_variant()));
                self.app.send_notification(Some(&format!("tab-{}", number(tab))), &n);
            }
            Wish::Menu(at) => self.context_menu(tab, at),
            Wish::UnsafePaste(text) => self.ask_paste(tab, text),
        }
    }

    fn look(&self, tab: &Rc<Tab>, page: &adw::TabPage) {
        let title = tab.title();
        page.set_title(&title);
        let folder = tab.folder().as_deref().map(short).unwrap_or_default();
        page.set_tooltip(&glib::markup_escape_text(&if folder.is_empty() || title.contains(&folder) { title.clone() } else { format!("{title}\n{folder}") }));
        page.set_loading(tab.percent.get().is_some());
        let warning = if tab.is_root() { Some("security-medium-symbolic") } else { None };
        page.set_icon(warning.map(gio::ThemedIcon::new).as_ref());
        if page.is_selected() {
            self.window.set_title(Some(&title));
            self.title.set_title(&title);
            // most shells have the folder in the title
            self.title.set_subtitle(if title.contains(&folder) { "" } else { &folder });
            for (class, on) in [("root", tab.is_root()), ("remote", tab.is_remote() && !tab.is_root())] {
                if on { self.window.add_css_class(class) } else { self.window.remove_css_class(class) }
            }
        }
    }

    fn connect(self: &Rc<Self>) {
        macro_rules! with_window {
            (|$w:ident $(, $arg:ident)*| $body:expr, $else:expr) => {{
                let weak = Rc::downgrade(self);
                move |$($arg),*| if let Some($w) = weak.upgrade() { $body } else { $else }
            }};
        }
        self.tabs.connect_selected_page_notify(with_window!(
            |w, _tabs| {
                let tab = w.current();
                w.search.set_view(tab.as_ref().map(|t| &t.view));
                if let (Some(t), Some(p)) = (tab, w.tabs.selected_page()) {
                    p.set_needs_attention(false);
                    w.look(&t, &p);
                    if !w.search.bar.is_search_mode() {
                        t.view.grab_focus();
                    }
                }
            },
            ()
        ));
        self.tabs.connect_close_page(with_window!(
            |w, _tabs, page| {
                w.closing(page);
                glib::Propagation::Stop
            },
            glib::Propagation::Proceed
        ));
        self.tabs.connect_page_detached(with_window!(
            // the menu of the tab that went; it may be on its way to another
            // place, and then it is nowhere until the mouse lets go
            |w, _tabs, _page, _at| drop(w.menu_page.take()),
            ()
        ));
        self.tabs.connect_page_attached(|_tabs, page, _at| {
            let child = page.child();
            // who dragged it is not done yet
            glib::idle_add_local_once(move || {
                // its program ended on the way
                let tab = TABS.with_borrow(|t| t.iter().find(|(root, _)| *root == child).map(|(_, t)| t.clone()));
                if let Some(t) = tab.filter(|t| t.is_over())
                    && let Some(w) = window_of(&t)
                {
                    w.wish(&t, Wish::Close);
                }
                // the window that it was the last tab of
                WINDOWS.with_borrow(Vec::clone).iter().for_each(|w| w.close_if_empty());
            });
        });
        let weak = Rc::downgrade(self);
        self.tabs.connect_create_window(move |_| weak.upgrade().map(|w| {
            let new = Window::new(&w.app);
            new.window.set_default_size(w.window.width(), w.window.height());
            new.zoom.set(w.zoom.get());
            new.show_zoom();
            new.window.present();
            new.tabs.clone()
        }));
        self.tabs.connect_setup_menu(with_window!(|w, _tabs, page| drop(w.menu_page.replace(page.cloned())), ()));
        let menu = gio::Menu::new();
        let section = gio::Menu::new();
        section.append(Some("Move to _New Window"), Some("win.tab-window"));
        section.append(Some("_Duplicate"), Some("win.tab-duplicate"));
        menu.append_section(None, &section);
        let section = gio::Menu::new();
        section.append(Some("Close _Other Tabs"), Some("win.tab-close-others"));
        section.append(Some("_Close"), Some("win.close-tab"));
        menu.append_section(None, &section);
        self.tabs.set_menu_model(Some(&menu));
        let weak = Rc::downgrade(self);
        self.overview.connect_create_tab(move |_| {
            let w = weak.upgrade().expect("the window of the overview");
            let tab = w.add(Args { folder: w.current().and_then(|t| t.folder()), ..Args::default() });
            w.page(&tab).expect("the page that was just made")
        });
        self.overview.connect_open_notify(with_window!(|w, o| if !o.is_open() && let Some(t) = w.current() { t.view.grab_focus(); }, ()));
        self.window.connect_is_active_notify(with_window!(
            |w, window| if window.is_active() && let Some(p) = w.tabs.selected_page() {
                p.set_needs_attention(false);
                if let Some(t) = tab_of(&p) {
                    w.app.withdraw_notification(&format!("tab-{}", number(&t)));
                }
            },
            ()
        ));
        self.window.connect_fullscreened_notify(with_window!(|w, window| w.tools.set_reveal_top_bars(!window.is_fullscreen()), ()));
        self.window.connect_close_request(with_window!(|w, _window| w.close_request(), glib::Propagation::Proceed));
    }

    // ---- closing

    fn closing(self: &Rc<Self>, page: &adw::TabPage) {
        let command = tab_of(page).and_then(|t| t.busy()).filter(|_| Settings::shared().bool("confirm-close"));
        let Some(command) = command else {
            return self.finish(page);
        };
        let (w, page) = (self.clone(), page.clone());
        glib::spawn_future_local(async move {
            let yes = w.ask_stop("Close Tab?", &[command], "_Close Tab").await;
            // it may have ended in the meantime
            if page.child().root().is_some() {
                if yes { w.finish(&page) } else { w.tabs.close_page_finish(&page, false) }
            }
        });
    }

    /// Closes the tab, and stops its program. Only here: a page that leaves the
    /// window may as well be dragged.
    fn finish(&self, page: &adw::TabPage) {
        let child = page.child();
        self.tabs.close_page_finish(page, true);
        let gone = TABS.with_borrow_mut(|t| t.iter().position(|(root, _)| *root == child).map(|i| t.swap_remove(i)));
        drop(gone);
        self.close_if_empty();
    }

    /// Not while a tab is being dragged: it comes back when that is cancelled.
    fn close_if_empty(&self) {
        let dragged = || TABS.with_borrow(|t| t.iter().any(|(root, _)| root.root().is_none()));
        if self.tabs.n_pages() == 0 && !dragged() {
            self.sure.set(true);
            self.window.close();
        }
    }

    fn close_request(self: &Rc<Self>) -> glib::Propagation {
        let commands: Vec<String> = self.all().iter().filter_map(|t| t.busy()).collect();
        if self.sure.get() || commands.is_empty() || !Settings::shared().bool("confirm-close") {
            let state = ui::Settings::open("splash-terminal");
            state.set_bool("maximized", self.window.is_maximized());
            if !self.window.is_maximized() && !self.window.is_fullscreen() {
                state.set_int("width", self.window.width());
                state.set_int("height", self.window.height());
            }
            let gone = self.all();
            TABS.with_borrow_mut(|t| t.retain(|(_, t)| !gone.iter().any(|g| Rc::ptr_eq(g, t))));
            gone.iter().for_each(|t| t.hang_up());
            if let Some(p) = self.popover.take() {
                p.unparent();
            }
            WINDOWS.with_borrow_mut(|all| all.retain(|w| !std::ptr::eq(Rc::as_ptr(w), self.as_ref())));
            return glib::Propagation::Proceed;
        }
        let w = self.clone();
        glib::spawn_future_local(async move {
            if w.ask_stop("Close Window?", &commands, "_Close Window").await {
                w.sure.set(true);
                w.window.close();
            }
        });
        glib::Propagation::Stop
    }

    async fn ask_stop(&self, heading: &str, commands: &[String], yes: &str) -> bool {
        let one = commands.len() == 1;
        let d = adw::AlertDialog::new(Some(heading), Some(if one { "This command is still running and will be stopped:" } else { "These commands are still running and will be stopped:" }));
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        for c in commands {
            let row = adw::ActionRow::builder().title(c).use_markup(false).title_lines(2).activatable(false).build();
            row.add_css_class("monospace");
            list.append(&row);
        }
        d.set_extra_child(Some(&list));
        d.add_responses(&[("cancel", "_Cancel"), ("close", yes)]);
        d.set_response_appearance("close", adw::ResponseAppearance::Destructive);
        d.set_close_response("cancel");
        d.set_default_response(Some("cancel"));
        d.choose_future(&self.window).await == "close"
    }

    fn ask_paste(self: &Rc<Self>, tab: &Rc<Tab>, text: String) {
        let d = adw::AlertDialog::new(Some("Paste Commands?"), Some("This text has more than one line, or characters that act as keys. Your shell may run it at once."));
        // enough to judge it by
        let mut shown: String = text.chars().take(2000).map(|c| if c.is_control() && c != '\n' && c != '\t' { char::from_u32(0x2400 + c as u32).unwrap_or('\u{fffd}') } else { c }).collect();
        if shown.len() < text.len() {
            shown.push('…');
        }
        let view = gtk::TextView::builder().editable(false).cursor_visible(false).monospace(true).wrap_mode(gtk::WrapMode::WordChar).top_margin(9).bottom_margin(9).left_margin(12).right_margin(12).build();
        view.buffer().set_text(shown.trim_matches('\n'));
        view.update_property(&[gtk::accessible::Property::Label("The text")]);
        let scrolled = gtk::ScrolledWindow::builder().child(&view).propagate_natural_height(true).max_content_height(220).min_content_height(40).overflow(gtk::Overflow::Hidden).css_classes(["card"]).build();
        d.set_extra_child(Some(&scrolled));
        d.add_responses(&[("cancel", "_Cancel"), ("paste", "_Paste")]);
        d.set_response_appearance("paste", adw::ResponseAppearance::Destructive);
        d.set_close_response("cancel");
        d.set_default_response(Some("cancel"));
        let (w, tab) = (self.clone(), tab.clone());
        glib::spawn_future_local(async move {
            if d.choose_future(&w.window).await == "paste" {
                tab.view.paste_text(&text, true);
            }
            tab.view.grab_focus();
        });
    }

    // ---- menus

    fn context_menu(&self, tab: &Rc<Tab>, at: (f64, f64)) {
        let menu = gio::Menu::new();
        if tab.view.link().is_some() {
            let s = gio::Menu::new();
            s.append(Some("_Open Link"), Some("win.open-link"));
            s.append(Some("Copy _Link"), Some("win.copy-link"));
            menu.append_section(None, &s);
        }
        let s = gio::Menu::new();
        if tab.view.selected().is_some() {
            s.append(Some("_Copy"), Some("win.copy"));
        }
        s.append(Some("_Paste"), Some("win.paste"));
        s.append(Some("Select _All"), Some("win.select-all"));
        menu.append_section(None, &s);
        let s = gio::Menu::new();
        s.append(Some("_Search…"), Some("win.find"));
        s.append(Some("Open _Folder in Files"), Some("win.open-folder"));
        menu.append_section(None, &s);
        if let Some(old) = self.popover.take() {
            old.unparent();
        }
        let p = gtk::PopoverMenu::from_model(Some(&menu));
        p.set_parent(&tab.view);
        p.set_has_arrow(false);
        p.set_halign(gtk::Align::Start);
        p.set_pointing_to(Some(&gdk::Rectangle::new(at.0 as i32, at.1 as i32, 1, 1)));
        p.popup();
        self.popover.replace(Some(p));
    }

    fn show_zoom(&self) {
        self.zoom_label.set_label(&format!("{:.0}%", self.zoom.get() * 100.0));
    }

    fn set_zoom(&self, zoom: f64) {
        self.zoom.set(zoom);
        self.show_zoom();
        self.all().iter().for_each(|t| t.view.set_zoom(zoom));
    }

    fn zoom_by(&self, larger: bool) {
        let now = self.zoom.get();
        let next = if larger { ZOOMS.iter().find(|z| **z > now + 0.001) } else { ZOOMS.iter().rev().find(|z| **z < now - 0.001) };
        self.set_zoom(next.copied().unwrap_or(now));
    }

    fn actions(self: &Rc<Self>) {
        let add = |name: &str, f: fn(&Rc<Window>)| {
            let weak = Rc::downgrade(self);
            ui::action(&self.app, &self.window, "win", name, &[], move || weak.upgrade().iter().for_each(f));
        };
        let tab = |name: &str, f: fn(&Rc<Window>, &Rc<Tab>)| {
            let weak = Rc::downgrade(self);
            ui::action(&self.app, &self.window, "win", name, &[], move || {
                if let Some(w) = weak.upgrade()
                    && let Some(t) = w.current()
                {
                    f(&w, &t);
                }
            });
        };
        add("new-tab", |w| drop(w.add(Args { folder: w.current().and_then(|t| t.folder()), ..Args::default() })));
        add("close-tab", |w| {
            if let Some(p) = w.menu_page.take().or(w.tabs.selected_page()) {
                w.tabs.close_page(&p);
            }
        });
        add("tab-close-others", |w| {
            if let Some(p) = w.menu_page.take() {
                w.tabs.close_other_pages(&p);
            }
        });
        add("tab-window", |w| {
            if let Some(p) = w.menu_page.take()
                && w.tabs.n_pages() > 1
            {
                let new = Window::new(&w.app);
                new.set_zoom(w.zoom.get());
                w.tabs.transfer_page(&p, &new.tabs, 0);
                new.window.present();
            }
        });
        add("tab-duplicate", |w| {
            if let Some(t) = w.menu_page.take().as_ref().and_then(tab_of) {
                w.add(Args { folder: t.folder(), ..Args::default() });
            }
        });
        add("overview", |w| w.overview.set_open(!w.overview.is_open()));
        add("previous-tab", |w| { w.tabs.select_previous_page(); });
        add("next-tab", |w| { w.tabs.select_next_page(); });
        add("move-left", |w| w.move_tab(true));
        add("move-right", |w| w.move_tab(false));
        tab("copy", |_, t| t.view.copy());
        tab("paste", |_, t| t.view.paste(false));
        tab("select-all", |_, t| t.view.with(|v| v.select_all()));
        tab("open-link", |_, t| { t.view.open_link(); });
        tab("copy-link", |_, t| {
            if let Some(uri) = t.view.link() {
                t.view.clipboard().set_text(&uri);
            }
        });
        tab("open-folder", |w, t| {
            if let Some(f) = t.folder() {
                gtk::FileLauncher::new(Some(&gio::File::for_path(f))).launch(Some(&w.window), gio::Cancellable::NONE, |r| {
                    if let Err(e) = r {
                        glib::g_message!("splash", "cannot open the folder: {e}");
                    }
                });
            }
        });
        tab("reset", |_, t| t.view.with(|v| v.reset(false)));
        tab("clear", |_, t| {
            t.view.with(|v| {
                v.reset(true);
                // the shell draws its prompt again
                v.send(b"\x0c");
            });
        });
        tab("scroll-up", |_, t| t.view.scroll_pages(-1.0));
        tab("scroll-down", |_, t| t.view.scroll_pages(1.0));
        tab("scroll-top", |_, t| t.view.scroll_to_end(false));
        tab("scroll-bottom", |_, t| t.view.scroll_to_end(true));
        tab("previous-prompt", |_, t| t.view.with(|v| v.scroll_prompts(-1)));
        tab("next-prompt", |_, t| t.view.with(|v| v.scroll_prompts(1)));
        add("find", |w| if w.search.bar.is_search_mode() && w.search.entry.has_focus_inside() { w.search.close() } else { w.search.open() });
        add("zoom-in", |w| w.zoom_by(true));
        add("zoom-out", |w| w.zoom_by(false));
        add("zoom-normal", |w| w.set_zoom(1.0));
        add("fullscreen", |w| w.window.set_fullscreened(!w.window.is_fullscreen()));
        add("menu", |w| w.menu.popup());
        add("close", |w| w.window.close());
    }

    fn move_tab(&self, left: bool) {
        if let Some(p) = self.tabs.selected_page() {
            if left { self.tabs.reorder_backward(&p) } else { self.tabs.reorder_forward(&p) };
        }
    }
}

trait FocusInside {
    fn has_focus_inside(&self) -> bool;
}

impl FocusInside for gtk::SearchEntry {
    fn has_focus_inside(&self) -> bool {
        self.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN)
    }
}

fn main_menu() -> (gio::Menu, gtk::Button) {
    let menu = gio::Menu::new();
    let zoom = gio::Menu::new();
    let item = gio::MenuItem::new(None, None);
    item.set_attribute_value("custom", Some(&"zoom".to_variant()));
    zoom.append_item(&item);
    menu.append_section(None, &zoom);
    for section in [
        &[("_New Window", "app.new-window"), ("_Fullscreen", "win.fullscreen")][..],
        &[("_Reset", "win.reset"), ("Reset and _Clear", "win.clear")],
        &[("_Preferences", "app.preferences"), ("_Keyboard Shortcuts", "app.shortcuts"), ("_About Terminal", "app.about")],
    ] {
        let s = gio::Menu::new();
        section.iter().for_each(|(label, action)| s.append(Some(label), Some(action)));
        menu.append_section(None, &s);
    }
    let label = gtk::Button::builder().label("100%").tooltip_text("Normal Size").action_name("win.zoom-normal").css_classes(["flat", "numeric", "body"]).width_request(72).build();
    (menu, label)
}

fn zoom_row(label: &gtk::Button) -> gtk::Box {
    let row = gtk::Box::builder().spacing(12).halign(gtk::Align::Center).margin_top(3).margin_bottom(3).build();
    let round = |icon: &str, tip: &str, action: &str| gtk::Button::builder().icon_name(icon).tooltip_text(tip).action_name(action).css_classes(["circular", "flat"]).build();
    row.append(&round("zoom-out-symbolic", "Smaller Text", "win.zoom-out"));
    row.append(label);
    row.append(&round("zoom-in-symbolic", "Larger Text", "win.zoom-in"));
    row
}

/// All shortcuts, from the list that also sets them. libadwaita has a dialog
/// for this since 1.8.
fn shortcuts(parent: Option<&gtk::Window>) {
    let page = adw::PreferencesPage::new();
    let mut groups: Vec<(&str, adw::PreferencesGroup)> = Vec::new();
    for (_, keys, title, of) in SHORTCUTS {
        if !groups.iter().any(|(g, _)| g == of) {
            let g = adw::PreferencesGroup::builder().title(*of).build();
            page.add(&g);
            groups.push((of, g));
        }
        let row = adw::ActionRow::builder().title(*title).build();
        row.add_suffix(&gtk::ShortcutLabel::builder().accelerator(keys[0]).valign(gtk::Align::Center).build());
        groups.iter().filter(|(g, _)| g == of).for_each(|(_, g)| g.add(&row));
    }
    let d = adw::PreferencesDialog::builder().title("Keyboard Shortcuts").content_width(480).search_enabled(true).build();
    d.add(&page);
    d.present(parent);
}
