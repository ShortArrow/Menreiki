use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::geometry::Rect;

/// One recognized word and where it sits on the page image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Span {
    /// Recognized text of the word.
    pub text: String,
    /// Bounding box of the word, in page-image pixels.
    pub rect: Rect,
}

/// One recognized text line in reading order.
///
/// `text` is stored, not rebuilt from `words`, because word joining is
/// engine- and language-dependent; adapters should compose it with
/// [`compose_line_text`] unless the engine's own line text is trustworthy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrLine {
    /// Full text of the line.
    pub text: String,
    /// Words of the line.
    pub words: Vec<Span>,
}

/// Joins recognized words into line text, inserting a space only where the
/// horizontal gap between neighboring word boxes looks like a real space.
///
/// OCR engines that split CJK lines into one-character words (Windows OCR
/// does) would otherwise scatter spaces through Japanese text and break
/// every downstream string match.
pub fn compose_line_text(words: &[Span]) -> String {
    let mut text = String::new();
    let mut previous: Option<&Span> = None;
    for word in words {
        if let Some(previous) = previous {
            let gap = word.rect.x - (previous.rect.x + previous.rect.width);
            let reference = previous.rect.height.max(word.rect.height);
            if gap > reference * 0.33 {
                text.push(' ');
            }
        }
        text.push_str(&word.text);
        previous = Some(word);
    }
    text
}

/// Rejoins OCR lines that are really one line of text split into pieces — the
/// way an engine fragments widely letter-spaced text (a title-block company
/// name 「犬 芝 工 業 株 式 会 社」 becoming one line per character), whether it
/// runs across the page (horizontal) or, when a horizontal label is rotated
/// 90°, down it (vertical).
///
/// Only runs of *single-character* fragments merge, connecting each to a
/// collinear neighbour that is close in the reading direction. Multi-character
/// lines (a table cell, a label) never merge, so text separated by a ruling
/// line into adjacent cells stays apart. Each run reads in the direction it is
/// most spread — left-to-right for a row, top-to-bottom for a column.
pub fn merge_row_fragments(page: &PageOcr) -> PageOcr {
    let mut lines: Vec<OcrLine> = Vec::new();
    let mut frags: Vec<(Rect, &OcrLine)> = Vec::new();
    for line in &page.lines {
        match line_bounds(&page.level_words(&line.words)) {
            Some(rect) if is_single_char(line) => frags.push((rect, line)),
            _ => lines.push(line.clone()),
        }
    }

    let mut parent: Vec<usize> = (0..frags.len()).collect();
    for a in 0..frags.len() {
        for b in (a + 1)..frags.len() {
            if collinear_neighbours(&frags[a].0, &frags[b].0) {
                let (ra, rb) = (find_root(&mut parent, a), find_root(&mut parent, b));
                parent[ra] = rb;
            }
        }
    }

    let mut runs: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..frags.len() {
        let root = find_root(&mut parent, i);
        runs.entry(root).or_default().push(i);
    }
    // Runs in page order of their first fragment, so the output order does
    // not depend on the map's iteration order.
    let mut runs: Vec<Vec<usize>> = runs.into_values().collect();
    runs.sort_by_key(|members| members[0]);
    for members in runs {
        if members.len() == 1 {
            lines.push(frags[members[0]].1.clone());
            continue;
        }
        let x_spread = spread(members.iter().map(|&i| frags[i].0.x));
        let y_spread = spread(members.iter().map(|&i| frags[i].0.y));
        // A real run is a thin line — spread in one axis, a character thick in
        // the other. A cluster wide in both axes is a grid of cells (a table
        // column of "+28" values), not one word; leave those characters alone.
        let char_size = members
            .iter()
            .map(|&i| frags[i].0.height)
            .fold(0.0_f32, f32::max);
        if x_spread.min(y_spread) > char_size * 1.5 {
            for &i in &members {
                lines.push(frags[i].1.clone());
            }
            continue;
        }
        let horizontal = x_spread >= y_spread;
        let mut ordered = members;
        ordered.sort_by(|&a, &b| {
            let (ra, rb) = (frags[a].0, frags[b].0);
            let (ka, kb) = if horizontal { (ra.x, rb.x) } else { (ra.y, rb.y) };
            ka.partial_cmp(&kb).unwrap_or(std::cmp::Ordering::Equal)
        });
        let words: Vec<Span> = ordered
            .iter()
            .flat_map(|&i| frags[i].1.words.iter().cloned())
            .collect();
        if horizontal {
            lines.push(OcrLine {
                text: compose_line_text(&page.level_words(&words)),
                words,
            });
        } else {
            // A column reads straight down. Which way a rotated horizontal
            // label reads (top-down for a clockwise turn, bottom-up for a
            // counter-clockwise one) is ambiguous, so emit both orders and let
            // detection keep whichever forms a real name.
            let forward: String = words.iter().map(|word| word.text.as_str()).collect();
            let mut reversed_words = words.clone();
            reversed_words.reverse();
            let reversed: String = reversed_words.iter().map(|word| word.text.as_str()).collect();
            lines.push(OcrLine { text: forward, words });
            lines.push(OcrLine {
                text: reversed,
                words: reversed_words,
            });
        }
    }
    PageOcr {
        text_angle: page.text_angle,
        width: page.width,
        height: page.height,
        lines,
    }
}

/// Orders arbitrary word boxes into natural reading order: words are
/// clustered into rows by vertical overlap (tolerant of the per-glyph
/// jitter in OCR box tops), rows read top-to-bottom, words left-to-right
/// within a row, rows joined by a space.
///
/// This is the path for region extraction ("ここを検出"): letter-spaced text
/// reaches OCR as one *line per character* whose stored order follows the
/// jittered tops, so neither the stored order nor a naive (y, x) sort reads
/// correctly — 犬芝重工業株式会社 came out as 芝株重業式社犬工.
///
/// Words of a turned page are ordered as if its text were level.
pub fn reading_order_text(page: &PageOcr, words: &[Span]) -> String {
    let words = page.level_words(words);
    let mut sorted: Vec<&Span> = words.iter().collect();
    sorted.sort_by(|a, b| {
        (a.rect.y + a.rect.height / 2.0)
            .partial_cmp(&(b.rect.y + b.rect.height / 2.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut rows: Vec<(Rect, Vec<&Span>)> = Vec::new();
    for word in sorted {
        if let Some((band, members)) = rows.last_mut() {
            let shared = vertical_overlap(band, &word.rect);
            if shared / band.height.min(word.rect.height).max(1.0) > 0.5 {
                members.push(word);
                *band = band.union(&word.rect);
                continue;
            }
        }
        rows.push((word.rect, vec![word]));
    }

    rows.iter_mut().for_each(|(_, members)| {
        members.sort_by(|a, b| {
            a.rect
                .x
                .partial_cmp(&b.rect.x)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    });
    rows.iter()
        .map(|(_, members)| {
            members
                .iter()
                .map(|word| word.text.as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_single_char(line: &OcrLine) -> bool {
    line.text.chars().filter(|c| !c.is_whitespace()).count() == 1
}

fn find_root(parent: &mut [usize], index: usize) -> usize {
    let mut root = index;
    while parent[root] != root {
        root = parent[root];
    }
    let mut current = index;
    while parent[current] != root {
        let next = parent[current];
        parent[current] = root;
        current = next;
    }
    root
}

fn spread(values: impl Iterator<Item = f32>) -> f32 {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for value in values {
        min = min.min(value);
        max = max.max(value);
    }
    (max - min).max(0.0)
}

/// Whether two single-character boxes are neighbours in a run: on the same row
/// and horizontally close, or in the same column and vertically close. The
/// gap allowance is a couple of glyph sizes — enough for wide letter-spacing,
/// but not a jump to the next label.
fn collinear_neighbours(a: &Rect, b: &Rect) -> bool {
    let row = vertical_overlap(a, b) / a.height.min(b.height).max(1.0) > 0.5;
    let h_gap = (b.x - (a.x + a.width)).max(a.x - (b.x + b.width));
    if row && h_gap < a.height.max(b.height) * 2.0 {
        return true;
    }
    let column = horizontal_overlap(a, b) / a.width.min(b.width).max(1.0) > 0.5;
    let v_gap = (b.y - (a.y + a.height)).max(a.y - (b.y + b.height));
    column && v_gap < a.width.max(b.width) * 2.0
}

fn horizontal_overlap(a: &Rect, b: &Rect) -> f32 {
    let left = a.x.max(b.x);
    let right = (a.x + a.width).min(b.x + b.width);
    (right - left).max(0.0)
}

fn line_bounds(words: &[Span]) -> Option<Rect> {
    let mut words = words.iter();
    let first = words.next()?.rect;
    Some(words.fold(first, |bounds, word| bounds.union(&word.rect)))
}

fn vertical_overlap(a: &Rect, b: &Rect) -> f32 {
    let top = a.y.max(b.y);
    let bottom = (a.y + a.height).min(b.y + b.height);
    (bottom - top).max(0.0)
}

/// OCR result for a single page image, in that image's pixel coordinates.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PageOcr {
    /// Page image width in pixels.
    pub width: u32,
    /// Page image height in pixels.
    pub height: u32,
    /// The number of degrees clockwise by which the page's text is turned in
    /// the picture, as reported by the engine. Zero when the text is level or
    /// no angle was reported. Word boxes are positions in the picture, with the
    /// turn included in them.
    #[serde(default, skip_serializing_if = "is_level")]
    pub text_angle: f32,
    /// Recognized lines in reading order.
    pub lines: Vec<OcrLine>,
}

fn is_level(angle: &f32) -> bool {
    *angle == 0.0
}

impl PageOcr {
    /// Reconstructs the page's plain text, one recognized line per text line.
    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Returns where `rect` would lie if the page's text were level. This is
    /// only for comparing boxes with each other, not a position in the picture.
    pub fn level(&self, rect: Rect) -> Rect {
        rect.unturned(self.text_angle, (self.width as f32 / 2.0, self.height as f32 / 2.0))
    }

    /// Returns the words with their boxes as [`PageOcr::level`] gives them.
    pub fn level_words(&self, words: &[Span]) -> Vec<Span> {
        words
            .iter()
            .map(|word| Span { text: word.text.clone(), rect: self.level(word.rect) })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str) -> Span {
        Span {
            text: text.to_string(),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            },
        }
    }

    #[test]
    fn reconstructs_text_line_by_line() {
        let page = PageOcr {
            text_angle: 0.0,
            width: 100,
            height: 100,
            lines: vec![
                OcrLine {
                    text: "first line".to_string(),
                    words: vec![span("first"), span("line")],
                },
                OcrLine {
                    text: "第二行".to_string(),
                    words: vec![span("第"), span("二"), span("行")],
                },
            ],
        };

        assert_eq!(page.text(), "first line\n第二行");
    }

    #[test]
    fn empty_page_yields_empty_text() {
        assert_eq!(PageOcr::default().text(), "");
    }

    fn word_at(text: &str, x: f32, width: f32) -> Span {
        Span {
            text: text.to_string(),
            rect: Rect {
                x,
                y: 0.0,
                width,
                height: 20.0,
            },
        }
    }

    #[test]
    fn tightly_packed_cjk_characters_join_without_spaces() {
        let words = [
            word_at("株", 0.0, 20.0),
            word_at("式", 22.0, 20.0),
            word_at("会", 44.0, 20.0),
            word_at("社", 66.0, 20.0),
        ];

        assert_eq!(compose_line_text(&words), "株式会社");
    }

    #[test]
    fn a_wide_gap_becomes_a_space() {
        let words = [
            word_at("アルファ", 0.0, 80.0),
            word_at("御中", 95.0, 40.0),
        ];

        assert_eq!(compose_line_text(&words), "アルファ 御中");
    }

    fn char_line(text: &str, x: f32, y: f32) -> OcrLine {
        OcrLine {
            text: text.to_string(),
            words: vec![Span {
                text: text.to_string(),
                rect: Rect {
                    x,
                    y,
                    width: 20.0,
                    height: 20.0,
                },
            }],
        }
    }

    #[test]
    fn merged_runs_come_out_in_the_same_order_every_time() {
        // Line-joining matching reads lines in order, so the order of runs
        // must not change from one call to the next.
        let page = PageOcr {
            text_angle: 0.0,
            width: 1000,
            height: 1000,
            lines: (0..6)
                .flat_map(|row| {
                    let y = 10.0 + row as f32 * 60.0;
                    vec![char_line("犬", 10.0, y), char_line("芝", 32.0, y)]
                })
                .collect(),
        };

        let first: Vec<f32> = merge_row_fragments(&page)
            .lines
            .iter()
            .map(|line| line.words[0].rect.y)
            .collect();
        for _ in 0..50 {
            let again: Vec<f32> = merge_row_fragments(&page)
                .lines
                .iter()
                .map(|line| line.words[0].rect.y)
                .collect();
            assert_eq!(again, first);
        }
    }

    #[test]
    fn merges_letter_spaced_fragments_on_one_row() {
        // Each character came back as its own line, all on the same row.
        let page = PageOcr {
            text_angle: 0.0,
            width: 400,
            height: 100,
            lines: vec![
                char_line("犬", 0.0, 10.0),
                char_line("芝", 40.0, 10.0),
                char_line("工", 80.0, 10.0),
                char_line("業", 120.0, 10.0),
            ],
        };

        let merged = merge_row_fragments(&page);

        assert_eq!(merged.lines.len(), 1);
        assert_eq!(merged.lines[0].text.replace(' ', ""), "犬芝工業");
    }

    #[test]
    fn keeps_stacked_box_lines_separate() {
        // A centered two-line box: different rows must not merge.
        let page = PageOcr {
            text_angle: 0.0,
            width: 400,
            height: 200,
            lines: vec![
                char_line("操舵指令", 60.0, 10.0),
                char_line("受信部", 75.0, 40.0),
            ],
        };

        let merged = merge_row_fragments(&page);

        assert_eq!(merged.lines.len(), 2);
    }

    fn jittered(text: &str, x: f32, y: f32) -> Span {
        Span {
            text: text.to_string(),
            rect: Rect {
                x,
                y,
                width: 20.0,
                height: 20.0,
            },
        }
    }

    #[test]
    fn reading_order_survives_jittered_tops_in_scrambled_input() {
        // Regression: letter-spaced 犬芝重工業株式会社 arrived as one line per
        // character, ordered by jittered glyph tops, and read back as
        // 芝株重業式社犬工. Whatever the input order and top jitter, one
        // visual row must read left to right.
        let chars = ["犬", "芝", "重", "工", "業", "株", "式", "会", "社"];
        let mut words: Vec<Span> = chars
            .iter()
            .enumerate()
            .map(|(index, character)| {
                // Alternate the top a few pixels to defeat naive (y, x) sorts.
                let wobble = if index % 2 == 0 { 0.0 } else { 3.0 };
                jittered(character, index as f32 * 30.0, 100.0 + wobble)
            })
            .collect();
        words.reverse();
        words.swap(0, 4);

        assert_eq!(reading_order_text(&turned_page(0.0, Vec::new()), &words), "犬芝重工業株式会社");
    }

    #[test]
    fn reading_order_keeps_rows_apart_and_in_order() {
        let words = [
            jittered("部", 30.0, 200.0),
            jittered("モ", 0.0, 100.0),
            jittered("ル", 60.0, 103.0),
            jittered("ジ", 20.0, 102.0),
            jittered("ュ", 40.0, 99.0),
            jittered("ー", 50.0, 101.0),
        ];

        assert_eq!(reading_order_text(&turned_page(0.0, Vec::new()), &words), "モジュール 部");
    }

    #[test]
    fn merges_vertically_stacked_single_characters_both_directions() {
        // A horizontal label rotated 90°: one character per line, stacked down
        // a column. Reassemble it both top-to-bottom and bottom-to-top, since
        // the rotation direction (and so the reading order) is unknown.
        let page = PageOcr {
            text_angle: 0.0,
            width: 200,
            height: 400,
            lines: vec![
                char_line("犬", 10.0, 0.0),
                char_line("芝", 10.0, 40.0),
                char_line("工", 10.0, 80.0),
                char_line("業", 10.0, 120.0),
            ],
        };

        let merged = merge_row_fragments(&page);

        let texts: Vec<String> = merged
            .lines
            .iter()
            .map(|line| line.text.replace([' ', '　'], ""))
            .collect();
        assert!(texts.contains(&"犬芝工業".to_string()), "{texts:?}");
        assert!(texts.contains(&"業工芝犬".to_string()), "{texts:?}");
    }

    #[test]
    fn keeps_a_grid_of_single_characters_separate() {
        // A table column of "+28" cells: single characters aligned in both a
        // row and a column form a grid, not one word. They must stay apart so
        // "+28+28…" is never fabricated into a phone number.
        let mut lines = Vec::new();
        for row in 0..4 {
            let y = row as f32 * 40.0;
            for (col, ch) in ["+", "2", "8"].iter().enumerate() {
                lines.push(char_line(ch, col as f32 * 25.0, y));
            }
        }
        let page = PageOcr {
            text_angle: 0.0,
            width: 200,
            height: 200,
            lines,
        };

        let merged = merge_row_fragments(&page);

        assert_eq!(merged.lines.len(), 12);
    }

    #[test]
    fn keeps_adjacent_multi_character_cells_separate() {
        // Two table cells on the same row, close together (separated only by a
        // ruling line): multi-character text must never merge into one word.
        let page = PageOcr {
            text_angle: 0.0,
            width: 400,
            height: 100,
            lines: vec![
                OcrLine {
                    text: "数量".to_string(),
                    words: vec![Span {
                        text: "数量".to_string(),
                        rect: Rect { x: 0.0, y: 10.0, width: 40.0, height: 20.0 },
                    }],
                },
                OcrLine {
                    text: "単価".to_string(),
                    words: vec![Span {
                        text: "単価".to_string(),
                        rect: Rect { x: 55.0, y: 10.0, width: 40.0, height: 20.0 },
                    }],
                },
            ],
        };

        let merged = merge_row_fragments(&page);

        assert_eq!(merged.lines.len(), 2);
    }

    #[test]
    fn keeps_distant_columns_on_the_same_row_separate() {
        // Same row but far apart (two labels / columns): must not merge.
        let page = PageOcr {
            text_angle: 0.0,
            width: 800,
            height: 100,
            lines: vec![
                char_line("操舵指令", 0.0, 10.0),
                char_line("赤外線画像", 400.0, 10.0),
            ],
        };

        let merged = merge_row_fragments(&page);

        assert_eq!(merged.lines.len(), 2);
    }

    fn merged_texts(lines: Vec<OcrLine>) -> Vec<String> {
        let page = PageOcr {
            text_angle: 0.0,
            width: 400,
            height: 400,
            lines,
        };
        let mut texts: Vec<String> = merge_row_fragments(&page)
            .lines
            .iter()
            .map(|line| line.text.replace(' ', ""))
            .collect();
        texts.sort();
        texts
    }

    #[test]
    fn close_single_characters_on_a_row_merge_whatever_their_input_order() {
        // A gap of 1.5 glyphs is wide letter-spacing, still one word.
        assert_eq!(
            merged_texts(vec![char_line("犬", 0.0, 0.0), char_line("芝", 50.0, 0.0)]),
            ["犬芝"]
        );
        assert_eq!(
            merged_texts(vec![char_line("芝", 45.0, 0.0), char_line("犬", 0.0, 0.0)]),
            ["犬芝"]
        );
    }

    #[test]
    fn close_single_characters_in_a_column_merge_whatever_their_input_order() {
        for lines in [
            vec![char_line("犬", 0.0, 0.0), char_line("芝", 0.0, 50.0)],
            vec![char_line("芝", 0.0, 45.0), char_line("犬", 0.0, 0.0)],
        ] {
            let texts = merged_texts(lines);
            assert!(texts.contains(&"犬芝".to_string()), "{texts:?}");
            assert!(texts.contains(&"芝犬".to_string()), "{texts:?}");
        }
    }

    #[test]
    fn distant_single_characters_on_a_row_stay_apart() {
        for lines in [
            vec![char_line("犬", 0.0, 0.0), char_line("芝", 200.0, 0.0)],
            vec![char_line("芝", 200.0, 0.0), char_line("犬", 0.0, 0.0)],
        ] {
            assert_eq!(merged_texts(lines), ["犬", "芝"]);
        }
    }

    #[test]
    fn distant_single_characters_in_a_column_stay_apart() {
        for lines in [
            vec![char_line("犬", 0.0, 0.0), char_line("芝", 0.0, 200.0)],
            vec![char_line("芝", 0.0, 200.0), char_line("犬", 0.0, 0.0)],
        ] {
            assert_eq!(merged_texts(lines), ["犬", "芝"]);
        }
    }

    #[test]
    fn diagonal_single_characters_barely_overlapping_stay_apart() {
        // Neighbouring characters of different rows and columns, touching by
        // a sliver of 2 px in both axes: neither a row nor a column.
        assert_eq!(
            merged_texts(vec![char_line("犬", 0.0, 0.0), char_line("芝", 18.0, 18.0)]),
            ["犬", "芝"]
        );
    }

    #[test]
    fn a_slightly_skewed_row_of_single_characters_still_merges() {
        // A scan tilted so each character sits 6 px lower than the one before:
        // the run drifts 24 px down over 5 characters, but is still one line.
        let lines = ["犬", "芝", "重", "工", "業"]
            .iter()
            .enumerate()
            .map(|(index, ch)| char_line(ch, index as f32 * 30.0, index as f32 * 6.0))
            .collect();

        assert_eq!(merged_texts(lines), ["犬芝重工業"]);
    }

    #[test]
    fn a_skewed_row_away_from_the_page_origin_still_merges() {
        let lines = ["犬", "芝", "重", "工", "業"]
            .iter()
            .enumerate()
            .map(|(index, ch)| {
                char_line(ch, 100.0 + index as f32 * 30.0, 100.0 + index as f32 * 6.0)
            })
            .collect();

        assert_eq!(merged_texts(lines), ["犬芝重工業"]);
    }

    fn turned_page(degrees: f32, lines: Vec<OcrLine>) -> PageOcr {
        let mut page = PageOcr { text_angle: degrees, width: 1000, height: 1000, lines };
        for word in page.lines.iter_mut().flat_map(|line| &mut line.words) {
            word.rect = word.rect.turned(degrees, (500.0, 500.0));
        }
        page
    }

    fn name_letters(step: (f32, f32)) -> Vec<OcrLine> {
        ["犬", "芝", "工", "業", "株", "式", "会", "社"]
            .iter()
            .enumerate()
            .map(|(index, ch)| {
                char_line(ch, 300.0 + index as f32 * step.0, 300.0 + index as f32 * step.1)
            })
            .collect()
    }

    #[test]
    fn letters_of_a_turned_page_merge_as_on_the_level_page() {
        let grid = (0..12)
            .map(|index| char_line("8", 300.0 + (index % 3) as f32 * 25.0, 300.0 + (index / 3) as f32 * 40.0))
            .collect();
        for letters in [name_letters((58.0, 0.0)), name_letters((27.0, 0.0)), name_letters((0.0, 58.0)), name_letters((30.0, 6.0)), grid] {
            let texts = |degrees: f32| -> Vec<String> {
                let merged = merge_row_fragments(&turned_page(degrees, letters.clone()));
                merged.lines.into_iter().map(|line| line.text).collect()
            };

            for degrees in [-30.0, -3.2, 14.0] {
                assert_eq!(texts(degrees), texts(0.0), "{degrees} degrees");
            }
        }
    }

    #[test]
    fn merging_keeps_the_page_turned_and_its_boxes_in_the_picture() {
        let page = turned_page(10.0, name_letters((30.0, 0.0)));

        let merged = merge_row_fragments(&page);

        assert_eq!(merged.text_angle, 10.0);
        assert_eq!(merged.lines[0].words[0].rect, page.lines[0].words[0].rect);
    }

    #[test]
    fn reading_order_keeps_the_rows_of_a_turned_page_apart() {
        let row = |text: &str, y: f32| -> Vec<OcrLine> {
            let letter = |(index, ch): (usize, char)| char_line(&ch.to_string(), 300.0 + index as f32 * 20.0, y);
            text.chars().enumerate().map(letter).collect()
        };
        let page = turned_page(10.0, [row("いろはにほへとちりぬ", 300.0), row("るをわかよたれそつね", 330.0)].concat());
        let words: Vec<Span> = page.lines.iter().flat_map(|line| line.words.clone()).collect();

        let text = reading_order_text(&page, &words);

        assert_eq!(text, "いろはにほへとちりぬ るをわかよたれそつね");
    }

    #[test]
    fn a_grid_away_from_the_page_origin_stays_separate() {
        let mut lines = Vec::new();
        for row in 0..4 {
            for (col, ch) in ["+", "2", "8"].iter().enumerate() {
                lines.push(char_line(ch, 100.0 + col as f32 * 25.0, 100.0 + row as f32 * 40.0));
            }
        }
        let page = PageOcr {
            text_angle: 0.0,
            width: 400,
            height: 400,
            lines,
        };

        assert_eq!(merge_row_fragments(&page).lines.len(), 12);
    }

    #[test]
    fn reading_order_keeps_barely_overlapping_rows_apart() {
        // Two rows whose boxes touch by 2 px of their 20 px height.
        let words = [jittered("下", 0.0, 118.0), jittered("上", 30.0, 100.0)];

        assert_eq!(reading_order_text(&turned_page(0.0, Vec::new()), &words), "上 下");
    }

    #[test]
    fn reading_order_groups_rows_by_box_centre_not_top() {
        // A tall glyph and a small one sharing a row's centre line, with a
        // small row just above and just below.
        let word = |text: &str, x: f32, y: f32, height: f32| Span {
            text: text.to_string(),
            rect: Rect {
                x,
                y,
                width: 20.0,
                height,
            },
        };
        let words = [
            word("大", 0.0, 100.0, 60.0),
            word("小", 30.0, 125.0, 10.0),
            word("上", 0.0, 85.0, 10.0),
            word("下", 0.0, 170.0, 10.0),
        ];

        assert_eq!(reading_order_text(&turned_page(0.0, Vec::new()), &words), "上 大小 下");
    }
}
