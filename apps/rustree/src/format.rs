//! Human-readable numbers.

/// `1536` → `"1.5 KB"` (binary units, like Explorer).
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = n as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    match unit {
        0 => format!("{n} B"),
        _ if v >= 100.0 => format!("{v:.0} {}", UNITS[unit]),
        _ => format!("{v:.1} {}", UNITS[unit]),
    }
}

/// `1234567` → `"1,234,567"`.
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// `2_812_345` → `"2.8 M"`; smaller numbers as [`count`].
pub fn short_count(n: u64) -> String {
    if n >= 1_000_000 { format!("{:.1} M", n as f64 / 1e6) } else { count(n) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn formats() {
        assert_eq!(super::bytes(512), "512 B");
        assert_eq!(super::bytes(1536), "1.5 KB");
        assert_eq!(super::bytes(250 * 1024 * 1024 * 1024), "250 GB");
        assert_eq!(super::count(0), "0");
        assert_eq!(super::count(1_234_567), "1,234,567");
        assert_eq!(super::short_count(402_118), "402,118");
        assert_eq!(super::short_count(2_812_345), "2.8 M");
    }
}
