//! Numbers and labels as text.

/// Groups digits: `1234567` becomes `1,234,567`.
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut result = String::with_capacity(digits.len() * 4 / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            result.push(',');
        }
        result.push(digit);
    }
    result
}

/// A number of lines, such as `1 line` or `2,000 lines`.
pub fn lines(n: u64) -> String {
    let noun = if n == 1 { "line" } else { "lines" };
    format!("{} {noun}", count(n))
}

/// A size with a binary unit, such as `1.5 GiB`.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KiB", "MiB", "GiB", "TiB", "PiB"];
    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1023.95 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

pub fn percent(part: u64, whole: u64) -> u64 {
    (u128::from(part) * 100)
        .checked_div(u128::from(whole))
        .map_or(100, |p| p.min(100) as u64)
}

/// Escapes the characters that have a meaning in menu labels.
pub fn menu_label(text: &str) -> String {
    let mut result = String::with_capacity(text.len() + 8);
    for (i, c) in text.chars().enumerate() {
        match c {
            '&' => result.push_str("&&"),
            '@' => result.push_str("@@"),
            '/' | '\\' => result.extend(['\\', c]),
            '_' if i == 0 => result.push_str("\\_"),
            c => result.push(c),
        }
    }
    result
}

/// Escapes the characters that have a meaning in other labels.
pub fn label(text: &str) -> String {
    text.replace('@', "@@").replace('&', "&&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_sizes() {
        assert_eq!(count(0), "0");
        assert_eq!(count(999), "999");
        assert_eq!(count(1_000), "1,000");
        assert_eq!(count(47_427_781), "47,427,781");
        assert_eq!(lines(1), "1 line");
        assert_eq!(lines(2_000), "2,000 lines");
        assert_eq!(size(1023), "1023 bytes");
        assert_eq!(size(1024), "1.0 KiB");
        assert_eq!(size((1 << 20) - 1), "1.0 MiB");
        assert_eq!(size(3 << 29), "1.5 GiB");
        assert_eq!(size(u64::MAX), "16384.0 PiB");
    }

    #[test]
    fn percentages() {
        assert_eq!(percent(0, 0), 100);
        assert_eq!(percent(1, 3), 33);
        assert_eq!(percent(u64::MAX, 1), 100);
    }

    #[test]
    fn labels() {
        assert_eq!(menu_label("/a_b/c&d@e"), "\\/a_b\\/c&&d@@e");
        assert_eq!(menu_label("_x\\y"), "\\_x\\\\y");
        assert_eq!(label("a&b@c"), "a&&b@@c");
    }
}
