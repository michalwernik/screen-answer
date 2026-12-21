//! Platform-independent answer layout and transparent ARGB32 pixels.
use crate::{answer::Answer, mode::AnswerMode};
use serde::{Deserialize, Serialize};

/// Independent ink size and internal padding levels, each from -2 through 2.
/// Public fields are clamped when rendering, including values from older configs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub size: i8,
    pub margin: i8,
}

impl Appearance {
    fn size_scale(self) -> f64 {
        [0.5, 0.75, 1.0, 1.125, 1.25][(self.size.clamp(-2, 2) + 2) as usize]
    }

    fn margin_scale(self) -> f64 {
        [1.2, 1.1, 1.0, 0.9, 0.8][(self.margin.clamp(-2, 2) + 2) as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Busy,
    Answer(Answer),
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icon {
    pub width: i32,
    pub height: i32,
    pub data: Vec<u8>,
}

/// Every update replaces all cells; no stale trailing answers can survive a new question.
pub fn cell_states(mut state: State, mode: AnswerMode, count: usize) -> Vec<Option<State>> {
    if count == 0 {
        return Vec::new();
    }
    let mut values = match state {
        State::Answer(answer) => answer.values(),
        _ => Vec::new(),
    };
    if values.len() > count || values.iter().any(|n| *n == 0 || *n > mode.max_choices()) {
        state = State::Error;
        values.clear();
    }
    let mut cells = vec![None; count];
    cells[0] = Some(
        values
            .first()
            .map(|n| State::Answer(Answer::Choice(*n)))
            .unwrap_or(state),
    );
    for (slot, &value) in values.iter().enumerate().skip(1) {
        cells[slot] = Some(State::Answer(Answer::Choice(value)));
    }
    cells
}

fn glyph(c: char) -> [u8; 7] {
    match c {
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],
        '?' => [14, 17, 1, 2, 4, 0, 4],
        '!' => [4, 4, 4, 4, 4, 0, 4],
        '…' => [0, 0, 0, 0, 0, 0, 21],
        _ => [0, 0, 0, 31, 0, 0, 0],
    }
}

fn dot_centers(n: u8) -> &'static [(i32, i32)] {
    match n {
        1 => &[(16, 16)],
        2 => &[(10, 16), (22, 16)],
        3 => &[(16, 10), (10, 22), (22, 22)],
        4 => &[(10, 10), (22, 10), (10, 22), (22, 22)],
        5 => &[(16, 6), (10, 16), (22, 16), (10, 26), (22, 26)],
        6 => &[(10, 6), (22, 6), (10, 16), (22, 16), (10, 26), (22, 26)],
        _ => &[],
    }
}

#[cfg(test)]
pub fn render_cell(state: State, mode: AnswerMode) -> Icon {
    render_cell_with_appearance(state, mode, Appearance::default())
}

/// Render a fixed 32×32 cell. Size changes glyph/pip size; margin changes the
/// internal content area (including pip spacing), never the shell's icon spacing.
/// Every combination retains a transparent border and is fitted before drawing.
pub fn render_cell_with_appearance(state: State, mode: AnswerMode, appearance: Appearance) -> Icon {
    let mut data = vec![0u8; 32 * 32 * 4];
    let size = appearance.size_scale();
    let margin = appearance.margin_scale();
    if let State::Answer(Answer::Choice(n)) = state
        && mode == AnswerMode::Dots
        && (1..=6).contains(&n)
    {
        // Size changes pip diameter without moving their centers. Margin also
        // changes their spacing, so the two controls are not interchangeable.
        let radius = 3.0 * size * margin;
        let reach = dot_centers(n)
            .iter()
            .map(|&(x, y)| (x - 16).abs().max((y - 16).abs()))
            .max()
            .unwrap_or(0) as f64;
        let spacing = if reach == 0.0 {
            margin
        } else {
            margin.min((14.0 - radius) / reach)
        };
        for &(cx, cy) in dot_centers(n) {
            let cx = 16.0 + f64::from(cx - 16) * spacing;
            let cy = 16.0 + f64::from(cy - 16) * spacing;
            for y in 1..31 {
                for x in 1..31 {
                    if (f64::from(x) - cx).powi(2) + (f64::from(y) - cy).powi(2) <= radius.powi(2) {
                        let i = (y as usize * 32 + x as usize) * 4;
                        data[i..i + 4].copy_from_slice(&[255; 4]);
                    }
                }
            }
        }
    } else {
        let symbol = match state {
            State::Idle => '-',
            State::Busy => '…',
            State::Error => '!',
            State::Answer(Answer::Unknown) => '?',
            State::Answer(Answer::Choice(n)) if (1..=mode.max_choices()).contains(&n) => {
                char::from(b'0' + n)
            }
            _ => '!',
        };
        // Fit the complete 5×7 glyph, not just its nonempty rows: status symbols
        // keep the same baseline as answers. Pixel-center sampling reproduces
        // the original x=9..23, y=5..25 bitmap exactly at the default levels.
        let scale = (size * margin).min(29.0 / 21.0);
        let rows = glyph(symbol);
        for y in 1..31 {
            for x in 1..31 {
                let col = ((f64::from(x) - 16.0) / scale + 7.5) / 3.0;
                let row = ((f64::from(y) - 15.0) / scale + 10.5) / 3.0;
                if (0.0..5.0).contains(&col)
                    && (0.0..7.0).contains(&row)
                    && rows[row as usize] & (1 << (4 - col as usize)) != 0
                {
                    let i = (y as usize * 32 + x as usize) * 4;
                    data[i..i + 4].copy_from_slice(&[255; 4]);
                }
            }
        }
    }
    Icon {
        width: 32,
        height: 32,
        data,
    }
}

/// Terminal preview of the same pixels delivered to both native tray adapters.
/// Three sample answers demonstrate single glyphs as well as a crowded pip cell.
pub fn preview(mode: AnswerMode, appearance: Appearance) -> String {
    let samples = [1, 3, mode.max_choices()]
        .map(|n| render_cell_with_appearance(State::Answer(Answer::Choice(n)), mode, appearance));
    let mut text = String::new();
    // Braille is a lossless 2×4 binary-pixel encoding, not an approximate sketch.
    let dots = [
        (0, 0, 0),
        (0, 1, 1),
        (0, 2, 2),
        (1, 0, 3),
        (1, 1, 4),
        (1, 2, 5),
        (0, 3, 6),
        (1, 3, 7),
    ];
    for row in 0..8 {
        if row != 0 {
            text.push('\n');
        }
        for (index, sample) in samples.iter().enumerate() {
            if index != 0 {
                text.push_str("  ");
            }
            for col in 0..16 {
                let mut bits = 0;
                for (dx, dy, bit) in dots {
                    if sample.data[((row * 4 + dy) * 32 + col * 2 + dx) * 4] != 0 {
                        bits |= 1 << bit;
                    }
                }
                text.push(char::from_u32(0x2800 + bits).expect("valid Braille codepoint"));
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answer::Choices;
    use std::collections::HashSet;

    fn components(icon: &Icon) -> usize {
        let mut points: HashSet<_> = icon
            .data
            .chunks_exact(4)
            .enumerate()
            .filter(|(_, p)| p[0] > 0)
            .map(|(i, _)| (i as i32 % 32, i as i32 / 32))
            .collect();
        let mut count = 0;
        while let Some(&start) = points.iter().next() {
            count += 1;
            let mut todo = vec![start];
            while let Some((x, y)) = todo.pop() {
                if points.remove(&(x, y)) {
                    todo.extend([(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]);
                }
            }
        }
        count
    }

    #[test]
    fn defaults_preserve_every_original_pixel() {
        for mode in [AnswerMode::Digits, AnswerMode::Dots] {
            let states = [
                State::Idle,
                State::Busy,
                State::Error,
                State::Answer(Answer::Unknown),
            ]
            .into_iter()
            .chain((0..=10).map(|n| State::Answer(Answer::Choice(n))));
            for state in states {
                let mut expected = vec![0; 4096];
                let mut pixel = |x: usize, y: usize| {
                    expected[(y * 32 + x) * 4..(y * 32 + x + 1) * 4].fill(255);
                };
                if let State::Answer(Answer::Choice(n)) = state
                    && mode == AnswerMode::Dots
                    && (1..=6).contains(&n)
                {
                    for &(cx, cy) in dot_centers(n) {
                        for y in cy - 3..=cy + 3 {
                            for x in cx - 3..=cx + 3 {
                                if (x - cx).pow(2) + (y - cy).pow(2) <= 9 {
                                    pixel(x as usize, y as usize);
                                }
                            }
                        }
                    }
                } else {
                    let symbol = match state {
                        State::Idle => '-',
                        State::Busy => '…',
                        State::Error => '!',
                        State::Answer(Answer::Unknown) => '?',
                        State::Answer(Answer::Choice(n))
                            if (1..=mode.max_choices()).contains(&n) =>
                        {
                            char::from(b'0' + n)
                        }
                        _ => '!',
                    };
                    for (row, bits) in glyph(symbol).iter().enumerate() {
                        for col in 0..5 {
                            if bits & (1 << (4 - col)) != 0 {
                                for dy in 0..3 {
                                    for dx in 0..3 {
                                        pixel(9 + col * 3 + dx, 5 + row * 3 + dy);
                                    }
                                }
                            }
                        }
                    }
                }
                assert_eq!(
                    render_cell(state, mode).data,
                    expected,
                    "{mode:?} {state:?}"
                );
            }
        }
    }

    #[test]
    fn appearance_levels_are_safe_and_preserve_pip_counts() {
        for mode in [AnswerMode::Digits, AnswerMode::Dots] {
            for size in -2..=2 {
                for margin in -2..=2 {
                    let appearance = Appearance { size, margin };
                    let states = [
                        State::Idle,
                        State::Busy,
                        State::Error,
                        State::Answer(Answer::Unknown),
                    ]
                    .into_iter()
                    .chain((1..=mode.max_choices()).map(|n| State::Answer(Answer::Choice(n))));
                    let mut images = HashSet::new();
                    for state in states {
                        let icon = render_cell_with_appearance(state, mode, appearance);
                        assert_eq!((icon.width, icon.height, icon.data.len()), (32, 32, 4096));
                        assert!(
                            icon.data.iter().any(|&b| b != 0),
                            "{appearance:?} {state:?}"
                        );
                        assert!(
                            icon.data
                                .chunks_exact(4)
                                .all(|p| p == [0; 4] || p == [255; 4])
                        );
                        for y in 0..32 {
                            for x in 0..32 {
                                if x == 0 || x == 31 || y == 0 || y == 31 {
                                    assert_eq!(
                                        &icon.data[(y * 32 + x) * 4..(y * 32 + x + 1) * 4],
                                        &[0; 4]
                                    );
                                }
                            }
                        }
                        if let State::Answer(Answer::Choice(n)) = state
                            && mode == AnswerMode::Dots
                        {
                            assert_eq!(components(&icon), usize::from(n), "{appearance:?} {n}");
                        }
                        assert!(
                            images.insert(icon.data),
                            "indistinct symbol {appearance:?} {state:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn controls_change_rendering_and_clamp_untrusted_levels() {
        for mode in [AnswerMode::Digits, AnswerMode::Dots] {
            let state = State::Answer(Answer::Choice(mode.max_choices()));
            let original = render_cell(state, mode);
            let size_images: Vec<_> = (-2..=2)
                .map(|size| {
                    render_cell_with_appearance(state, mode, Appearance { size, margin: 0 })
                })
                .collect();
            let margin_images: Vec<_> = (-2..=2)
                .map(|margin| {
                    render_cell_with_appearance(state, mode, Appearance { size: 0, margin })
                })
                .collect();
            for images in [&size_images, &margin_images] {
                for (i, image) in images.iter().enumerate() {
                    for other in &images[i + 1..] {
                        assert_ne!(image, other, "{mode:?}");
                    }
                }
            }
            assert_ne!(size_images[1], margin_images[3]);
            assert_ne!(size_images[3], margin_images[1]);
            assert_eq!(original, size_images[2]);
            for (input, bound) in [(i8::MIN, -2), (i8::MAX, 2)] {
                assert_eq!(
                    render_cell_with_appearance(
                        state,
                        mode,
                        Appearance {
                            size: input,
                            margin: input
                        }
                    ),
                    render_cell_with_appearance(
                        state,
                        mode,
                        Appearance {
                            size: bound,
                            margin: bound
                        }
                    ),
                );
            }
        }
        assert_eq!(
            serde_json::from_str::<Appearance>("{}").unwrap(),
            Appearance::default()
        );
        let appearance = Appearance {
            size: -2,
            margin: 2,
        };
        assert_eq!(
            serde_json::from_str::<Appearance>(&serde_json::to_string(&appearance).unwrap())
                .unwrap(),
            appearance
        );
    }

    #[test]
    fn preview_is_lossless_rasterized_braille() {
        let dots = [
            (0, 0, 0),
            (0, 1, 1),
            (0, 2, 2),
            (1, 0, 3),
            (1, 1, 4),
            (1, 2, 5),
            (0, 3, 6),
            (1, 3, 7),
        ];
        for mode in [AnswerMode::Digits, AnswerMode::Dots] {
            for appearance in [
                Appearance::default(),
                Appearance {
                    size: 2,
                    margin: -2,
                },
                Appearance {
                    size: -2,
                    margin: 2,
                },
            ] {
                let text = preview(mode, appearance);
                assert_eq!(text.lines().count(), 8);
                for (row, line) in text.lines().enumerate() {
                    let chars: Vec<_> = line.chars().collect();
                    assert_eq!(chars.len(), 52);
                    for (sample, n) in [1, 3, mode.max_choices()].into_iter().enumerate() {
                        let icon = render_cell_with_appearance(
                            State::Answer(Answer::Choice(n)),
                            mode,
                            appearance,
                        );
                        for col in 0..16 {
                            let bits = chars[sample * 18 + col] as u32 - 0x2800;
                            for (dx, dy, bit) in dots {
                                assert_eq!(
                                    bits & (1 << bit) != 0,
                                    icon.data[((row * 4 + dy) * 32 + col * 2 + dx) * 4] != 0
                                );
                            }
                        }
                    }
                }
            }
            assert_ne!(
                preview(mode, Appearance::default()),
                preview(mode, Appearance { size: 1, margin: 0 })
            );
            assert_ne!(
                preview(mode, Appearance::default()),
                preview(mode, Appearance { size: 0, margin: 1 })
            );
        }
    }

    #[test]
    fn digits_and_statuses_are_distinct_and_transparent() {
        let mut images: Vec<_> = (1..=9)
            .map(|n| render_cell(State::Answer(Answer::Choice(n)), AnswerMode::Digits))
            .collect();
        for state in [
            State::Idle,
            State::Busy,
            State::Error,
            State::Answer(Answer::Unknown),
        ] {
            images.push(render_cell(state, AnswerMode::Digits));
        }
        for (i, image) in images.iter().enumerate() {
            assert_eq!(
                (image.width, image.height, image.data.len()),
                (32, 32, 4096)
            );
            assert!(
                image
                    .data
                    .chunks_exact(4)
                    .all(|p| p == [0; 4] || p == [255; 4])
            );
            assert_eq!(&image.data[..4], &[0; 4]);
            for other in &images[i + 1..] {
                assert_ne!(image.data, other.data);
            }
        }
    }

    #[test]
    fn dots_have_one_component_per_pip() {
        assert_eq!(
            dot_centers(5),
            &[(16, 6), (10, 16), (22, 16), (10, 26), (22, 26)]
        );
        assert_eq!(
            dot_centers(6),
            &[(10, 6), (22, 6), (10, 16), (22, 16), (10, 26), (22, 26)]
        );
        for n in 1..=AnswerMode::Dots.max_choices() {
            let icon = render_cell(State::Answer(Answer::Choice(n)), AnswerMode::Dots);
            assert_eq!(components(&icon), n as usize);
        }
    }

    #[test]
    fn cell_updates_clear_old_answers_and_reject_invalid_or_oversized_sets() {
        let multi = State::Answer(Answer::Multiple(Choices::new(&[1, 3, 6]).unwrap()));
        let cells = cell_states(multi, AnswerMode::Dots, 6);
        assert_eq!(
            cells[..3],
            [
                Some(State::Answer(Answer::Choice(1))),
                Some(State::Answer(Answer::Choice(3))),
                Some(State::Answer(Answer::Choice(6)))
            ]
        );
        assert!(cells[3..].iter().all(Option::is_none));
        for state in [
            State::Busy,
            State::Idle,
            State::Error,
            State::Answer(Answer::Unknown),
        ] {
            let cells = cell_states(state, AnswerMode::Dots, 6);
            assert_eq!(cells[0], Some(state));
            assert!(cells[1..].iter().all(Option::is_none));
        }
        for state in [
            multi,
            State::Answer(Answer::Choice(0)),
            State::Answer(Answer::Choice(7)),
        ] {
            assert_eq!(
                cell_states(state, AnswerMode::Dots, 1),
                vec![Some(State::Error)]
            );
        }
        assert!(cell_states(State::Idle, AnswerMode::Digits, 0).is_empty());
    }
}
