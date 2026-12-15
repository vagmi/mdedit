//! Fuzzy matching of file paths for the quick switcher, with nucleo (the
//! matcher behind Helix's file picker).

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzyMatch {
    /// Index into the candidates.
    pub index: usize,
    pub score: u32,
    /// Matched character positions (char indices, sorted).
    pub positions: Vec<u32>,
}

/// Ranks `candidates` against `query`, best first, keeping at most `limit`.
/// Ties go to the shorter path.
pub fn fuzzy_match<S: AsRef<str>>(query: &str, candidates: &[S], limit: usize) -> Vec<FuzzyMatch> {
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
    let mut buf = Vec::new();
    let mut matches: Vec<FuzzyMatch> = candidates
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            let haystack = Utf32Str::new(candidate.as_ref(), &mut buf);
            let mut positions = Vec::new();
            let score = pattern.indices(haystack, &mut matcher, &mut positions)?;
            positions.sort_unstable();
            positions.dedup();
            Some(FuzzyMatch {
                index,
                score,
                positions,
            })
        })
        .collect();
    matches.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| {
                candidates[a.index]
                    .as_ref()
                    .len()
                    .cmp(&candidates[b.index].as_ref().len())
            })
            .then_with(|| a.index.cmp(&b.index))
    });
    matches.truncate(limit);
    matches
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_and_reports_positions() {
        let files = [
            "projects/mdedit/Plan.md",
            "journal/2026/December.md",
            "Plan old.md",
            "plants.md",
        ];
        let m = fuzzy_match("plan", &files, 10);
        assert!(m.len() >= 3);
        assert!(!m.iter().any(|x| x.index == 1));
        let first = &m[0];
        let name: Vec<char> = files[first.index].chars().collect();
        let matched: String = first.positions.iter().map(|&i| name[i as usize]).collect();
        assert_eq!(matched.to_lowercase(), "plan");
    }

    #[test]
    fn empty_query_matches_everything() {
        let files = ["b.md", "a.md"];
        assert_eq!(fuzzy_match("", &files, 10).len(), 2);
    }

    #[test]
    fn limit_applies() {
        let files: Vec<String> = (0..50).map(|i| format!("note {i}.md")).collect();
        assert_eq!(fuzzy_match("note", &files, 5).len(), 5);
    }
}
