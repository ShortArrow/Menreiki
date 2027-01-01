//! Windows OCR can return the wrong size of a kana (ア for ァ, ッ for ツ), but the
//! box it returns keeps the printed size. This module compares the size and top
//! of each letter's box with those of up to three letters on each side in the
//! same engine line.

use menreiki_core::Span;

/// The value is the longer side of the letter's box minus how far its top lies
/// below the highest top among the nearby letters, as a share of the largest
/// nearby box. Each entry lists the small letter, the large letter, and the
/// dividing value. The values are set from generated pages in six fonts.
const DIVIDING_VALUES: [(char, char, f32); 19] = [
    ('ァ', 'ア', 0.645),
    ('ィ', 'イ', 0.742),
    ('ゥ', 'ウ', 0.748),
    ('ェ', 'エ', 0.636),
    ('ォ', 'オ', 0.768),
    ('ッ', 'ツ', 0.595),
    ('ャ', 'ヤ', 0.754),
    ('ュ', 'ユ', 0.666),
    ('ョ', 'ヨ', 0.503),
    ('ヮ', 'ワ', 0.601),
    ('ぁ', 'あ', 0.796),
    ('ぃ', 'い', 0.611),
    ('ぅ', 'う', 0.777),
    ('ぇ', 'え', 0.736),
    ('ぉ', 'お', 0.738),
    ('っ', 'つ', 0.604),
    ('ゃ', 'や', 0.812),
    ('ゅ', 'ゆ', 0.764),
    ('ょ', 'よ', 0.738),
];

/// A value closer than this margin to the dividing value keeps the engine's
/// reading.
const MARGIN: f32 = 0.05;

const FEWEST_LETTERS: usize = 3;
const NEARBY: usize = 3;

struct Letter {
    index: usize,
    middle: (f32, f32),
    top: f32,
    size: f32,
}

/// Corrects kana size in one line's words by changing only the text of one-
/// letter words. The reading changes when the value is clearly past the
/// dividing value. A kana becomes small only when the value from each side
/// alone is also below it, so that larger print on one side does not decide
/// alone. At a line end there is only one side. Lines with fewer than three
/// one-letter words that are letters or digits (ー not counted), vertical text,
/// and ヵ, ヶ and ゎ remain as read.
pub(crate) fn restore_kana_size(words: &mut [Span]) {
    let letters: Vec<Letter> = words
        .iter()
        .enumerate()
        .filter(|(_, word)| single_letter(&word.text).is_some_and(shows_print_size))
        .map(|(index, Span { rect, .. })| Letter {
            index,
            middle: (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0),
            top: rect.y,
            size: rect.width.max(rect.height),
        })
        .collect();
    if letters.len() < FEWEST_LETTERS || runs_downwards(&letters) {
        return;
    }
    for (position, letter) in letters.iter().enumerate() {
        let text = &mut words[letter.index].text;
        let Some((small, large, dividing)) = single_letter(text).and_then(both_sizes) else {
            continue;
        };
        let first = position.saturating_sub(NEARBY);
        let last = (position + NEARBY).min(letters.len() - 1);
        let value = value_among(letter, &letters[first..=last]);
        let sides: Vec<f32> = [&letters[first..=position], &letters[position..=last]]
            .into_iter()
            .filter(|side| side.len() > 1)
            .map(|side| value_among(letter, side))
            .collect();
        if value < dividing - MARGIN && sides.iter().all(|side| *side < dividing) {
            *text = small.to_string();
        } else if value > dividing + MARGIN {
            *text = large.to_string();
        }
    }
}

fn value_among(letter: &Letter, nearby: &[Letter]) -> f32 {
    let highest = nearby.iter().map(|l| l.top).fold(f32::INFINITY, f32::min);
    let largest = nearby.iter().map(|l| l.size).fold(0.0, f32::max);
    (letter.size - (letter.top - highest)) / largest
}

/// Marks and ー are not compared with, because a ruled line can return as a mark
/// or as a tall, narrow ー.
fn shows_print_size(letter: char) -> bool {
    letter.is_alphanumeric() && letter != 'ー'
}

fn single_letter(text: &str) -> Option<char> {
    let mut chars = text.chars();
    chars.next().filter(|_| chars.next().is_none())
}

fn both_sizes(letter: char) -> Option<(char, char, f32)> {
    DIVIDING_VALUES
        .into_iter()
        .find(|(small, large, _)| letter == *small || letter == *large)
}

fn runs_downwards(letters: &[Letter]) -> bool {
    let spread = |at: fn(&Letter) -> f32| {
        let highest = letters.iter().map(at).fold(f32::NEG_INFINITY, f32::max);
        highest - letters.iter().map(at).fold(f32::INFINITY, f32::min)
    };
    spread(|l| l.middle.1) >= spread(|l| l.middle.0)
}

#[cfg(test)]
mod tests {
    use menreiki_core::{Rect, Span};

    use super::restore_kana_size;

    type Boxed = (&'static str, f32, f32, f32, f32);

    const HEAD: [Boxed; 4] = [
        ("納", 308.0, 202.0, 34.0, 34.0),
        ("入", 348.0, 204.0, 33.0, 32.0),
        ("元", 387.0, 204.0, 33.0, 31.0),
        ("は", 428.0, 203.0, 32.0, 32.0),
    ];

    fn spans(boxes: &[Boxed]) -> Vec<Span> {
        boxes
            .iter()
            .map(|&(text, x, y, width, height)| Span {
                text: text.to_string(),
                rect: Rect { x, y, width, height },
            })
            .collect()
    }

    fn read(boxes: &[Boxed]) -> String {
        let mut words = spans(boxes);
        restore_kana_size(&mut words);
        words.iter().map(|word| word.text.as_str()).collect()
    }

    fn after_head(tail: &[Boxed]) -> String {
        read(&[&HEAD[..], tail].concat())
    }

    // The boxes of the next four tests are what Windows OCR returned for printed
    // lines (MS Gothic, 9 pt at 300 dpi), moved to the height of the first line.

    #[test]
    fn a_small_letter_read_as_large_becomes_small() {
        // Printed: 納入元はアルファです
        let read = after_head(&[
            ("ア", 466.0, 206.0, 31.0, 29.0),
            ("ル", 504.0, 206.0, 34.0, 28.0),
            ("フ", 547.0, 207.0, 27.0, 27.0),
            ("ア", 586.0, 212.0, 26.0, 24.0),
            ("で", 623.0, 206.0, 31.0, 28.0),
            ("す", 661.0, 202.0, 33.0, 34.0),
        ]);
        assert_eq!(read, "納入元はアルファです");
    }

    #[test]
    fn a_large_letter_read_as_small_becomes_large() {
        // Printed: 納入元はミツワです
        let read = after_head(&[
            ("ミ", 471.0, 205.0, 22.0, 29.0),
            ("ッ", 507.0, 206.0, 29.0, 29.0),
            ("ワ", 546.0, 206.0, 27.0, 28.0),
            ("で", 584.0, 206.0, 31.0, 28.0),
            ("す", 622.0, 202.0, 33.0, 34.0),
        ]);
        assert_eq!(read, "納入元はミツワです");
    }

    #[test]
    fn hiragana_is_restored_too() {
        // Printed: 納入元はきょうわです
        let read = after_head(&[
            ("き", 468.0, 202.0, 29.0, 33.0),
            ("よ", 510.0, 209.0, 23.0, 27.0),
            ("う", 549.0, 202.0, 22.0, 34.0),
            ("わ", 582.0, 202.0, 34.0, 35.0),
            ("で", 623.0, 206.0, 31.0, 28.0),
            ("す", 661.0, 202.0, 33.0, 34.0),
        ]);
        assert_eq!(read, "納入元はきょうわです");
    }

    #[test]
    fn a_right_reading_and_every_position_stay() {
        // Printed: 納入元はフィリアです
        let mut words = spans(
            &[
                &HEAD[..],
                &[
                    ("フ", 469.0, 207.0, 27.0, 27.0),
                    ("ィ", 509.0, 210.0, 22.0, 26.0),
                    ("リ", 550.0, 204.0, 20.0, 32.0),
                    ("ア", 584.0, 206.0, 30.0, 29.0),
                ],
            ]
            .concat(),
        );
        let before = words.clone();
        restore_kana_size(&mut words);
        assert_eq!(words, before);
    }

    #[test]
    fn a_tilted_line_is_read_like_a_level_one() {
        // Printed, tilted by one degree: 納入元はオオツカです
        let read = read(&[
            ("納", 281.0, 1802.0, 39.0, 40.0),
            ("入", 327.0, 1805.0, 38.0, 37.0),
            ("元", 372.0, 1807.0, 39.0, 35.0),
            ("は", 420.0, 1806.0, 36.0, 36.0),
            ("オ", 463.0, 1806.0, 38.0, 38.0),
            ("オ", 508.0, 1807.0, 38.0, 38.0),
            ("ッ", 557.0, 1812.0, 34.0, 33.0),
            ("カ", 601.0, 1809.0, 31.0, 36.0),
            ("で", 646.0, 1813.0, 36.0, 33.0),
            ("す", 690.0, 1809.0, 38.0, 40.0),
        ]);
        assert_eq!(read, "納入元はオオツカです");
    }

    #[test]
    fn a_box_near_the_dividing_value_keeps_the_engine_reading() {
        // Between the small ァ (26 x 24, top 212) and the large ア (31 x 29, top 206).
        for engine in ["ア", "ァ"] {
            let read = after_head(&[(engine, 586.0, 210.0, 28.0, 26.0)]);
            assert_eq!(read, format!("納入元は{engine}"));
        }
    }

    #[test]
    fn a_line_without_enough_letters_to_compare_stays() {
        assert_eq!(read(&[("ァ", 0.0, 0.0, 30.0, 30.0)]), "ァ");
        assert_eq!(
            read(&[("ァ", 0.0, 0.0, 30.0, 30.0), ("ン", 40.0, 0.0, 30.0, 30.0)]),
            "ァン"
        );
        assert_eq!(read(&[]), "");
    }

    #[test]
    fn vertical_text_stays() {
        let read = read(&[
            ("ア", 100.0, 0.0, 34.0, 34.0),
            ("ル", 100.0, 40.0, 34.0, 34.0),
            ("フ", 100.0, 80.0, 34.0, 34.0),
            ("ア", 108.0, 120.0, 24.0, 24.0),
        ]);
        assert_eq!(read, "アルフア");
    }

    #[test]
    fn a_word_of_several_letters_does_not_count_as_a_large_letter() {
        // The wide boxes on both sides would make the right ア look small.
        let read = after_head(&[
            ("Alpha", 466.0, 204.0, 100.0, 34.0),
            ("ア", 576.0, 206.0, 31.0, 29.0),
            ("Company", 620.0, 204.0, 140.0, 34.0),
        ]);
        assert_eq!(read, "納入元はAlphaアCompany");
    }

    #[test]
    fn a_small_letter_at_the_end_of_the_letters_becomes_small() {
        // Printed: 納入元はアルファ, then a Latin word returned in one box.
        let read = after_head(&[
            ("ア", 466.0, 206.0, 31.0, 29.0),
            ("ル", 504.0, 206.0, 34.0, 28.0),
            ("フ", 547.0, 207.0, 27.0, 27.0),
            ("ア", 586.0, 212.0, 26.0, 24.0),
            ("Company", 640.0, 204.0, 140.0, 34.0),
        ]);
        assert_eq!(read, "納入元はアルファCompany");
    }

    /// The end of a long line that was drawn tilted by half a degree.
    #[test]
    fn right_letters_of_a_slightly_tilted_long_line_stay() {
        // Printed: しゅうへいさんがつくえの配置を
        let read = read(&[
            ("し", 1051.0, 505.0, 28.0, 36.0),
            ("ゅ", 1090.0, 510.0, 30.0, 33.0),
            ("う", 1137.0, 504.0, 26.0, 39.0),
            ("へ", 1175.0, 514.0, 39.0, 21.0),
            ("い", 1222.0, 509.0, 36.0, 32.0),
            ("さ", 1268.0, 505.0, 29.0, 39.0),
            ("ん", 1307.0, 507.0, 38.0, 35.0),
            ("が", 1351.0, 505.0, 40.0, 38.0),
            ("つ", 1396.0, 513.0, 36.0, 28.0),
            ("く", 1447.0, 507.0, 20.0, 37.0),
            ("え", 1485.0, 508.0, 34.0, 37.0),
            ("の", 1528.0, 511.0, 36.0, 33.0),
            ("配", 1570.0, 510.0, 40.0, 36.0),
            ("置", 1614.0, 509.0, 40.0, 38.0),
            ("を", 1663.0, 508.0, 33.0, 40.0),
        ]);
        assert_eq!(read, "しゅうへいさんがつくえの配置を");
    }

    #[test]
    fn larger_print_in_the_same_line_does_not_make_letters_small() {
        // Printed: アツギ営業所 followed by のオオイ課長とイヨヤさん at 1.4 times the size.
        let read = read(&[
            ("ア", 204.0, 269.0, 36.0, 34.0),
            ("ッ", 250.0, 269.0, 34.0, 33.0),
            ("ギ", 291.0, 263.0, 40.0, 40.0),
            ("営", 335.0, 264.0, 38.0, 40.0),
            ("業", 380.0, 264.0, 37.0, 40.0),
            ("所", 423.0, 265.0, 39.0, 39.0),
            ("の", 469.0, 256.0, 51.0, 46.0),
            ("オ", 529.0, 251.0, 54.0, 54.0),
            ("オ", 591.0, 251.0, 53.0, 54.0),
            ("イ", 655.0, 252.0, 44.0, 52.0),
            ("課", 714.0, 251.0, 55.0, 55.0),
            ("長", 776.0, 251.0, 55.0, 56.0),
            ("と", 845.0, 251.0, 39.0, 52.0),
            ("イ", 901.0, 252.0, 44.0, 52.0),
            ("ヨ", 969.0, 257.0, 37.0, 44.0),
            ("ヤ", 1023.0, 252.0, 54.0, 51.0),
            ("さ", 1091.0, 250.0, 41.0, 55.0),
            ("ん", 1146.0, 252.0, 53.0, 50.0),
        ]);
        assert_eq!(read, "アツギ営業所のオオイ課長とイヨヤさん");
    }

    /// Large letters printed beside larger ones look small from one side only.
    #[test]
    fn a_letter_where_the_print_size_changes_keeps_its_reading() {
        let read = read(&[
            ("所", 0.0, 0.0, 55.0, 55.0),
            ("長", 60.0, 0.0, 55.0, 55.0),
            ("室", 120.0, 0.0, 55.0, 55.0),
            ("ア", 180.0, 21.0, 32.0, 31.0),
            ("キ", 220.0, 16.0, 36.0, 36.0),
            ("タ", 262.0, 16.0, 35.0, 36.0),
            ("元", 304.0, 15.0, 37.0, 37.0),
        ]);
        assert_eq!(read, "所長室アキタ元");
    }

    #[test]
    fn every_listed_pair_is_one_letter_in_two_sizes() {
        for (small, large, dividing) in super::DIVIDING_VALUES {
            assert_eq!(small as u32 + 1, large as u32, "{small} {large}");
            assert!((0.3..0.9).contains(&dividing), "{small} {dividing}");
        }
    }

    /// Every pair, between full-size letters of 100 pixels standing on one line.
    #[test]
    fn a_value_clearly_past_the_dividing_value_decides_and_a_close_one_does_not() {
        for (small, large, dividing) in super::DIVIDING_VALUES {
            let read_at = |engine: char, value: f32| {
                let size = 50.0 + 50.0 * value;
                let mut words = spans(&[
                    ("国", 0.0, 0.0, 100.0, 100.0),
                    ("国", 110.0, 0.0, 100.0, 100.0),
                    ("?", 220.0, 100.0 - size, size, size),
                    ("国", 330.0, 0.0, 100.0, 100.0),
                    ("国", 440.0, 0.0, 100.0, 100.0),
                ]);
                words[2].text = engine.to_string();
                restore_kana_size(&mut words);
                words[2].text.clone()
            };
            for engine in [small, large] {
                assert_eq!(read_at(engine, dividing - 0.06), small.to_string());
                assert_eq!(read_at(engine, dividing + 0.06), large.to_string());
                assert_eq!(read_at(engine, dividing - 0.04), engine.to_string());
                assert_eq!(read_at(engine, dividing + 0.04), engine.to_string());
            }
        }
    }

    #[test]
    fn a_ruled_line_is_not_compared_with() {
        // Printed: ｜ユアサ｜, as Windows OCR returned it.
        for bar in ["ー", "｜"] {
            let read = read(&[
                (bar, 615.0, 982.0, 5.0, 44.0),
                ("ユ", 643.0, 993.0, 38.0, 25.0),
                ("ア", 688.0, 989.0, 36.0, 34.0),
                ("サ", 730.0, 986.0, 40.0, 37.0),
                (bar, 791.0, 982.0, 5.0, 44.0),
            ]);
            assert_eq!(read, format!("{bar}ユアサ{bar}"));
        }
    }

    /// The letter on the left disagrees with the one on the right.
    #[test]
    fn one_letter_on_a_side_is_enough_to_object() {
        let read = read(&[
            ("室", 120.0, 0.0, 55.0, 55.0),
            ("ア", 180.0, 21.0, 32.0, 31.0),
            ("キ", 220.0, 16.0, 36.0, 36.0),
        ]);
        assert_eq!(read, "室アキ");
    }
}
