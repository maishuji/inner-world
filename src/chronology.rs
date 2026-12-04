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
            date = Some(parse_date(value.trim())?);
        }
    }
    None
}

/// Parse an exact calendar date in YYYY-MM-DD format (years 0001–9999).
pub fn parse_date(raw: &str) -> Option<NaiveDate> {
    if raw.len() != 10 || raw.as_bytes()[..4] == *b"0000" {
        return None;
    }
    let parsed = NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok()?;
    (parsed.format("%Y-%m-%d").to_string() == raw).then_some(parsed)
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
