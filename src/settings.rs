//! The settings. They are declared in `data/settings`, which also puts them
//! in the Settings app of SplashOS; both that app and our own preferences
//! write `~/.config/splashos/settings/<app id>.json`, and we follow the file.

use crate::APP_ID;
use gtk::prelude::*;
use gtk::{gio, glib};
use serde_json::{Map, Value};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

const DECLARATION: &str = include_str!("../data/settings/com.splashos.Terminal.json");

type Listener = Rc<dyn Fn() -> bool>;

pub struct Settings {
    path: PathBuf,
    declared: Vec<Value>,
    chosen: RefCell<Map<String, Value>>,
    listeners: RefCell<Vec<Listener>>,
    monitor: RefCell<Option<gio::FileMonitor>>,
}

thread_local! {
    static SHARED: RefCell<Option<Rc<Settings>>> = const { RefCell::new(None) };
}

impl Settings {
    /// The settings of this process.
    pub fn shared() -> Rc<Settings> {
        SHARED.with_borrow_mut(|s| s.get_or_insert_with(|| Settings::open(glib::user_config_dir().join("splashos/settings"))).clone())
    }

    pub fn open(dir: PathBuf) -> Rc<Settings> {
        let declaration: Value = serde_json::from_str(DECLARATION).expect("the settings declaration");
        let declared = declaration["groups"].as_array().into_iter().flatten().flat_map(|g| g["settings"].as_array().cloned().unwrap_or_default()).collect();
        let s = Rc::new(Settings { path: dir.join(format!("{APP_ID}.json")), declared, chosen: RefCell::default(), listeners: RefCell::default(), monitor: RefCell::default() });
        s.read();
        // a folder that is not there cannot be watched
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(m) = gio::File::for_path(&s.path).monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) {
            let weak = Rc::downgrade(&s);
            m.connect_changed(move |_, _, _, _| {
                if let Some(s) = weak.upgrade() {
                    let before = s.chosen.borrow().clone();
                    s.read();
                    if before != *s.chosen.borrow() {
                        s.tell();
                    }
                }
            });
            s.monitor.replace(Some(m));
        }
        s
    }

    /// `f` runs after every change, until it answers false.
    pub fn connect(&self, f: impl Fn() -> bool + 'static) {
        self.listeners.borrow_mut().push(Rc::new(f));
    }

    fn tell(&self) {
        let all = self.listeners.borrow().clone();
        for f in all {
            if !f() {
                self.listeners.borrow_mut().retain(|l| !Rc::ptr_eq(l, &f));
            }
        }
    }

    /// A missing or broken file means the defaults.
    fn read(&self) {
        let text = std::fs::read_to_string(&self.path).unwrap_or_default();
        self.chosen.replace(serde_json::from_str(&text).unwrap_or_default());
    }

    /// What the declaration says about a setting: title, choices, range.
    pub fn declared(&self, key: &str) -> &Value {
        self.declared.iter().find(|s| s["key"] == key).unwrap_or(&Value::Null)
    }

    /// The user's choice when it fits the declaration, else the default.
    fn value(&self, key: &str) -> Value {
        let d = self.declared(key);
        let fits = |v: &Value| match d["type"].as_str() {
            Some("switch") => v.is_boolean(),
            Some("number") => v.as_i64().is_some_and(|n| n >= d["min"].as_i64().unwrap_or(i64::MIN) && n <= d["max"].as_i64().unwrap_or(i64::MAX)),
            Some("choice") => d["choices"].as_array().is_some_and(|c| c.iter().any(|c| &c["value"] == v)),
            _ => v.is_string(),
        };
        self.chosen.borrow().get(key).filter(|v| fits(v)).unwrap_or(&d["default"]).clone()
    }

    pub fn string(&self, key: &str) -> String {
        self.value(key).as_str().unwrap_or_default().to_owned()
    }

    pub fn bool(&self, key: &str) -> bool {
        self.value(key).as_bool().unwrap_or_default()
    }

    pub fn int(&self, key: &str) -> i64 {
        self.value(key).as_i64().unwrap_or_default()
    }

    pub fn set(&self, key: &str, value: impl Into<Value>) {
        let value = value.into();
        if self.value(key) == value {
            return;
        }
        self.chosen.borrow_mut().insert(key.into(), value);
        let text = serde_json::to_string_pretty(&*self.chosen.borrow()).unwrap_or_default();
        let part = self.path.with_extension("json.part");
        if let Err(e) = std::fs::write(&part, text + "\n").and_then(|()| std::fs::rename(&part, &self.path)) {
            glib::g_warning!("splash", "cannot save {}: {e}", self.path.display());
        }
        self.tell();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_choices_and_nonsense() {
        let dir = std::env::temp_dir().join(format!("splash-terminal-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Settings::open(dir.clone());
        assert_eq!(s.string("palette"), "splash");
        assert_eq!(s.int("scrollback"), 10_000);
        assert!(s.bool("blink"));
        let told = Rc::new(std::cell::Cell::new(0));
        let t = told.clone();
        s.connect(move || {
            t.set(t.get() + 1);
            t.get() < 2
        });
        s.set("palette", "nord");
        s.set("palette", "nord");
        assert_eq!(told.get(), 1);
        s.set("blink", false);
        s.set("blink", true);
        assert_eq!(told.get(), 2, "it stops after it said false");
        drop(s);
        let s = Settings::open(dir.clone());
        assert_eq!(s.string("palette"), "nord");
        // by hand, and wrong
        std::fs::write(dir.join(format!("{APP_ID}.json")), r#"{"palette":"pink","scrollback":-4,"blink":"no","font":"Mono 9"}"#).unwrap();
        s.read();
        assert_eq!((s.string("palette").as_str(), s.int("scrollback"), s.bool("blink"), s.string("font").as_str()), ("splash", 10_000, true, "Mono 9"));
        std::fs::write(dir.join(format!("{APP_ID}.json")), "{").unwrap();
        s.read();
        assert_eq!(s.string("font"), "");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Every colour scheme can be chosen, and every choice exists.
    #[test]
    fn declared_palettes_exist() {
        let s = Settings::open(std::env::temp_dir().join(format!("splash-terminal-palettes-{}", std::process::id())));
        let declared: Vec<String> = s.declared("palette")["choices"].as_array().unwrap().iter().map(|c| c["value"].as_str().unwrap().into()).collect();
        assert_eq!(declared, crate::palettes::ALL.iter().map(|p| p.id).collect::<Vec<_>>());
    }
}
