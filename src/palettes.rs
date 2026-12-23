//! The colour schemes, each for light and dark windows.

use libghostty_vt::color::Rgb;

pub struct Palette {
    pub id: &'static str,
    pub light: Colors,
    pub dark: Colors,
}

#[derive(Clone, Copy)]
pub struct Colors {
    pub back: u32,
    pub text: u32,
    pub cursor: u32,
    /// black red green yellow blue magenta cyan white, then the bright ones
    pub ansi: [u32; 16],
}

pub const fn rgb(c: u32) -> Rgb {
    Rgb { r: (c >> 16) as u8, g: (c >> 8) as u8, b: c as u8 }
}

/// The scheme with this id, or our own.
pub fn find(id: &str) -> &'static Palette {
    ALL.iter().find(|p| p.id == id).unwrap_or(&ALL[0])
}

pub const ALL: &[Palette] = &[
    Palette {
        id: "splash",
        light: Colors {
            back: 0xffffff,
            text: 0x1e2433,
            cursor: 0x2f6fed,
            ansi: [0x1e2433, 0xc4262e, 0x1e7d44, 0x946200, 0x2459c9, 0x8c3fb0, 0x0f7584, 0xc9cfda, 0x5d6679, 0xe0383f, 0x2a9455, 0xb27700, 0x3d78f0, 0xa655cc, 0x178ea0, 0xf2f4f8],
        },
        dark: Colors {
            back: 0x161a24,
            text: 0xe4e8f1,
            cursor: 0x6ea1ff,
            ansi: [0x262c3a, 0xf2666c, 0x6fcf8e, 0xf0bf5f, 0x6ea1ff, 0xc88bea, 0x5fcadb, 0xd3d9e5, 0x6d778d, 0xff8b8f, 0x93e2aa, 0xffd68a, 0x9abfff, 0xdcaaf6, 0x8be0ed, 0xffffff],
        },
    },
    Palette {
        id: "catppuccin",
        light: Colors {
            back: 0xeff1f5,
            text: 0x4c4f69,
            cursor: 0xdc8a78,
            ansi: [0x5c5f77, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0xacb0be, 0x6c6f85, 0xde293e, 0x49af3d, 0xeea02d, 0x456eff, 0xfe85d8, 0x2d9fa8, 0xbcc0cc],
        },
        dark: Colors {
            back: 0x1e1e2e,
            text: 0xcdd6f4,
            cursor: 0xf5e0dc,
            ansi: [0x45475a, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xa6adc8, 0x585b70, 0xf37799, 0x89d88b, 0xebd391, 0x74a8fc, 0xf2aede, 0x6bd7ca, 0xbac2de],
        },
    },
    Palette {
        id: "gruvbox",
        light: Colors {
            back: 0xfbf1c7,
            text: 0x3c3836,
            cursor: 0x3c3836,
            ansi: [0xfbf1c7, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0x7c6f64, 0x928374, 0x9d0006, 0x79740e, 0xb57614, 0x076678, 0x8f3f71, 0x427b58, 0x3c3836],
        },
        dark: Colors {
            back: 0x282828,
            text: 0xebdbb2,
            cursor: 0xebdbb2,
            ansi: [0x282828, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984, 0x928374, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2],
        },
    },
    Palette {
        id: "nord",
        light: Colors {
            back: 0xeceff4,
            text: 0x2e3440,
            cursor: 0x5e81ac,
            ansi: [0x3b4252, 0xbf616a, 0x6f8f58, 0xa8803b, 0x5e81ac, 0x9a6a92, 0x4f8a99, 0xd8dee9, 0x4c566a, 0xbf616a, 0x6f8f58, 0xa8803b, 0x5e81ac, 0x9a6a92, 0x4f8a99, 0xe5e9f0],
        },
        dark: Colors {
            back: 0x2e3440,
            text: 0xd8dee9,
            cursor: 0xd8dee9,
            ansi: [0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0, 0x4c566a, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4],
        },
    },
    Palette {
        id: "solarized",
        light: Colors {
            back: 0xfdf6e3,
            // base01: base00 of the original is hard to read
            text: 0x586e75,
            cursor: 0x586e75,
            ansi: [0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5, 0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3],
        },
        dark: Colors {
            back: 0x002b36,
            text: 0x93a1a1,
            cursor: 0x93a1a1,
            ansi: [0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5, 0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3],
        },
    },
    Palette {
        id: "tokyo-night",
        light: Colors {
            back: 0xe1e2e7,
            text: 0x3b4d8f,
            cursor: 0x3b4d8f,
            ansi: [0xb4b5b9, 0xf52a65, 0x587539, 0x8c6c3e, 0x2e7de9, 0x9854f1, 0x007197, 0x6172b0, 0xa1a6c5, 0xf52a65, 0x587539, 0x8c6c3e, 0x2e7de9, 0x9854f1, 0x007197, 0x3760bf],
        },
        dark: Colors {
            back: 0x1a1b26,
            text: 0xc0caf5,
            cursor: 0xc0caf5,
            ansi: [0x15161e, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6, 0x414868, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5],
        },
    },
    Palette {
        id: "tango",
        light: Colors {
            back: 0xffffff,
            text: 0x2e3436,
            cursor: 0x2e3436,
            ansi: [0x2e3436, 0xcc0000, 0x4e9a06, 0xc4a000, 0x3465a4, 0x75507b, 0x06989a, 0xd3d7cf, 0x555753, 0xef2929, 0x73d216, 0xedd400, 0x729fcf, 0xad7fa8, 0x34e2e2, 0xeeeeec],
        },
        dark: Colors {
            back: 0x1c1f20,
            text: 0xd3d7cf,
            cursor: 0xd3d7cf,
            ansi: [0x2e3436, 0xcc0000, 0x4e9a06, 0xc4a000, 0x3465a4, 0x75507b, 0x06989a, 0xd3d7cf, 0x555753, 0xef2929, 0x8ae234, 0xfce94f, 0x729fcf, 0xad7fa8, 0x34e2e2, 0xeeeeec],
        },
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG AA for the text and the cursor's own visibility.
    #[test]
    fn readable() {
        for p in ALL {
            for (which, c) in [("light", &p.light), ("dark", &p.dark)] {
                let (back, text) = (rgb(c.back), rgb(c.text));
                assert!(text.contrast(back) >= 4.5, "{} {which}: text {:.1}", p.id, text.contrast(back));
                assert!(rgb(c.cursor).contrast(back) >= 2.0, "{} {which}: cursor {:.1}", p.id, rgb(c.cursor).contrast(back));
            }
            assert!(rgb(p.light.back).perceived_luminance() > 0.5 && rgb(p.dark.back).perceived_luminance() < 0.5, "{}", p.id);
        }
        // our own: every colour that programs write with
        for c in [&ALL[0].light, &ALL[0].dark] {
            for i in (1..7).chain(9..15) {
                assert!(rgb(c.ansi[i]).contrast(rgb(c.back)) >= 3.0, "splash {i}: {:.1}", rgb(c.ansi[i]).contrast(rgb(c.back)));
            }
        }
        assert_eq!(find("no such").id, "splash");
        assert_eq!(find("nord").id, "nord");
    }
}
