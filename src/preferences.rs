//! The preferences. The rows come from the declaration of the settings; the
//! colours and the font get something better than a list and a line of text.

use crate::palettes::{self, Colors, rgb};
use crate::settings::Settings;
use crate::tab;
use adw::prelude::*;
use gtk::{gdk, glib, graphene, pango};
use serde_json::Value;
use std::rc::Rc;

pub fn show(parent: Option<&gtk::Window>) -> adw::PreferencesDialog {
    let s = Settings::shared();
    let page = adw::PreferencesPage::new();
    let colors = adw::PreferencesGroup::builder().title("Colors").build();
    colors.add(&choices(&s));
    page.add(&colors);
    for (title, keys) in [("Appearance", &["style", "font"][..]), ("Cursor", &["cursor", "blink"]), ("Behavior", &["scrollback", "command", "bell", "notify", "confirm-close"])] {
        let group = adw::PreferencesGroup::builder().title(title).build();
        keys.iter().for_each(|k| group.add(&row(&s, k)));
        page.add(&group);
    }
    let d = adw::PreferencesDialog::builder().title("Preferences").content_width(560).build();
    d.add(&page);
    d.present(parent);
    d
}

fn row(s: &Rc<Settings>, key: &'static str) -> gtk::Widget {
    let d = s.declared(key);
    let text = |name: &str| d[name].as_str().unwrap_or_default().to_owned();
    let (title, subtitle) = (text("title"), text("subtitle"));
    match text("type").as_str() {
        _ if key == "font" => font_row(s, &title),
        "switch" => {
            let r = adw::SwitchRow::builder().title(title).subtitle(subtitle).active(s.bool(key)).build();
            let s = s.clone();
            r.connect_active_notify(move |r| s.set(key, r.is_active()));
            r.upcast()
        }
        "choice" => {
            let all = |name: &str| -> Vec<String> { d["choices"].as_array().into_iter().flatten().map(|c| c[name].as_str().unwrap_or_default().to_owned()).collect() };
            let (titles, values) = (all("title"), all("value"));
            let model = gtk::StringList::new(&titles.iter().map(String::as_str).collect::<Vec<_>>());
            let now = values.iter().position(|v| *v == s.string(key)).unwrap_or(0) as u32;
            let r = adw::ComboRow::builder().title(title).subtitle(subtitle).model(&model).selected(now).build();
            let s = s.clone();
            r.connect_selected_notify(move |r| {
                if let Some(v) = values.get(r.selected() as usize) {
                    s.set(key, v.as_str());
                }
            });
            r.upcast()
        }
        "number" => {
            let n = |v: &Value| v.as_f64().unwrap_or_default();
            let a = gtk::Adjustment::new(s.int(key) as f64, n(&d["min"]), n(&d["max"]), 1000.0, 10_000.0, 0.0);
            let r = adw::SpinRow::builder().title(title).subtitle(subtitle).adjustment(&a).numeric(true).build();
            let s = s.clone();
            r.connect_value_notify(move |r| s.set(key, r.value() as i64));
            r.upcast()
        }
        _ => {
            let r = adw::EntryRow::builder().title(title).text(s.string(key)).show_apply_button(true).tooltip_text(subtitle).build();
            let s = s.clone();
            r.connect_apply(move |r| s.set(key, r.text().trim()));
            r.upcast()
        }
    }
}

fn font_row(s: &Rc<Settings>, title: &str) -> gtk::Widget {
    // only fonts whose letters are all as wide
    let filter = gtk::CustomFilter::new(|o| o.downcast_ref::<pango::FontFace>().map(|f| f.family()).or_else(|| o.downcast_ref::<pango::FontFamily>().cloned()).is_none_or(|f| f.is_monospace()));
    let dialog = gtk::FontDialog::builder().title("Font").modal(true).filter(&filter).build();
    let pick = gtk::FontDialogButton::builder().dialog(&dialog).use_font(true).valign(gtk::Align::Center).font_desc(&tab::font(&s.string("font"))).build();
    let system = gtk::Button::builder().icon_name("edit-undo-symbolic").tooltip_text("Use the System Font").valign(gtk::Align::Center).css_classes(["flat"]).build();
    system.set_visible(!s.string("font").is_empty());
    let r = adw::ActionRow::builder().title(title).activatable_widget(&pick).build();
    r.add_suffix(&system);
    r.add_suffix(&pick);
    let (s1, b) = (s.clone(), system.clone());
    pick.connect_font_desc_notify(move |p| {
        let Some(f) = p.font_desc().filter(|f| *f != tab::font(&s1.string("font"))) else { return };
        s1.set("font", f.to_str().as_str());
        b.set_visible(true);
    });
    let s = s.clone();
    system.connect_clicked(move |b| {
        s.set("font", "");
        pick.set_font_desc(&tab::font(""));
        b.set_visible(false);
    });
    r.upcast()
}

/// Every scheme as a small terminal.
fn choices(s: &Rc<Settings>) -> gtk::FlowBox {
    let all = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).min_children_per_line(2).max_children_per_line(4).row_spacing(6).column_spacing(6).homogeneous(true).build();
    let names = s.declared("palette")["choices"].clone();
    let mut first: Option<gtk::ToggleButton> = None;
    for p in palettes::ALL {
        let name = names.as_array().into_iter().flatten().find(|c| c["value"] == p.id).and_then(|c| c["title"].as_str()).unwrap_or(p.id);
        let preview = Preview::new(p);
        preview.set_size_request(110, 64);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        content.append(&preview);
        content.append(&gtk::Label::builder().label(name).css_classes(["caption"]).build());
        let b = gtk::ToggleButton::builder().child(&content).active(s.string("palette") == p.id).css_classes(["flat", "palette"]).build();
        b.update_property(&[gtk::accessible::Property::Label(name)]);
        b.set_group(first.as_ref());
        first.get_or_insert_with(|| b.clone());
        let s = s.clone();
        b.connect_toggled(move |b| {
            if b.is_active() {
                s.set("palette", p.id);
            }
        });
        all.insert(&b, -1);
    }
    // the buttons take the focus, not the places they are in
    let mut child = all.first_child();
    while let Some(c) = child {
        c.set_focusable(false);
        child = c.next_sibling();
    }
    all
}

mod imp {
    use super::*;
    use gtk::subclass::prelude::*;
    use std::cell::Cell;

    #[derive(Default)]
    pub struct Preview {
        pub palette: Cell<Option<&'static palettes::Palette>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Preview {
        const NAME: &'static str = "SplashTerminalPreview";
        type Type = super::Preview;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Preview {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_overflow(gtk::Overflow::Hidden);
            let weak = self.obj().downgrade();
            let id = Rc::new(Cell::new(None));
            let mine = id.clone();
            id.set(Some(adw::StyleManager::default().connect_dark_notify(move |style| match weak.upgrade() {
                Some(p) => p.queue_draw(),
                None => {
                    if let Some(id) = mine.take() {
                        style.disconnect(id);
                    }
                }
            })));
        }
    }

    impl WidgetImpl for Preview {
        fn snapshot(&self, s: &gtk::Snapshot) {
            let Some(p) = self.palette.get() else { return };
            let c: &Colors = if adw::StyleManager::default().is_dark() { &p.dark } else { &p.light };
            let fill = |color: u32, x: f32, y: f32, w: f32, h: f32| {
                let c = rgb(color);
                s.append_color(&gdk::RGBA::new(f32::from(c.r) / 255.0, f32::from(c.g) / 255.0, f32::from(c.b) / 255.0, 1.0), &graphene::Rect::new(x, y, w, h));
            };
            fill(c.back, 0.0, 0.0, self.obj().width() as f32, self.obj().height() as f32);
            // words of a prompt and a listing
            for (row, words) in [&[(c.ansi[2], 22.0), (c.ansi[4], 16.0), (c.text, 30.0)][..], &[(c.ansi[1], 14.0), (c.text, 40.0)], &[(c.ansi[3], 26.0), (c.ansi[5], 20.0), (c.ansi[6], 18.0)], &[(c.text, 10.0), (c.cursor, 5.0)]].iter().enumerate() {
                let (mut x, y) = (10.0, 11.0 + row as f32 * 12.0);
                for (color, w) in *words {
                    let cursor = row == 3 && *color == c.cursor && *w < 6.0;
                    fill(*color, x, if cursor { y - 2.0 } else { y }, *w, if cursor { 9.0 } else { 5.0 });
                    x += w + 5.0;
                }
            }
        }
    }
}

glib::wrapper! {
    pub struct Preview(ObjectSubclass<imp::Preview>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Preview {
    fn new(p: &'static palettes::Palette) -> Preview {
        let o: Preview = glib::Object::new();
        glib::subclass::types::ObjectSubclassIsExt::imp(&o).palette.set(Some(p));
        o
    }
}
