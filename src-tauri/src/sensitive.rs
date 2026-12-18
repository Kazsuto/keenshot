// Finding what should not leave the PC in clear text: e-mails, card numbers, API keys and tokens, IBANs, IP
// addresses and phone numbers, in the lines the OCR read or in plain text. Shapes and checksums only: no model, no
// network.
use std::net::{Ipv4Addr, Ipv6Addr};
use std::ops::Range;
use std::sync::LazyLock;

use image::{Rgba, RgbaImage};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::ocr::Line;

/// A kind of sensitive value, by its name in `settings.json`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Email,
    Card,
    /// API keys and tokens.
    Key,
    Iban,
    Ip,
    Phone,
}

impl Kind {
    pub const ALL: [Kind; 6] = [
        Kind::Email,
        Kind::Card,
        Kind::Key,
        Kind::Iban,
        Kind::Ip,
        Kind::Phone,
    ];
}

/// What a match must pass, given the text it was found in: the range to hide, or `None`.
type Check = fn(&str, Range<usize>) -> Option<Range<usize>>;

fn any(_: &str, range: Range<usize>) -> Option<Range<usize>> {
    Some(range)
}

/// A match with both a letter and a digit: a key, not a word.
fn mixed(text: &str, range: Range<usize>) -> Option<Range<usize>> {
    let run = &text[range.clone()];
    (run.contains(|c: char| c.is_ascii_digit()) && run.contains(|c: char| c.is_ascii_alphabetic()))
        .then_some(range)
}

/// The shape of each kind, with its check.
static SHAPES: LazyLock<Vec<(Kind, Regex, Check)>> = LazyLock::new(|| {
    let shape = |kind, pattern, check: Check| {
        let regex = Regex::new(pattern).unwrap_or_else(|e| panic!("{pattern}: {e}"));
        (kind, regex, check)
    };
    vec![
        shape(
            Kind::Email,
            r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}",
            any,
        ),
        shape(
            Kind::Card,
            r"\b[0-9](?:[ -]?[0-9]){12,18}\b",
            |text, range| cut(text, range, luhn),
        ),
        shape(
            Kind::Iban,
            r"\b[A-Z]{2}[0-9]{2}(?: ?[A-Z0-9]){11,30}\b",
            |text, range| cut(text, range, valid_iban),
        ),
        shape(Kind::Ip, r"\b[0-9]{1,3}(?:\.[0-9]{1,3}){3}\b", ipv4),
        // No length limit: a label's hexadecimal letters may come before the 39 characters of an address.
        shape(Kind::Ip, r"[0-9A-Fa-f:]{3,}", ipv6),
        // International, then French: 10 digits by pairs.
        shape(Kind::Phone, r"\+[0-9](?:[ .-]?[0-9]){8,14}\b", any),
        shape(Kind::Phone, r"\b0[1-9](?:[ .-]?[0-9]{2}){4}\b", any),
        // Known prefixes (`sk-` covers `sk-ant-`), then JSON Web Tokens, then any long run mixing letters and digits,
        // a full commit hash hidden and a short one not, whole even after a `_`, then a run of base64 that `/` or `+`
        // cut. After a prefix ending in `_`, no `_` or `-`: `hf_hub_download` is a name.
        shape(
            Kind::Key,
            r"\b(?:sk-|github_pat_|xox[abp]-|glpat-)[A-Za-z0-9_-]{16,}",
            any,
        ),
        shape(
            Kind::Key,
            r"\b(?:[sr]k_(?:live|test)_|gh[pousr]_|npm_|hf_)[A-Za-z0-9]{16,}",
            any,
        ),
        shape(
            Kind::Key,
            r"\b(?:AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{35})",
            any,
        ),
        shape(
            Kind::Key,
            r"\beyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+",
            any,
        ),
        // No `\b`: `_` is a letter to it. The leftmost match of a run is the whole run.
        shape(Kind::Key, r"[A-Za-z0-9]{32,}", mixed),
        // ponytail: a path of 32 characters or more with capitals, small letters and a digit and no `.`, `-`, `_` or
        // space is hidden too. Tell base64 from words if such paths show up.
        shape(Kind::Key, r"[A-Za-z0-9+/]{32,}={0,2}", |text, range| {
            let run = &text[range.clone()];
            [
                char::is_ascii_uppercase,
                char::is_ascii_lowercase,
                char::is_ascii_digit,
            ]
            .iter()
            .all(|class| run.chars().any(|c| class(&c)))
            .then_some(range)
        }),
    ]
});

/// The Luhn check of a card number, 13 to 19 digits.
fn luhn(number: &str) -> bool {
    let digits: Vec<u32> = number.chars().filter_map(|c| c.to_digit(10)).collect();
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &d)| match (i % 2, d * 2) {
            (1, double) if double > 9 => double - 9,
            (1, double) => double,
            _ => d,
        })
        .sum();
    (13..=19).contains(&digits.len()) && sum.is_multiple_of(10)
}

/// The longest start of the match, cut between two groups, that passes `valid`: what follows a card number or an
/// IBAN on the line (an expiry date, a CVC) may look like one more group.
fn cut(text: &str, range: Range<usize>, valid: fn(&str) -> bool) -> Option<Range<usize>> {
    let run = &text[range.clone()];
    let mut ends: Vec<usize> = run.match_indices([' ', '-']).map(|(at, _)| at).collect();
    ends.push(run.len());
    ends.into_iter()
        .rev()
        .find(|&end| valid(&run[..end]))
        .map(|end| range.start..range.start + end)
}

/// 15 to 34 letters and digits whose modulo 97 is 1, the first four moved to the end.
fn valid_iban(iban: &str) -> bool {
    let chars: Vec<char> = iban.chars().filter(|c| *c != ' ').collect();
    if !(15..=34).contains(&chars.len()) {
        return false;
    }
    let (head, tail) = chars.split_at(4);
    let rest = tail.iter().chain(head).try_fold(0u32, |rest, c| {
        let value = c.to_digit(36)?;
        Some(if value < 10 {
            (rest * 10 + value) % 97
        } else {
            (rest * 100 + value) % 97
        })
    });
    rest == Some(1)
}

/// An IPv4 address, unless a point and a digit follow it, as in a version number `1.2.3.4.5`.
fn ipv4(text: &str, range: Range<usize>) -> Option<Range<usize>> {
    let version = text[range.end..]
        .strip_prefix('.')
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
    (!version && text[range.clone()].parse::<Ipv4Addr>().is_ok()).then_some(range)
}

/// An IPv6 address of at least three groups (`std::fmt` and `12:30:45` are not), without the colon of a label
/// before it or of a sentence after it, nor the hexadecimal letters that end a label set against it (`Device:2001:…`).
fn ipv6(text: &str, range: Range<usize>) -> Option<Range<usize>> {
    let address = |start: usize| {
        let run = &text[start..range.end];
        let start = start + usize::from(run.starts_with(':') && !run.starts_with("::"));
        let end = range.end - usize::from(run.ends_with(':') && !run.ends_with("::"));
        let address = text.get(start..end)?;
        let groups = address.split(':').filter(|group| !group.is_empty()).count();
        (groups >= 3 && address.parse::<Ipv6Addr>().is_ok()).then_some(start..end)
    };
    let label = text[range.clone()].find(':').filter(|&at| at > 0);
    address(range.start).or_else(|| address(range.start + label?))
}

/// `text` with the letters the OCR takes for digits (`O` for `0`, `l` for `1`) turned back into digits, when one
/// stands next to a digit. Same length, so a range found in it holds in `text`.
fn normalized(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let digit = match c {
            'O' | 'o' => '0',
            'l' | 'I' => '1',
            _ => c,
        };
        let near = out.ends_with(|before: char| before.is_ascii_digit())
            || chars.peek().is_some_and(char::is_ascii_digit);
        out.push(if near { digit } else { c });
    }
    out
}

/// The byte ranges of `text` that hold a value of `kinds`, in order, none overlapping.
fn ranges(text: &str, kinds: &[Kind]) -> Vec<Range<usize>> {
    let fixed = normalized(text);
    let mut found: Vec<Range<usize>> = SHAPES
        .iter()
        .filter(|(kind, ..)| kinds.contains(kind))
        .flat_map(|(_, shape, check)| {
            [text, fixed.as_str()].into_iter().flat_map(move |read| {
                shape
                    .find_iter(read)
                    .filter_map(move |found| check(read, found.range()))
            })
        })
        .collect();
    merged(&mut found, false)
}

/// `ranges` sorted, the overlapping ones joined, and the ones that touch when `touching`.
fn merged(ranges: &mut [Range<usize>], touching: bool) -> Vec<Range<usize>> {
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in ranges.iter() {
        match merged.last_mut() {
            Some(last) if range.start < last.end || (touching && range.start == last.end) => {
                last.end = last.end.max(range.end)
            }
            _ => merged.push(range.clone()),
        }
    }
    merged
}

// ponytail: a fixed share of the line's height, measured on Segoe UI at 9 and 12 pt, Cascadia Mono and Consolas: the
// OCR cut a hash with gaps up to 0.25, and left at least 0.28 between two words. Measure again if a font cuts wider.
const TOUCHING: f32 = 0.27;

/// The text a line is read on: its words joined by a space, or by nothing when their boxes touch, since the OCR cuts
/// a long value into several words. With where each word starts in it and in the words joined by spaces.
fn read(line: &Line) -> (String, Vec<[usize; 2]>) {
    let height = line.words.iter().map(|word| word[3]).fold(0.0, f32::max);
    let (mut text, mut starts, mut spaced) = (String::new(), Vec::new(), 0);
    let mut before: Option<(&str, [f32; 4])> = None;
    for (word, &bounds) in line.texts.iter().zip(&line.words) {
        if let Some((last, [x, _, w, _])) = before {
            if bounds[0] - x - w >= TOUCHING * height && !cut_key(last, word) {
                text.push(' ');
            }
            spaced += 1;
        }
        starts.push([text.len(), spaced]);
        text.push_str(word);
        spaced += word.len();
        before = Some((word, bounds));
    }
    (text, starts)
}

// ponytail: the OCR may cut a key as wide as a space between two words (0.27 of the height at 12 pt, a word 0.30
// away), so words are told apart by what they hold. A word with a letter and a digit right after a key is hidden with
// it (`v2`, `x86`); a piece of letters only or digits only is left in clear. Weigh the gap too if that shows up.
/// Whether `next` reads as the end of a key `last` begins: both mix letters and digits, and `next` holds nothing else.
fn cut_key(last: &str, next: &str) -> bool {
    let whole = |word: &str| mixed(word, 0..word.len()).is_some();
    whole(last)
        && last.ends_with(|c: char| c.is_ascii_alphanumeric())
        && whole(next)
        && next.chars().all(|c| c.is_ascii_alphanumeric())
}

/// The text `read` gives for `line`, where each word starts, and the byte ranges in that text of the values of
/// `kinds`. Looked for in the words joined by spaces too: joined by nothing, a label the OCR set against its value
/// (`Tel0612345678`) would take the word boundary the value needs.
fn located(line: &Line, kinds: &[Kind]) -> (String, Vec<[usize; 2]>, Vec<Range<usize>>) {
    let (text, starts) = read(line);
    // A place in the words joined by spaces, as far into its word in `text`: a start in the word it begins, an end in
    // the word it closes.
    let back = |place: usize, end: bool| {
        let word = starts
            .iter()
            .zip(&line.texts)
            .rev()
            .find(|([_, at], _)| match end {
                true => *at < place,
                false => *at <= place,
            });
        word.map_or(place, |(&[read, at], word)| {
            read + (place - at).min(word.len())
        })
    };
    let mut found = ranges(&text, kinds);
    found.extend(
        ranges(&line.texts.join(" "), kinds)
            .into_iter()
            .map(|range| back(range.start, false)..back(range.end, true)),
    );
    let found = merged(&mut found, false);
    (text, starts, found)
}

/// One box per value of `kinds` in `lines`, `[x, y, width, height]`: the words it spans, joined.
pub fn find(lines: &[Line], kinds: &[Kind]) -> Vec<[f32; 4]> {
    let mut boxes = Vec::new();
    for line in lines {
        let (_, starts, found) = located(line, kinds);
        let words: Vec<(Range<usize>, [f32; 4])> = starts
            .iter()
            .zip(line.texts.iter().zip(&line.words))
            .map(|(&[start, _], (word, &bounds))| (start..start + word.len(), bounds))
            .collect();
        let mut spans: Vec<Range<usize>> = found
            .into_iter()
            .filter_map(|found| {
                let first = words.iter().position(|(word, _)| found.start < word.end)?;
                let last = words.iter().rposition(|(word, _)| word.start < found.end)?;
                (first <= last).then_some(first..last + 1)
            })
            .collect();
        // Two values in one word make one box.
        boxes.extend(merged(&mut spans, false).into_iter().map(|span| {
            let [mut x0, mut y0, mut x1, mut y1] = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for &(_, [x, y, w, h]) in &words[span] {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + w), y1.max(y + h));
            }
            [x0, y0, x1 - x0, y1 - y0]
        }));
    }
    boxes
}

/// Whether two boxes `[x, y, width, height]` share some area.
pub fn overlap([x, y, w, h]: [f32; 4], [ox, oy, ow, oh]: [f32; 4]) -> bool {
    x < ox + ow && ox < x + w && y < oy + oh && oy < y + h
}

/// The text of `line` as the OCR gave it, with each value of `kinds` replaced by `[redacted]`, and how many were.
/// Values are looked for as `find` does, over words the OCR cut apart; a word over one of `covered`, a value found
/// on a larger image, is one too.
pub fn redact_line(line: &Line, kinds: &[Kind], covered: &[[f32; 4]]) -> (String, usize) {
    let (_, starts, mut found) = located(line, kinds);
    let hit: Vec<bool> = (line.words.iter())
        .map(|&bounds| covered.iter().any(|&value| overlap(bounds, value)))
        .collect();
    for (at, (&[read, _], word)) in starts.iter().zip(&line.texts).enumerate() {
        if hit[at] {
            // Up to the next word when it is covered too: one value, one `[redacted]`.
            let end = match hit.get(at + 1) {
                Some(true) => starts[at + 1][0],
                _ => read + word.len(),
            };
            found.push(read..end);
        }
    }
    let found = merged(&mut found, true);
    if found.is_empty() {
        return (line.text.clone(), 0);
    }
    // A place in `text` is as far into its word in the words joined by spaces: a start in the word it begins, an end
    // in the word it closes.
    let spaced = |place: usize, word: Option<&[usize; 2]>| {
        word.map_or(place, |&[read, spaced]| spaced + place - read)
    };
    let found: Vec<Range<usize>> = found
        .iter()
        .map(|range| {
            let start = starts.iter().rev().find(|[read, _]| *read <= range.start);
            let end = starts.iter().rev().find(|[read, _]| *read < range.end);
            spaced(range.start, start)..spaced(range.end, end)
        })
        .collect();
    (replaced(&line.texts.join(" "), &found), found.len())
}

/// `text` with each of `ranges`, in order and apart, replaced by `[redacted]`.
fn replaced(text: &str, ranges: &[Range<usize>]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for range in ranges {
        out.push_str(&text[at..range.start]);
        out.push_str("[redacted]");
        at = range.end;
    }
    out.push_str(&text[at..]);
    out
}

/// `image` with an opaque black rectangle over each box, a little larger: a model reads it as hidden, and nothing
/// under it can be rebuilt.
pub fn redact_image(image: &mut RgbaImage, boxes: &[[f32; 4]]) {
    let (width, height) = image.dimensions();
    // The cast saturates: below 0 and NaN give 0.
    let edge = |value: f32, max: u32| (value as u32).min(max);
    for &found in boxes {
        let [x, y, w, h] = padded(found);
        for py in edge(y.floor(), height)..edge((y + h).ceil(), height) {
            for px in edge(x.floor(), width)..edge((x + w).ceil(), width) {
                image.put_pixel(px, py, Rgba([0, 0, 0, 255]));
            }
        }
    }
}

/// A box `find` gave, grown so that what hides it also covers the edges of its letters the OCR box leaves out.
pub fn padded([x, y, w, h]: [f32; 4]) -> [f32; 4] {
    // Across, less than the space the OCR leaves between two words (about 0.28 of the height): the letter next to it
    // stays whole.
    let (across, down) = (0.5 + h * 0.1, 1.0 + h * 0.2);
    [x - across, y - down, w + 2.0 * across, h + 2.0 * down]
}

/// `text` with each value of `kinds` replaced by `[redacted]`, and how many were.
pub fn redact_text(text: &str, kinds: &[Kind]) -> (String, usize) {
    let found = ranges(text, kinds);
    (replaced(text, &found), found.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr;
    use Kind::*;

    #[test]
    fn finds_each_kind_and_leaves_its_look_alikes() {
        let cases = [
            (
                Email,
                "Write to lucie.martin@example.com today",
                "Write to [redacted] today",
            ),
            (Email, "user@localhost or @handle", ""),
            (Card, "Card 4111 1111 1111 1111", "Card [redacted]"),
            (Card, "Card 4111-1111-1111-1lll", "Card [redacted]"),
            (
                Card,
                "Card 5555 5555 5555 4444 12/27",
                "Card [redacted] 12/27",
            ),
            (Card, "5555555555554444 123", "[redacted] 123"),
            (Card, "Order 4111 1111 1111 1112", ""),
            (
                Iban,
                "IBAN FR76 3000 6000 0112 3456 7890 189 BIC",
                "IBAN [redacted] BIC",
            ),
            (
                Iban,
                "IBAN FR76 3OOO 6000 0112 3456 7890 189",
                "IBAN [redacted]",
            ),
            (Iban, "IBAN FR76 3000 6000 0112 3456 7890 188", ""),
            (Ip, "Server 192.168.1.24.", "Server [redacted]."),
            (
                Ip,
                "Link fe80::1ff:fe23:4567:890a: up",
                "Link [redacted]: up",
            ),
            (Ip, "Device:2001:db8:0:0:0:0:0:1", "Device:[redacted]"),
            (Ip, "Deface:2001:db8::1", "Deface:[redacted]"),
            (
                Ip,
                "Device:2001:0db8:85a3:0000:0000:8a2e:0370:7334",
                "Device:[redacted]",
            ),
            (Ip, "Version 1.2.3.4.5, 300.1.1.1, 12:30:45, std::fmt", ""),
            (
                Phone,
                "Call 06 12 34 56 78 or +33 6 12 34 56 78",
                "Call [redacted] or [redacted]",
            ),
            (Phone, "Year 2026, code 0612, +33 6", ""),
            (
                Key,
                "Token sk-KeenShotTest4f9a2b7c1d8e and eyJhbGciOiJ9.eyJzdWIiOiIxIn0.sig_x-1",
                "Token [redacted] and [redacted]",
            ),
            (
                Key,
                "Commit 4f9a2b7c1d8e4f9a2b7c1d8e4f9a2b7c1d8e4f9a",
                "Commit [redacted]",
            ),
            (
                Key,
                "Commit 4f9a2b7, task-runner, abcdefghijklmnopqrstuvwxyzabcdefgh",
                "",
            ),
        ];
        for (kind, text, hidden) in cases {
            let expected = if hidden.is_empty() { text } else { hidden };
            assert_eq!(redact_text(text, &[kind]).0, expected, "{kind:?}");
        }
    }

    #[test]
    fn finds_a_key_after_an_underscore_or_cut_by_base64() {
        // Keys are built from parts: one written whole in a file is refused as a secret.
        let run = "a1B2c3D4e5F6g7H8i9J0".to_string() + "k1L2m3N4o5P6q7R8";
        for prefix in [
            "sk_live_", "rk_test_", "npm_", "hf_", "ghs_", "ghu_", "ghr_",
        ] {
            let text = "Key ".to_string() + prefix + &run[..24] + " end";
            assert_eq!(
                redact_text(&text, &[Key]).0,
                "Key [redacted] end",
                "{prefix}"
            );
            let text = "Key ".to_string() + prefix + &run + " end";
            assert_eq!(
                redact_text(&text, &[Key]).0,
                "Key [redacted] end",
                "{prefix}"
            );
        }
        // Letters alone after a known prefix: a key too.
        let letters = "abcdefghijklmnopqrstuvwxyz".to_string() + "ABCDEFGH";
        for prefix in ["hf_", "glpat-", "sk_live_"] {
            let text = "Key ".to_string() + prefix + &letters + " end";
            assert_eq!(
                redact_text(&text, &[Key]).0,
                "Key [redacted] end",
                "{prefix}"
            );
        }
        let aws = "wJalrXUtnFEMI/K7MDENG".to_string() + "/bPxRfiCYEXAMPLEKEY";
        assert_eq!(
            redact_text(&("secret ".to_string() + &aws), &[Key]).0,
            "secret [redacted]"
        );
        let plain = "hf_hub_download_function src/components/mock/editor/draw/Canvas";
        assert_eq!(redact_text(plain, &[Key]).0, plain);
    }

    #[test]
    fn counts_and_keeps_to_the_kinds_asked() {
        let text = "a@b.co\n06 12 34 56 78";
        assert_eq!(
            redact_text(text, &Kind::ALL),
            ("[redacted]\n[redacted]".into(), 2)
        );
        assert_eq!(
            redact_text(text, &[Phone]),
            ("a@b.co\n[redacted]".into(), 1)
        );
        assert_eq!(redact_text(text, &[]), (text.into(), 0));
    }

    /// A line as the OCR gives it: each word 16 pixels wide, every 20.
    fn line(text: &str) -> Line {
        let texts: Vec<String> = text.split(' ').map(String::from).collect();
        Line {
            text: text.into(),
            words: (0..texts.len())
                .map(|i| [i as f32 * 20.0, 5.0, 16.0, 10.0])
                .collect(),
            texts,
        }
    }

    #[test]
    fn gives_one_box_per_value_over_the_words_it_spans() {
        let lines = [line("Call 06 12 34 56 78 now"), line("Mail a@b.co,c@d.co")];
        assert_eq!(
            find(&lines, &Kind::ALL),
            [[20.0, 5.0, 96.0, 10.0], [20.0, 5.0, 16.0, 10.0]]
        );
        assert_eq!(find(&lines, &[Email]), [[20.0, 5.0, 16.0, 10.0]]);
    }

    #[test]
    fn keeps_two_values_in_two_words_apart() {
        let lines = [line("Mail a@b.co c@d.co")];
        assert_eq!(
            find(&lines, &[Email]),
            [[20.0, 5.0, 16.0, 10.0], [40.0, 5.0, 16.0, 10.0]]
        );
        assert_eq!(
            redact_line(&lines[0], &[Email], &[]),
            ("Mail [redacted] [redacted]".into(), 2)
        );
    }

    #[test]
    fn reads_a_value_the_ocr_cut_into_touching_words() {
        // A 40-character hash read as three words whose boxes touch, between words a space apart.
        let texts = [
            "Commit",
            "4f9a2b7c1",
            "d8e4f9a2b7c1d8e4f9a2b7c1",
            "d8e4f9a",
            "done",
        ];
        let words = [
            [0.0, 0.0, 30.0, 10.0],
            [34.0, 0.0, 40.0, 10.0],
            [75.0, 0.0, 100.0, 10.0],
            [176.0, 0.0, 30.0, 10.0],
            [210.0, 0.0, 20.0, 10.0],
        ];
        let line = Line {
            text: texts.join(" "),
            words: words.to_vec(),
            texts: texts.map(String::from).to_vec(),
        };
        assert_eq!(
            find(std::slice::from_ref(&line), &Kind::ALL),
            [[34.0, 0.0, 172.0, 10.0]]
        );
        assert_eq!(
            redact_line(&line, &Kind::ALL, &[]),
            ("Commit [redacted] done".into(), 1)
        );
        assert_eq!(redact_line(&line, &[], &[]), (line.text.clone(), 0));
    }

    #[test]
    fn finds_a_value_the_ocr_set_against_its_label() {
        // `Tel` and its number 2 pixels apart: close enough to be joined, which would leave no word boundary.
        let texts = ["Tel", "0612345678", "now"];
        let words = [
            [0.0, 0.0, 15.0, 10.0],
            [17.0, 0.0, 50.0, 10.0],
            [72.0, 0.0, 20.0, 10.0],
        ];
        let line = Line {
            text: texts.join(" "),
            words: words.to_vec(),
            texts: texts.map(String::from).to_vec(),
        };
        let lines = std::slice::from_ref(&line);
        assert_eq!(find(lines, &[Phone]), [[17.0, 0.0, 50.0, 10.0]]);
        assert_eq!(
            redact_line(&line, &[Phone], &[]),
            ("Tel [redacted] now".into(), 1)
        );
    }

    #[test]
    fn blacks_out_each_box_with_a_margin() {
        let white = Rgba([255, 255, 255, 255]);
        let mut image = RgbaImage::from_pixel(10, 10, white);
        redact_image(
            &mut image,
            &[[2.0, 2.0, 2.0, 2.0], [8.0, 8.0, 50.0, 1.0], [f32::NAN; 4]],
        );
        assert_eq!(image.get_pixel(1, 0), &Rgba([0, 0, 0, 255]), "margin");
        assert_eq!(image.get_pixel(0, 2), &white, "narrower across");
        assert_eq!(image.get_pixel(4, 5), &Rgba([0, 0, 0, 255]));
        assert_eq!(image.get_pixel(6, 2), &white);
        assert_eq!(image.get_pixel(9, 9), &Rgba([0, 0, 0, 255]), "clipped");
    }

    #[test]
    fn pads_less_across_than_a_space_between_two_words() {
        // The OCR leaves about 0.28 of the height between two words.
        for h in [5.0, 9.0, 12.0, 30.0] {
            let [x, y, w, _] = padded([100.0, 100.0, 50.0, h]);
            assert!(100.0 - x < 0.28 * h, "{h}");
            assert!((w - 50.0 - 2.0 * (100.0 - x)).abs() < 1e-3);
            assert!(100.0 - y >= 100.0 - x, "{h}");
        }
    }

    #[test]
    fn hides_the_end_of_a_key_the_ocr_cut_as_far_as_a_word() {
        // Segoe UI at 12 pt: the OCR cuts the key 0.27 of the height from its end, and a word follows 0.30 away.
        let texts = ["Token", "sk-KeenShotTest4f9a2b7c1", "d8e", "and"];
        let words = [
            [0.0, 0.0, 30.0, 10.0],
            [34.0, 0.0, 120.0, 10.0],
            [157.0, 0.0, 15.0, 10.0],
            [175.0, 0.0, 15.0, 10.0],
        ];
        let line = Line {
            text: texts.join(" "),
            words: words.to_vec(),
            texts: texts.map(String::from).to_vec(),
        };
        assert_eq!(
            find(std::slice::from_ref(&line), &[Key]),
            [[34.0, 0.0, 138.0, 10.0]]
        );
        assert_eq!(
            redact_line(&line, &[Key], &[]),
            ("Token [redacted] and".into(), 1)
        );
    }

    #[test]
    fn hides_what_the_ocr_reads_on_a_capture() {
        // Segoe UI at 9 pt, one value of each kind, a commit hash the OCR cuts in several words, and a version
        // number.
        let mut image = image::load_from_memory(include_bytes!("../fixtures/sensitive.png"))
            .unwrap()
            .to_rgba8();
        let lines = ocr::read(&image, None).unwrap();
        let read: Vec<&String> = lines.iter().map(|line| &line.text).collect();
        assert_eq!(find(&lines, &Kind::ALL).len(), 7, "{read:?}");
        redact_image(&mut image, &find(&lines, &Kind::ALL));
        let after = ocr::read(&image, None).unwrap();
        let read: Vec<&String> = after.iter().map(|line| &line.text).collect();
        let left = after
            .iter()
            .map(|line| redact_line(line, &Kind::ALL, &[]).1);
        assert_eq!(left.sum::<usize>(), 0, "{read:?}");
        assert!(read.iter().any(|line| line.contains("2.4.1")), "{read:?}");
    }
}
