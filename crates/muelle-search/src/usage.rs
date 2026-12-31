//! Remembers how often things were opened, so frequent choices rank
//! higher. Only the target and a count are kept: what was typed to find
//! it (the old search history) is neither kept nor recorded any more, and
//! the old `search-history.tsv` is deleted when the search process starts.

use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Default)]
pub struct Usage {
    /// target -> (times opened, last opened as a Unix timestamp)
    uses: HashMap<String, (u32, u64)>,
    path: Option<PathBuf>,
}

impl Usage {
    pub fn load(path: PathBuf) -> Self {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let mut usage = Self::parse(&text);
        usage.path = Some(path);
        usage
    }

    fn parse(text: &str) -> Self {
        let mut usage = Self::default();
        for line in text.lines() {
            let fields: Vec<&str> = line.split('\t').collect();
            if let ["U", count, last, target] = fields.as_slice()
                && let (Ok(count), Ok(last)) = (count.parse(), last.parse())
            {
                usage.uses.insert(target.to_string(), (count, last));
            }
            // Anything else, above all an old "C" line holding a typed
            // query, is dropped rather than carried over.
        }
        usage
    }

    fn serialize(&self) -> String {
        let mut out = String::new();
        for (target, (count, last)) in &self.uses {
            out.push_str(&format!("U\t{count}\t{last}\t{target}\n"));
        }
        out
    }

    /// Frequency bonus for `target`, independent of the current query.
    #[inline]
    pub fn frequency_boost(&self, target: &str) -> i32 {
        if self.uses.is_empty() {
            return 0;
        }
        self.uses
            .get(target)
            .map_or(0, |&(count, _)| count.min(8) as i32 * 30)
    }

    #[inline]
    pub fn has_uses(&self) -> bool {
        !self.uses.is_empty()
    }

    pub fn record(&mut self, target: &str, now: u64) {
        let target = target.replace(['\t', '\r', '\n'], " ");
        let entry = self.uses.entry(target).or_insert((0, now));
        *entry = (entry.0.saturating_add(1), now);
        self.trim();
    }

    /// Drops the least recently used items so the file cannot grow forever.
    fn trim(&mut self) {
        const LIMIT: usize = 500;
        while self.uses.len() > LIMIT {
            let oldest = self
                .uses
                .iter()
                .min_by_key(|(_, (_, last))| *last)
                .map(|(target, _)| target.clone());
            if let Some(oldest) = oldest {
                self.uses.remove(&oldest);
            }
        }
    }

    pub fn save(&self) {
        if let Some(path) = &self.path {
            // Losing the counts is harmless, so a failed write is ignored.
            let _ = std::fs::write(path, self.serialize());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text_without_queries() {
        let mut usage = Usage::default();
        usage.record("C:\\a b\\code.exe", 10);
        usage.record("C:\\a b\\code.exe", 20);
        let text = usage.serialize();
        assert!(!text.contains("code\n") && text.lines().count() == 1);
        let restored = Usage::parse(&text);
        assert_eq!(restored.frequency_boost("C:\\a b\\code.exe"), 60);
        assert_eq!(restored.frequency_boost("missing"), 0);
    }

    #[test]
    fn old_history_lines_are_dropped() {
        let usage = Usage::parse("C\tsecret query\tC:\\x.exe\nU\t2\t5\tok\njunk\n");
        assert_eq!(usage.uses.len(), 1);
        assert_eq!(usage.frequency_boost("ok"), 60);
    }

    #[test]
    fn stays_bounded() {
        let mut usage = Usage::default();
        for i in 0..600u64 {
            usage.record(&format!("t{i}"), i);
        }
        assert_eq!(usage.uses.len(), 500);
        assert_eq!(usage.frequency_boost("t0"), 0);
    }
}
