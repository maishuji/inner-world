use chrono::NaiveDate;

/// Returns the explicitly recorded date of a Markdown session, if known.
pub fn session_date(body: &str) -> Option<NaiveDate> {
    let mut lines = body.trim_start_matches('\u{feff}').lines();
    if lines.next()? != "---" {
        return None;
    }
    let mut date = None;
    for line in lines {
        if line == "---" {
            return date;
        }
        if let Some(value) = line.strip_prefix("date:") {
            if date.is_some() {
                return None;
            }
            let raw = value.trim();
            if raw.len() != 10 || raw.as_bytes()[..4] == *b"0000" {
                return None;
            }
            let parsed = NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok()?;
            if parsed.format("%Y-%m-%d").to_string() != raw {
                return None;
            }
            date = Some(parsed);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_explicit_valid_dates() {
        let expected = NaiveDate::from_ymd_opt(2024, 2, 29);
        assert_eq!(
            session_date("---\ndate: 2024-02-29\n---\n# Session"),
            expected
        );
        for unknown in [
            "# Session\ndate: 2024-02-29",
            "---\ndate: 2023-02-29\n---",
            "---\ndate: 2024-2-29\n---",
            "---\ndate: 2024-02-29",
            "---\ndate: 2024-02-29\ndate: 2024-01-01\n---",
            "---\nnested:\n  date: 2024-02-29\n---",
        ] {
            assert_eq!(session_date(unknown), None, "{unknown}");
        }
    }
}
