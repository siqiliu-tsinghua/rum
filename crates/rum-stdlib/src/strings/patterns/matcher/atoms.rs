use super::engine::is_string_word_character;
use super::*;

// These predicates, like NumberString, do not depend on IgnoreCase.
fn character_class(pattern: &StringPattern) -> Option<impl Fn(&char) -> bool> {
    let test: fn(char) -> bool = match pattern {
        StringPattern::AnyCharacter => |_| true,
        StringPattern::WhitespaceCharacter => is_string_whitespace,
        StringPattern::LetterCharacter => char::is_alphabetic,
        StringPattern::DigitCharacter => |ch| ch.is_ascii_digit(),
        StringPattern::WordCharacter => is_string_word_character,
        StringPattern::PunctuationCharacter => crate::character_classes::is_punctuation_character,
        _ => return None,
    };
    Some(move |&ch: &char| {
        #[cfg(test)]
        super::atom_tests::note_probe();
        test(ch)
    })
}

pub(super) fn trim_atom<'a>(mut chars: &'a [char], pattern: &StringPattern) -> Option<&'a [char]> {
    if let StringPattern::Shortest(inner) = pattern {
        if let StringPattern::NumberString = inner.as_ref() {
            return Some(trim_shortest_numbers(chars));
        }
    }

    let test = character_class(pattern)?;
    while chars.first().is_some_and(&test) {
        chars = &chars[1..];
    }
    while chars.last().is_some_and(&test) {
        chars = &chars[..chars.len() - 1];
    }
    Some(chars)
}

pub(super) fn match_repeated_atom(chars: &[char], patterns: &[StringPattern]) -> Option<bool> {
    let [
        StringPattern::Repeated {
            pattern,
            min,
            max: None,
        },
    ] = patterns
    else {
        return None;
    };
    if *min > 1 {
        return None;
    }
    let matched = match pattern.as_ref() {
        StringPattern::NumberString => skip_numbers(chars, NumberMode::Repeated).is_empty(),
        atom => chars.iter().all(character_class(atom)?),
    };
    Some(matched && (*min == 0 || !chars.is_empty()))
}

enum NumberMode {
    Shortest,
    Repeated,
}

fn skip_numbers(mut chars: &[char], mode: NumberMode) -> &[char] {
    while !chars.is_empty() {
        #[cfg(test)]
        super::atom_tests::note_probe();
        let unsigned = match chars {
            ['+' | '-', rest @ ..] => rest,
            _ => chars,
        };
        // The shortest match ends at the first digit. For unbounded repetition
        // every number can split into one-digit numbers, keeping the sign on
        // the first and any dot with its adjacent integer or fractional digit.
        // We can prefer "d." because if the next token had been ".d", its
        // remaining digit alone is valid. A leading ".d" cannot take a second dot.
        chars = match unsigned {
            ['0'..='9', '.', rest @ ..] if matches!(mode, NumberMode::Repeated) => rest,
            ['0'..='9', rest @ ..] | ['.', '0'..='9', rest @ ..] => rest,
            _ => break,
        };
    }
    chars
}

fn trim_shortest_numbers(chars: &[char]) -> &[char] {
    let mut chars = skip_numbers(chars, NumberMode::Shortest);
    // Only a final digit can end a shortest match. Among eligible starts,
    // the earliest includes the preceding optional dot and optional sign.
    while !chars.is_empty() {
        #[cfg(test)]
        super::atom_tests::note_probe();
        let [prefix @ .., '0'..='9'] = chars else {
            break;
        };
        chars = match prefix.strip_suffix(&['.']).unwrap_or(prefix) {
            [rest @ .., '+' | '-'] => rest,
            rest => rest,
        };
    }
    chars
}
