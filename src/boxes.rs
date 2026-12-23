//! Lines, blocks and dots that must touch their neighbours. Fonts draw them
//! for their own line height, which leaves gaps; here they fill the cell.

/// In the pixels of a cell, from its top left corner.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// x, y, width, height and how opaque
    Rect(f32, f32, f32, f32, f32),
    Fill(Vec<(f32, f32)>),
    Stroke(Vec<(f32, f32)>, f32),
    /// from, corner, to: a line, a quarter of a circle, a line
    Arc { from: (f32, f32), corner: (f32, f32), to: (f32, f32), radius: f32, line: f32 },
}

/// Whether [`shapes`] draws this one.
pub fn ours(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{259f}' | '\u{2800}'..='\u{28ff}' | '\u{e0b0}'..='\u{e0b3}' | '\u{1fb00}'..='\u{1fb3b}')
}

// ways out of the middle: up right down left; 1 light, 2 heavy, 3 double
#[rustfmt::skip]
const ARMS: [[u8; 4]; 128] = {
    const Z: [u8; 4] = [0; 4];
    [
        [0,1,0,1], [0,2,0,2], [1,0,1,0], [2,0,2,0], Z, Z, Z, Z, Z, Z, Z, Z,
        [0,1,1,0], [0,2,1,0], [0,1,2,0], [0,2,2,0],
        [0,0,1,1], [0,0,1,2], [0,0,2,1], [0,0,2,2],
        [1,1,0,0], [1,2,0,0], [2,1,0,0], [2,2,0,0],
        [1,0,0,1], [1,0,0,2], [2,0,0,1], [2,0,0,2],
        [1,1,1,0], [1,2,1,0], [2,1,1,0], [1,1,2,0], [2,1,2,0], [2,2,1,0], [1,2,2,0], [2,2,2,0],
        [1,0,1,1], [1,0,1,2], [2,0,1,1], [1,0,2,1], [2,0,2,1], [2,0,1,2], [1,0,2,2], [2,0,2,2],
        [0,1,1,1], [0,1,1,2], [0,2,1,1], [0,2,1,2], [0,1,2,1], [0,1,2,2], [0,2,2,1], [0,2,2,2],
        [1,1,0,1], [1,1,0,2], [1,2,0,1], [1,2,0,2], [2,1,0,1], [2,1,0,2], [2,2,0,1], [2,2,0,2],
        [1,1,1,1], [1,1,1,2], [1,2,1,1], [1,2,1,2], [2,1,1,1], [1,1,2,1], [2,1,2,1], [2,1,1,2],
        [2,2,1,1], [1,1,2,2], [1,2,2,1], [2,2,1,2], [1,2,2,2], [2,1,2,2], [2,2,2,1], [2,2,2,2],
        Z, Z, Z, Z,
        [0,3,0,3], [3,0,3,0],
        [0,3,1,0], [0,1,3,0], [0,3,3,0], [0,0,1,3], [0,0,3,1], [0,0,3,3],
        [1,3,0,0], [3,1,0,0], [3,3,0,0], [1,0,0,3], [3,0,0,1], [3,0,0,3],
        [1,3,1,0], [3,1,3,0], [3,3,3,0], [1,0,1,3], [3,0,3,1], [3,0,3,3],
        [0,3,1,3], [0,1,3,1], [0,3,3,3], [1,3,0,3], [3,1,0,1], [3,3,0,3],
        [1,3,1,3], [3,1,3,1], [3,3,3,3],
        Z, Z, Z, Z, Z, Z, Z,
        [0,0,0,1], [1,0,0,0], [0,1,0,0], [0,0,1,0], [0,0,0,2], [2,0,0,0], [0,2,0,0], [0,0,2,0],
        [0,2,0,1], [1,0,2,0], [0,1,0,2], [2,0,1,0],
    ]
};

/// How `c` looks in a cell of `w` by `h`.
pub fn shapes(c: char, w: f32, h: f32) -> Vec<Shape> {
    use Shape::*;
    let light = (h / 16.0).round().max(1.0);
    // odd stays odd: both are sharp around the same middle
    let heavy = light + 2.0;
    // the middle of a light line whose edges are whole pixels
    let middle = |size: f32| ((size - light) / 2.0).floor() + light / 2.0;
    let (cx, cy) = (middle(w), middle(h));
    let full = |x: f32, y: f32, w: f32, h: f32| Rect(x, y, w, h, 1.0);
    let n = c as u32;
    match c {
        // dashes: 3, 4 and 2 of them
        '\u{2504}'..='\u{250b}' | '\u{254c}'..='\u{254f}' => {
            let (count, i) = match n {
                0x254c.. => (2, n - 0x254c),
                0x2508.. => (4, n - 0x2508),
                _ => (3, n - 0x2504),
            };
            let line = if i % 2 == 1 { heavy } else { light };
            let upright = i >= 2;
            let size = if upright { h } else { w };
            let step = size / count as f32;
            let gap = (step / 3.0).round().max(1.0);
            (0..count)
                .map(|i| {
                    let (from, to) = ((i as f32 * step + gap / 2.0).round(), ((i + 1) as f32 * step - gap / 2.0).round());
                    if upright { full(cx - line / 2.0, from, line, to - from) } else { full(from, cy - line / 2.0, to - from, line) }
                })
                .collect()
        }
        '\u{256d}'..='\u{2570}' => {
            let (right, down) = (matches!(c, '╭' | '╰'), matches!(c, '╭' | '╮'));
            vec![Arc { from: (cx, if down { h } else { 0.0 }), corner: (cx, cy), to: (if right { w } else { 0.0 }, cy), radius: cx.min(cy), line: light }]
        }
        '╱' => vec![Stroke(vec![(w, 0.0), (0.0, h)], light)],
        '╲' => vec![Stroke(vec![(0.0, 0.0), (w, h)], light)],
        '╳' => [shapes('╱', w, h), shapes('╲', w, h)].concat(),
        '\u{2500}'..='\u{257f}' => arms(ARMS[(n - 0x2500) as usize], (w, h), (cx, cy), (light, heavy)),
        '▀' => vec![full(0.0, 0.0, w, (h / 2.0).round())],
        '\u{2581}'..='\u{2588}' => {
            let part = (h * (n - 0x2580) as f32 / 8.0).round();
            vec![full(0.0, h - part, w, part)]
        }
        '\u{2589}'..='\u{258f}' => vec![full(0.0, 0.0, (w * (0x2590 - n) as f32 / 8.0).round().max(1.0), h)],
        '▐' => {
            let left = (w / 2.0).round();
            vec![full(left, 0.0, w - left, h)]
        }
        '\u{2591}'..='\u{2593}' => vec![Rect(0.0, 0.0, w, h, (n - 0x2590) as f32 / 4.0)],
        '▔' => vec![full(0.0, 0.0, w, (h / 8.0).round().max(1.0))],
        '▕' => {
            let part = (w / 8.0).round().max(1.0);
            vec![full(w - part, 0.0, part, h)]
        }
        // quarters: 1 up left, 2 up right, 4 down left, 8 down right
        '\u{2596}'..='\u{259f}' => mosaic([4, 8, 1, 13, 9, 7, 11, 2, 6, 14][(n - 0x2596) as usize], 2, w, h),
        // sixths; the empty, half and full ones have characters elsewhere
        '\u{1fb00}'..='\u{1fb3b}' => {
            let mut bits = n - 0x1fb00 + 1;
            bits += u32::from(bits >= 0b010101);
            bits += u32::from(bits >= 0b101010);
            mosaic(bits, 3, w, h)
        }
        '\u{2800}'..='\u{28ff}' => {
            let dot = (w / 4.0).min(h / 8.0).round().max(1.0);
            // which bit is which place, two columns by four rows
            [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)]
                .iter()
                .enumerate()
                .filter(|(bit, _)| (n - 0x2800) >> bit & 1 == 1)
                .map(|(_, &(col, row))| {
                    let at = |size: f32, parts: f32, i: i32| (size * (2 * i + 1) as f32 / (2.0 * parts) - dot / 2.0).round();
                    full(at(w, 2.0, col), at(h, 4.0, row), dot, dot)
                })
                .collect()
        }
        '\u{e0b0}' => vec![Fill(vec![(0.0, 0.0), (w, h / 2.0), (0.0, h)])],
        '\u{e0b1}' => vec![Stroke(vec![(0.0, 0.0), (w, h / 2.0), (0.0, h)], light)],
        '\u{e0b2}' => vec![Fill(vec![(w, 0.0), (0.0, h / 2.0), (w, h)])],
        '\u{e0b3}' => vec![Stroke(vec![(w, 0.0), (0.0, h / 2.0), (w, h)], light)],
        _ => vec![],
    }
}

/// Two columns of `rows`, one bit each, along the rows first.
fn mosaic(bits: u32, rows: u32, w: f32, h: f32) -> Vec<Shape> {
    let edge = |i: u32, of: u32, size: f32| (size * i as f32 / of as f32).round();
    (0..rows * 2)
        .filter(|i| bits >> i & 1 == 1)
        .map(|i| {
            let (x, y) = (i % 2, i / 2);
            let (left, top) = (edge(x, 2, w), edge(y, rows, h));
            Shape::Rect(left, top, edge(x + 1, 2, w) - left, edge(y + 1, rows, h) - top, 1.0)
        })
        .collect()
}

fn arms(arms: [u8; 4], (w, h): (f32, f32), (cx, cy): (f32, f32), (light, heavy): (f32, f32)) -> Vec<Shape> {
    let thick = |arm: u8| match arm {
        1 => light,
        2 => heavy,
        _ => 0.0,
    };
    let mut out = Vec::new();
    for (i, &arm) in arms.iter().enumerate() {
        if arm == 0 {
            continue;
        }
        let opposite = arms[(i + 2) % 4];
        // those to the left or above, and to the right or below
        let (before, after) = if i % 2 == 0 { (arms[3], arms[1]) } else { (arms[0], arms[2]) };
        // each line: its middle beside ours, its width, and where it begins,
        // counted from the middle in the direction of the arm
        let lines: Vec<(f32, f32, f32)> = if arm == 3 {
            [(-light, before, after), (light, after, before)]
                .map(|(beside, near, far)| {
                    let begin = match (near, far) {
                        (3, _) => light / 2.0,
                        _ if opposite == 3 => -light / 2.0,
                        (_, 3) => -light * 1.5,
                        _ => -thick(near).max(thick(far)).max(light) / 2.0,
                    };
                    (beside, light, begin)
                })
                .into()
        } else {
            let begin = match (before, after) {
                (3, _) | (_, 3) if opposite != 0 => -light / 2.0,
                (3, 3) => light / 2.0,
                (3, _) | (_, 3) => -light * 1.5,
                _ => -thick(before).max(thick(after)).max(light) / 2.0,
            };
            vec![(0.0, thick(arm), begin)]
        };
        for (beside, line, begin) in lines {
            let (x, y) = (cx + beside - line / 2.0, cy + beside - line / 2.0);
            out.push(match i {
                0 => Shape::Rect(x, 0.0, line, cy - begin, 1.0),
                1 => Shape::Rect(cx + begin, y, w - cx - begin, line, 1.0),
                2 => Shape::Rect(x, cy + begin, line, h - cy - begin, 1.0),
                _ => Shape::Rect(0.0, y, cx - begin, line, 1.0),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f32 = 9.0;
    const H: f32 = 20.0;

    /// The pixels a character covers.
    fn pixels(c: char) -> Vec<String> {
        let shapes = shapes(c, W, H);
        let inside = |x: f32, y: f32| shapes.iter().any(|s| matches!(s, Shape::Rect(l, t, w, h, _) if x > *l && x < l + w && y > *t && y < t + h));
        (0..H as i32).map(|y| (0..W as i32).map(|x| if inside(x as f32 + 0.5, y as f32 + 0.5) { '#' } else { '.' }).collect()).collect()
    }

    #[test]
    fn everything_has_a_shape_inside_its_cell() {
        for c in (0x2500..=0x259f).chain(0x2801..=0x28ff).chain(0xe0b0..=0xe0b3).chain(0x1fb00..=0x1fb3b).filter_map(char::from_u32) {
            assert!(ours(c));
            let all = shapes(c, W, H);
            assert!(!all.is_empty(), "{c}");
            for s in all {
                if let Shape::Rect(x, y, w, h, a) = s {
                    assert!(x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0 && x + w <= W && y + h <= H && a > 0.0, "{c} {s:?}");
                    assert!([x, y, w, h].iter().all(|n| n.fract() == 0.0), "not sharp: {c} {s:?}");
                }
            }
        }
        assert!(shapes('\u{2800}', W, H).is_empty(), "the empty one");
        assert!(!ours('a') && shapes('a', W, H).is_empty());
    }

    #[test]
    fn corners_and_crossings() {
        // light: one pixel, and the corner is closed
        let p = pixels('┌');
        assert_eq!(p[8], ".........");
        assert_eq!(p[9], "....#####");
        assert_eq!(p[10], "....#....");
        assert_eq!(p[19], "....#....");
        let p = pixels('╔');
        assert_eq!(&p[7..13], [".........", "...######", "...#.....", "...#.####", "...#.#...", "...#.#..."]);
        let p = pixels('╬');
        assert_eq!(&p[7..12], ["...#.#...", "####.####", ".........", "####.####", "...#.#..."]);
        let p = pixels('╤');
        assert_eq!(&p[7..12], [".........", "#########", ".........", "#########", "....#...."]);
        let p = pixels('╢');
        assert_eq!(p[9], "####.#...");
        let p = pixels('┿');
        assert_eq!((p[7].as_str(), p[8].as_str(), p[10].as_str()), ("....#....", "#########", "#########"));
    }

    #[test]
    fn blocks_and_dots() {
        assert_eq!(pixels('█').concat(), "#".repeat(180));
        assert_eq!((pixels('▄')[9].as_str(), pixels('▄')[10].as_str()), (".........", "#########"));
        assert_eq!(pixels('▌')[0], "#####....");
        assert_eq!(pixels('▐')[0], ".....####", "the two halves make a whole");
        assert_eq!((pixels('▞')[0].as_str(), pixels('▞')[19].as_str()), (".....####", "#####...."));
        assert_eq!((pixels('▙')[0].as_str(), pixels('▙')[19].as_str()), ("#####....", "#########"));
        // the first and last of the sixths
        assert_eq!((pixels('\u{1fb00}')[0].as_str(), pixels('\u{1fb00}')[8].as_str()), ("#####....", "........."));
        assert_eq!((pixels('\u{1fb3b}')[0].as_str(), pixels('\u{1fb3b}')[19].as_str()), (".....####", "#########"));
        assert_eq!(shapes('⣿', W, H).len(), 8);
        assert_eq!(shapes('▒', W, H), [Shape::Rect(0.0, 0.0, W, H, 0.5)]);
    }
}
