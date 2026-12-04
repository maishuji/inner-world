use chrono::NaiveDate;
use std::collections::{BTreeMap, BTreeSet};

/// Aggregate for one normalized theme.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ThemeStats {
    pub sessions: usize,
    pub latest: Option<NaiveDate>,
}

/// Counts for a selected period, or for the whole library if both bounds are absent.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LibraryStats {
    pub sessions: usize,
    pub undated: usize,
    pub themes: BTreeMap<String, ThemeStats>,
}

/// Count each input session once and each accepted theme at most once per session.
pub fn summarize<'a>(
    sessions: impl IntoIterator<Item = (Option<NaiveDate>, &'a [String])>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
) -> LibraryStats {
    let mut result = LibraryStats::default();
    let bounded = from.is_some() || to.is_some();
    for (date, themes) in sessions {
        if bounded
            && !date.is_some_and(|d| from.is_none_or(|f| d >= f) && to.is_none_or(|t| d <= t))
        {
            continue;
        }
        result.sessions += 1;
        result.undated += usize::from(date.is_none());
        let unique: BTreeSet<_> = themes
            .iter()
            .map(|t| t.trim().to_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        for theme in unique {
            let stats = result.themes.entry(theme).or_default();
            stats.sessions += 1;
            stats.latest = stats.latest.max(date);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_sessions_once_per_theme_and_excludes_undated_from_periods() {
        let early = NaiveDate::from_ymd_opt(2024, 1, 2);
        let late = NaiveDate::from_ymd_opt(2024, 2, 1);
        let mixed = [" Rust ".into(), "RUST".into(), "GUI".into()];
        let rust = ["rust".into()];
        let notes = [
            (early, mixed.as_slice()),
            (late, rust.as_slice()),
            (None, rust.as_slice()),
        ];
        let all = summarize(notes, None, None);
        assert_eq!((all.sessions, all.undated), (3, 1));
        assert_eq!(
            all.themes["rust"],
            ThemeStats {
                sessions: 3,
                latest: late
            }
        );
        assert_eq!(all.themes["gui"].sessions, 1);
        let period = summarize(notes, early, early);
        assert_eq!((period.sessions, period.undated), (1, 0));
        assert_eq!(
            period.themes["rust"],
            ThemeStats {
                sessions: 1,
                latest: early
            }
        );
    }
}
