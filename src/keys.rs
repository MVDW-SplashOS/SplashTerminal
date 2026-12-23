//! Keys as GTK names them, to keys as libghostty names them.

use gtk::gdk;
use libghostty_vt::key::{Key, Mods};

pub fn mods(state: gdk::ModifierType) -> Mods {
    use gdk::ModifierType as M;
    [(M::SHIFT_MASK, Mods::SHIFT), (M::CONTROL_MASK, Mods::CTRL), (M::ALT_MASK, Mods::ALT), (M::SUPER_MASK, Mods::SUPER), (M::LOCK_MASK, Mods::CAPS_LOCK)]
        .into_iter()
        .filter(|(m, _)| state.contains(*m))
        .fold(Mods::empty(), |all, (_, m)| all | m)
}

/// The text a key types, without control characters: those we make.
pub fn text(sym: gdk::Key) -> Option<String> {
    sym.to_unicode().filter(|c| !c.is_control()).map(Into::into)
}

/// Keys that write are named by their place on the keyboard, others by what
/// they mean: a Caps Lock that the user made an Escape is an Escape.
pub fn key(sym: gdk::Key, code: u32) -> Key {
    named(sym).or_else(|| placed(code)).unwrap_or(Key::Unidentified)
}

#[rustfmt::skip]
fn named(sym: gdk::Key) -> Option<Key> {
    use gdk::Key as G;
    const F: [Key; 24] = [
        Key::F1, Key::F2, Key::F3, Key::F4, Key::F5, Key::F6, Key::F7, Key::F8, Key::F9, Key::F10, Key::F11, Key::F12,
        Key::F13, Key::F14, Key::F15, Key::F16, Key::F17, Key::F18, Key::F19, Key::F20, Key::F21, Key::F22, Key::F23, Key::F24,
    ];
    const PAD: [Key; 10] = [
        Key::Numpad0, Key::Numpad1, Key::Numpad2, Key::Numpad3, Key::Numpad4, Key::Numpad5, Key::Numpad6, Key::Numpad7, Key::Numpad8, Key::Numpad9,
    ];
    let raw = sym.into_glib_raw();
    if let Some(i) = raw.checked_sub(G::F1.into_glib_raw()).filter(|i| *i < 24) {
        return Some(F[i as usize]);
    }
    if let Some(i) = raw.checked_sub(G::KP_0.into_glib_raw()).filter(|i| *i < 10) {
        return Some(PAD[i as usize]);
    }
    Some(match sym {
        G::Return | G::ISO_Enter => Key::Enter,
        G::Tab | G::ISO_Left_Tab => Key::Tab,
        G::BackSpace => Key::Backspace,
        G::Escape => Key::Escape,
        G::Delete => Key::Delete,
        G::Insert => Key::Insert,
        G::Home => Key::Home,
        G::End => Key::End,
        G::Page_Up => Key::PageUp,
        G::Page_Down => Key::PageDown,
        G::Up => Key::ArrowUp,
        G::Down => Key::ArrowDown,
        G::Left => Key::ArrowLeft,
        G::Right => Key::ArrowRight,
        G::KP_Enter => Key::NumpadEnter,
        G::KP_Add => Key::NumpadAdd,
        G::KP_Subtract => Key::NumpadSubtract,
        G::KP_Multiply => Key::NumpadMultiply,
        G::KP_Divide => Key::NumpadDivide,
        G::KP_Decimal => Key::NumpadDecimal,
        G::KP_Separator => Key::NumpadSeparator,
        G::KP_Equal => Key::NumpadEqual,
        G::KP_Up => Key::NumpadUp,
        G::KP_Down => Key::NumpadDown,
        G::KP_Left => Key::NumpadLeft,
        G::KP_Right => Key::NumpadRight,
        G::KP_Home => Key::NumpadHome,
        G::KP_End => Key::NumpadEnd,
        G::KP_Page_Up => Key::NumpadPageUp,
        G::KP_Page_Down => Key::NumpadPageDown,
        G::KP_Insert => Key::NumpadInsert,
        G::KP_Delete => Key::NumpadDelete,
        G::KP_Begin => Key::NumpadBegin,
        G::Shift_L => Key::ShiftLeft,
        G::Shift_R => Key::ShiftRight,
        G::Control_L => Key::ControlLeft,
        G::Control_R => Key::ControlRight,
        G::Alt_L | G::Meta_L => Key::AltLeft,
        G::Alt_R | G::Meta_R | G::ISO_Level3_Shift => Key::AltRight,
        G::Super_L => Key::MetaLeft,
        G::Super_R => Key::MetaRight,
        G::Caps_Lock => Key::CapsLock,
        G::Num_Lock => Key::NumLock,
        G::Scroll_Lock => Key::ScrollLock,
        G::Print => Key::PrintScreen,
        G::Pause => Key::Pause,
        G::Menu => Key::ContextMenu,
        G::Help => Key::Help,
        _ => return None,
    })
}

/// X11 and Wayland both count from Linux' own codes, plus 8.
#[rustfmt::skip]
fn placed(code: u32) -> Option<Key> {
    const ROWS: [(u32, &[Key]); 4] = [
        (10, &[Key::Digit1, Key::Digit2, Key::Digit3, Key::Digit4, Key::Digit5, Key::Digit6, Key::Digit7, Key::Digit8, Key::Digit9, Key::Digit0, Key::Minus, Key::Equal]),
        (24, &[Key::Q, Key::W, Key::E, Key::R, Key::T, Key::Y, Key::U, Key::I, Key::O, Key::P, Key::BracketLeft, Key::BracketRight]),
        (38, &[Key::A, Key::S, Key::D, Key::F, Key::G, Key::H, Key::J, Key::K, Key::L, Key::Semicolon, Key::Quote, Key::Backquote]),
        (51, &[Key::Backslash, Key::Z, Key::X, Key::C, Key::V, Key::B, Key::N, Key::M, Key::Comma, Key::Period, Key::Slash]),
    ];
    ROWS.iter().find_map(|(from, keys)| keys.get(code.checked_sub(*from)? as usize).copied()).or(match code {
        65 => Some(Key::Space),
        94 => Some(Key::IntlBackslash),
        97 => Some(Key::IntlRo),
        132 => Some(Key::IntlYen),
        _ => None,
    })
}

trait Raw {
    fn into_glib_raw(self) -> u32;
}

impl Raw for gdk::Key {
    fn into_glib_raw(self) -> u32 {
        gtk::glib::translate::IntoGlib::into_glib(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_and_meanings() {
        // a French keyboard: the letter a where others have q
        assert_eq!(key(gdk::Key::a, 24), Key::Q);
        assert_eq!(key(gdk::Key::m, 47), Key::Semicolon);
        assert_eq!((key(gdk::Key::_0, 19), key(gdk::Key::slash, 61), key(gdk::Key::grave, 49)), (Key::Digit0, Key::Slash, Key::Backquote));
        assert_eq!(key(gdk::Key::Escape, 66), Key::Escape, "a changed Caps Lock");
        assert_eq!((key(gdk::Key::F1, 67), key(gdk::Key::F12, 96), key(gdk::Key::F24, 0)), (Key::F1, Key::F12, Key::F24));
        assert_eq!((key(gdk::Key::KP_0, 90), key(gdk::Key::KP_9, 81), key(gdk::Key::KP_Home, 79)), (Key::Numpad0, Key::Numpad9, Key::NumpadHome));
        assert_eq!(key(gdk::Key::ISO_Left_Tab, 23), Key::Tab);
        assert_eq!(key(gdk::Key::AudioMute, 121), Key::Unidentified);
        assert_eq!((text(gdk::Key::Return), text(gdk::Key::eacute), text(gdk::Key::Shift_L)), (None, Some("é".into()), None));
        assert_eq!(mods(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::BUTTON1_MASK), Mods::CTRL | Mods::SHIFT);
    }
}
