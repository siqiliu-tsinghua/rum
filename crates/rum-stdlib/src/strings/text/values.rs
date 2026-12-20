use super::*;

pub(super) fn expr_as_nested_string_list(expr: &Expr) -> Option<Vec<Vec<String>>> {
    let items = call_items_with_head(expr, &system_expr("List"))?;
    items.iter().map(expr_as_string_list).collect()
}

pub(super) fn single_code_point_string(expr: &Expr) -> Option<char> {
    let value = expr_as_string(expr)?;
    let mut chars = value.chars();
    let ch = chars.next()?;
    chars.next().is_none().then_some(ch)
}

#[cfg(test)]
std::thread_local! {
    static PAD_SCALARS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn padding_chars(padding: &str) -> impl Iterator<Item = char> + Clone + '_ {
    let chars = padding.chars();
    #[cfg(test)]
    let chars = chars.inspect(|_| PAD_SCALARS_READ.set(PAD_SCALARS_READ.get() + 1));
    chars
}

pub(super) fn string_pad_left_value(value: &str, width: usize, padding: &str) -> String {
    let value_len = value.chars().count();
    if value_len >= width {
        return value.to_string();
    }

    let mut prefix: String = padding_chars(padding)
        .cycle()
        .take(width - value_len)
        .collect();
    prefix.push_str(value);
    prefix
}

pub(super) fn string_pad_left_pieces_value(value: &str, width: usize, pieces: &[String]) -> String {
    let value_len = value.chars().count();
    if value_len >= width {
        return value.to_string();
    }

    let mut prefix = String::with_capacity(width);
    padding_from_pieces(&mut prefix, width - value_len, pieces);
    prefix.push_str(value);
    prefix
}

pub(super) fn string_pad_right_value(value: &str, width: usize, padding: &str) -> String {
    let value_len = value.chars().count();
    if value_len >= width {
        return value.to_string();
    }

    let mut padded = value.to_string();
    padded.extend(padding_chars(padding).cycle().take(width - value_len));
    padded
}

pub(super) fn string_pad_right_pieces_value(
    value: &str,
    width: usize,
    pieces: &[String],
) -> String {
    let value_len = value.chars().count();
    if value_len >= width {
        return value.to_string();
    }

    let mut padded = String::with_capacity(width);
    padded.push_str(value);
    padding_from_pieces(&mut padded, width - value_len, pieces);
    padded
}

fn padding_from_pieces(output: &mut String, mut remaining: usize, pieces: &[String]) {
    while remaining > 0 {
        let before = remaining;
        for piece in pieces {
            for ch in padding_chars(piece) {
                output.push(ch);
                remaining -= 1;
                if remaining == 0 {
                    return;
                }
            }
        }
        if remaining == before {
            break;
        }
    }
}

#[test]
fn string_padding_reads_only_the_needed_prefix_per_row() {
    let pieces = ["🙂中".repeat(512)];
    let pad = &pieces[0];
    PAD_SCALARS_READ.set(0);
    for _ in 0..8 {
        assert_eq!(string_pad_left_value("é", 2, pad), "🙂é");
        assert_eq!(string_pad_right_value("é", 2, pad), "é🙂");
        assert_eq!(string_pad_left_pieces_value("é", 2, &pieces), "🙂é");
        assert_eq!(string_pad_right_pieces_value("é", 2, &pieces), "é🙂");
        assert_eq!(string_pad_right_value("é", 1, pad), "é");
    }
    assert_eq!(PAD_SCALARS_READ.get(), 8 * 4);
}

#[test]
fn piece_padding_stops_inside_a_repeated_piece() {
    let pieces = ["🙂中".to_owned(), "åβγ".to_owned()];
    PAD_SCALARS_READ.set(0);
    assert_eq!(
        string_pad_left_pieces_value("x", 9, &pieces),
        "🙂中åβγ🙂中åx"
    );
    assert_eq!(
        string_pad_right_pieces_value("x", 9, &pieces),
        "x🙂中åβγ🙂中å"
    );
    assert_eq!(PAD_SCALARS_READ.get(), 2 * 8);
}

pub(super) fn string_lines_value(value: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = value.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '\n' {
            lines.push(std::mem::take(&mut current));
        } else if ch == '\r' && chars.peek() == Some(&'\n') {
            chars.next();
            lines.push(std::mem::take(&mut current));
        } else {
            current.push(ch);
        }
    }

    lines.push(current);
    if value.ends_with('\n') {
        lines.pop();
    }
    lines
}

pub(super) fn text_words_value(value: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();

    for ch in value.chars() {
        if ch.is_alphanumeric() {
            current.push(ch);
        } else if !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
    }

    if !current.is_empty() {
        words.push(current);
    }

    words
}

pub(super) fn character_code_expr(value: &str) -> Expr {
    list_expr(
        value
            .chars()
            .map(|ch| Expr::integer(BigInt::from(ch as u32)))
            .collect(),
    )
}

pub(super) fn character_counts_expr(value: &str) -> Expr {
    let mut counts = BTreeMap::<String, usize>::new();
    for ch in value.chars() {
        *counts.entry(ch.to_string()).or_insert(0) += 1;
    }

    let mut entries = counts.into_iter().collect::<Vec<_>>();
    entries.sort_by(|(lhs_key, lhs_count), (rhs_key, rhs_count)| {
        rhs_count.cmp(lhs_count).then_with(|| rhs_key.cmp(lhs_key))
    });

    render_association(
        entries
            .into_iter()
            .map(|(key, count)| (Expr::string(key), Expr::integer(BigInt::from(count as u64))))
            .collect(),
    )
}
