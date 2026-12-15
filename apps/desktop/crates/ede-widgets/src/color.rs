//! #EDE-314: the colour picker's two text forms, `#A9B5FF` and `rgb(169, 181, 255)`.

pub fn hex((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

pub fn rgb((r, g, b): (u8, u8, u8)) -> String {
    format!("rgb({r}, {g}, {b})")
}

/// Parses `#RRGGBB`, `#RGB` (with or without `#`) or `rgb(r, g, b)`.
pub fn parse(text: &str) -> Option<(u8, u8, u8)> {
    let text = text.trim();
    if let Some(inner) = text
        .get(..4)
        .filter(|p| p.eq_ignore_ascii_case("rgb("))
        .and_then(|_| text[4..].strip_suffix(')'))
    {
        let parts: Vec<u8> = inner.split(',').map(|p| p.trim().parse::<u8>().ok()).collect::<Option<_>>()?;
        return match parts[..] {
            [r, g, b] => Some((r, g, b)),
            _ => None,
        };
    }
    let digits = text.strip_prefix('#').unwrap_or(text);
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |s: &str| u8::from_str_radix(s, 16).ok();
    match digits.len() {
        6 => Some((channel(&digits[0..2])?, channel(&digits[2..4])?, channel(&digits[4..6])?)),
        3 => {
            let d = |i: usize| channel(&digits[i..i + 1]).map(|v| v * 17);
            Some((d(0)?, d(1)?, d(2)?))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_round_trips() {
        let c = (169, 181, 255);
        assert_eq!(hex(c), "#A9B5FF");
        assert_eq!(rgb(c), "rgb(169, 181, 255)");
        assert_eq!(parse("#A9B5FF"), Some(c));
        assert_eq!(parse("a9b5ff"), Some(c));
        assert_eq!(parse(" rgb(169, 181, 255) "), Some(c));
        assert_eq!(parse("RGB(169,181,255)"), Some(c));
        assert_eq!(parse("#fff"), Some((255, 255, 255)));
        assert_eq!(hex((0, 8, 16)), "#000810");
    }

    #[test]
    fn rejects_garbage() {
        for bad in ["", "#12345", "#GGGGGG", "rgb(1, 2)", "rgb(1, 2, 300)", "rgb(1, 2, 3", "#ÄÄÄ"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
