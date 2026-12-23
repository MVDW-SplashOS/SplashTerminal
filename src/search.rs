//! The search bar of a window. It looks in the tab that is shown.

use crate::ui;
use crate::view::View;
use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

pub struct SearchBar {
    pub bar: gtk::SearchBar,
    pub entry: gtk::SearchEntry,
    pub status: gtk::Label,
    older: gtk::Button,
    newer: gtk::Button,
    view: RefCell<glib::WeakRef<View>>,
    busy: Cell<bool>,
}

impl SearchBar {
    pub fn new() -> Rc<SearchBar> {
        let entry = gtk::SearchEntry::builder().placeholder_text("Search").hexpand(true).search_delay(100).build();
        let status = gtk::Label::builder().css_classes(["dim-label", "numeric"]).build();
        let older = ui::icon_button("go-up-symbolic", "Previous Result");
        let newer = ui::icon_button("go-down-symbolic", "Next Result");
        let steps = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        steps.add_css_class("linked");
        steps.append(&older);
        steps.append(&newer);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.append(&entry);
        row.append(&status);
        row.append(&steps);
        let clamp = adw::Clamp::builder().maximum_size(500).child(&row).build();
        clamp.set_hexpand(true);
        let bar = gtk::SearchBar::builder().child(&clamp).show_close_button(true).build();
        bar.connect_entry(&entry);
        let s = Rc::new(SearchBar { bar, entry, status, older, newer, view: RefCell::default(), busy: Cell::default() });
        let on = |f: fn(&Rc<SearchBar>)| {
            let weak = Rc::downgrade(&s);
            move || weak.upgrade().iter().for_each(f)
        };
        let f = on(|s| s.look());
        s.entry.connect_search_changed(move |_| f());
        // enter goes up: what one looks for was just now
        let f = on(|s| s.step(true));
        s.entry.connect_activate(move |_| f());
        let f = on(|s| s.step(true));
        s.entry.connect_next_match(move |_| f());
        let f = on(|s| s.step(false));
        s.entry.connect_previous_match(move |_| f());
        let f = on(|s| s.step(true));
        s.older.connect_clicked(move |_| f());
        let f = on(|s| s.step(false));
        s.newer.connect_clicked(move |_| f());
        let f = on(|s| s.close());
        s.entry.connect_stop_search(move |_| f());
        let f = on(|s| if !s.bar.is_search_mode() { s.close() });
        s.bar.connect_search_mode_enabled_notify(move |_| f());
        s.show();
        s
    }

    fn view(&self) -> Option<View> {
        self.view.borrow().upgrade()
    }

    /// Another tab is shown.
    pub fn set_view(self: &Rc<Self>, view: Option<&View>) {
        if self.view().as_ref() == view {
            return;
        }
        if let Some(old) = self.view() {
            old.with(|t| t.search(""));
        }
        self.view.replace(view.map(|v| v.downgrade()).unwrap_or_default());
        if self.bar.is_search_mode() {
            self.look();
        }
    }

    pub fn open(self: &Rc<Self>) {
        // a word that is selected is what one looks for
        if let Some(text) = self.view().and_then(|v| v.selected()).filter(|t| !t.contains('\n') && t.chars().count() < 100) {
            self.entry.set_text(&text);
        }
        self.bar.set_search_mode(true);
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
        self.look();
    }

    pub fn close(&self) {
        self.bar.set_search_mode(false);
        if let Some(v) = self.view() {
            v.with(|t| t.search(""));
            v.grab_focus();
        }
    }

    fn look(self: &Rc<Self>) {
        let Some(v) = self.view().filter(|_| self.bar.is_search_mode()) else { return };
        let text = self.entry.text();
        v.with(|t| t.search(&text));
        self.go_on();
    }

    /// Looks through the lines, and later through those that came since.
    pub fn go_on(self: &Rc<Self>) {
        if self.busy.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local(move || {
            let Some(s) = weak.upgrade() else { return glib::ControlFlow::Break };
            let more = s.view().is_some_and(|v| {
                let more = v.with(|t| t.search_more(Duration::from_millis(5)));
                // the newest result is shown at once
                if v.peek(|t| t.is_searching() && matches!(t.search_status(), (None, 1..))) {
                    v.with(|t| t.search_step(true));
                }
                more
            });
            s.busy.set(more);
            s.show();
            if more { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
        });
    }

    pub fn step(&self, up: bool) {
        if let Some(v) = self.view() {
            v.with(|t| t.search_step(up));
        }
        self.show();
    }

    fn show(&self) {
        let (at, all) = self.view().map_or((None, 0), |v| v.peek(|t| t.search_status()));
        let empty = self.entry.text().is_empty();
        self.status.set_label(&match (empty, at, all) {
            (true, ..) => String::new(),
            (_, _, 0) if self.busy.get() => String::new(),
            (_, _, 0) => "No results".into(),
            (_, Some(n), all) => format!("{n} of {all}"),
            (_, None, all) => format!("{all}"),
        });
        for b in [&self.older, &self.newer] {
            b.set_sensitive(all > 0);
        }
        if !empty && all == 0 && !self.busy.get() { self.entry.add_css_class("error") } else { self.entry.remove_css_class("error") }
    }
}
