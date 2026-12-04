use crate::{Patch, RowKind, SplitRow};
use disparate::{
    Differ, Side, Text, Words,
    syntax::{Language, Structural},
};
use std::{
    collections::BTreeMap,
    ops::Range,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Comparison {
    #[default]
    Lines,
    Syntax,
    NoSyntaxChanges,
    Text,
    SyntaxErrors,
    Limited,
}

impl Comparison {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Lines => "Line comparison",
            Self::Syntax => "Syntax comparison",
            Self::NoSyntaxChanges => "No syntax changes",
            Self::Text => "Word comparison",
            Self::SyntaxErrors => "Word comparison: incomplete syntax",
            Self::Limited => "Line comparison: comparison limit reached",
        }
    }
}

impl Patch {
    pub fn compare_file(&mut self, path: &str, before: &str, after: &str) {
        let Some(start) = self
            .rows
            .iter()
            .position(|row| row.text.as_ref() == path && matches!(row.kind, RowKind::File(_)))
        else {
            return;
        };
        let end = self.rows[start + 1..]
            .iter()
            .position(|row| matches!(row.kind, RowKind::File(_)))
            .map_or(self.rows.len(), |ix| start + 1 + ix);
        let sources = [before, after];
        let lines = sources.map(|source| {
            source
                .split_inclusive('\n')
                .scan(0, |offset, line| {
                    let range = *offset..*offset + line.len();
                    *offset = range.end;
                    Some(range)
                })
                .collect::<Vec<_>>()
        });
        for row in &self.rows[start + 1..end] {
            let side = match row.kind {
                RowKind::Removed => 0,
                RowKind::Added => 1,
                _ => continue,
            };
            let number = if side == 0 {
                row.old_line
            } else {
                row.new_line
            };
            let source = number
                .and_then(|number| lines[side].get(number.saturating_sub(1) as usize))
                .map(|range| &sources[side][range.clone()]);
            if source.is_none_or(|source| {
                source.trim_end_matches(['\n', '\r']).replace('\t', "    ") != row.text.as_ref()
            }) {
                return;
            }
        }
        let deadline = Instant::now() + Duration::from_millis(500);
        let old_text = Text::lines(before);
        let new_text = Text::lines(after);
        let mut differ = Differ::new().stop_when(move || Instant::now() >= deadline);
        let mut emphasis: [Vec<Range<usize>>; 2] = Default::default();
        let mut comparison = Comparison::Text;
        let language =
            Language::from_path(path).filter(|_| before.len() + after.len() <= 128 * 1024);
        if let Some(language) = language {
            differ = differ.syntax(language);
        }
        let initial_lines = differ.diff_lines(before.as_bytes(), after.as_bytes());
        if initial_lines.is_coarse() || Instant::now() >= deadline {
            if let RowKind::File(file) = &mut self.rows[start].kind {
                file.comparison = Comparison::Limited;
            }
            return;
        }
        let structural = language
            .and_then(|language| Structural::parse(language, before.as_bytes(), after.as_bytes()));
        let line_diff = match structural {
            Some(structural) if !structural.has_errors() => {
                emphasis[0].extend(
                    structural
                        .novel(Side::Before)
                        .map(|range| range.start..range.end),
                );
                emphasis[0].extend(
                    structural
                        .moved(Side::Before)
                        .map(|range| range.start..range.end),
                );
                emphasis[1].extend(
                    structural
                        .novel(Side::After)
                        .map(|range| range.start..range.end),
                );
                emphasis[1].extend(
                    structural
                        .moved(Side::After)
                        .map(|range| range.start..range.end),
                );
                comparison = if emphasis.iter().all(Vec::is_empty) {
                    Comparison::NoSyntaxChanges
                } else {
                    Comparison::Syntax
                };
                structural.lines()
            }
            other => {
                if other.is_some() {
                    comparison = Comparison::SyntaxErrors;
                }
                let diff = initial_lines;
                for part in diff
                    .on(&old_text, &new_text)
                    .parts()
                    .filter(|part| part.is_changed())
                {
                    let refined = part.refine(Words);
                    for (side, target) in [(Side::Before, 0), (Side::After, 1)] {
                        emphasis[target].extend(
                            refined
                                .view()
                                .changed(side)
                                .map(|range| range.start..range.end),
                        );
                    }
                }
                diff
            }
        };
        if line_diff.is_coarse() || Instant::now() >= deadline {
            if let RowKind::File(file) = &mut self.rows[start].kind {
                file.comparison = Comparison::Limited;
            }
            return;
        }
        for ranges in &mut emphasis {
            ranges.sort_by_key(|range| range.start);
        }
        for row in &mut self.rows[start + 1..end] {
            let side = match row.kind {
                RowKind::Removed => 0,
                RowKind::Added => 1,
                _ => continue,
            };
            let number = if side == 0 {
                row.old_line
            } else {
                row.new_line
            };
            let Some(line) =
                number.and_then(|number| lines[side].get(number.saturating_sub(1) as usize))
            else {
                continue;
            };
            let text = sources[side][line.clone()].trim_end_matches(['\n', '\r']);
            let first = emphasis[side].partition_point(|range| range.end <= line.start);
            row.emphasis = emphasis[side][first..]
                .iter()
                .take_while(|range| range.start < line.end)
                .filter_map(|range| {
                    let start = range
                        .start
                        .max(line.start)
                        .saturating_sub(line.start)
                        .min(text.len());
                    let end = range
                        .end
                        .min(line.end)
                        .saturating_sub(line.start)
                        .min(text.len());
                    (start < end && text.is_char_boundary(start) && text.is_char_boundary(end))
                        .then(|| {
                            let expanded = |offset| {
                                text[..offset].len()
                                    + text[..offset].bytes().filter(|byte| *byte == b'\t').count()
                                        * 3
                            };
                            expanded(start)..expanded(end)
                        })
                })
                .collect();
        }
        if let RowKind::File(file) = &mut self.rows[start].kind {
            file.comparison = comparison;
        }
        let pairs = line_diff
            .on(&old_text, &new_text)
            .rows()
            .filter_map(|row| {
                let tokens = row.tokens();
                (!tokens.before.is_empty() && !tokens.after.is_empty()).then_some((
                    tokens.before.start as u32 + 1,
                    tokens.after.start as u32 + 1,
                ))
            })
            .collect::<BTreeMap<_, _>>();
        self.align_file(start, end, &pairs);
    }

    fn align_file(&mut self, start: usize, end: usize, pairs: &BTreeMap<u32, u32>) {
        let mut replacement = Vec::new();
        let mut ix = start;
        while ix < end {
            if matches!(self.rows[ix].kind, RowKind::Removed | RowKind::Added) {
                let from = ix;
                while ix < end && matches!(self.rows[ix].kind, RowKind::Removed | RowKind::Added) {
                    ix += 1;
                }
                let old: Vec<_> = (from..ix)
                    .filter(|ix| self.rows[*ix].kind == RowKind::Removed)
                    .collect();
                let new: Vec<_> = (from..ix)
                    .filter(|ix| self.rows[*ix].kind == RowKind::Added)
                    .collect();
                let mut next = 0;
                for old in old {
                    let paired = self.rows[old]
                        .old_line
                        .and_then(|line| pairs.get(&line))
                        .and_then(|line| {
                            new[next..]
                                .iter()
                                .position(|ix| self.rows[*ix].new_line == Some(*line))
                        })
                        .map(|offset| next + offset);
                    if let Some(paired) = paired {
                        for new in &new[next..paired] {
                            replacement.push(SplitRow::Pair {
                                old: None,
                                new: Some(*new),
                            });
                        }
                        replacement.push(SplitRow::Pair {
                            old: Some(old),
                            new: Some(new[paired]),
                        });
                        next = paired + 1;
                    } else {
                        replacement.push(SplitRow::Pair {
                            old: Some(old),
                            new: None,
                        });
                    }
                }
                for new in &new[next..] {
                    replacement.push(SplitRow::Pair {
                        old: None,
                        new: Some(*new),
                    });
                }
            } else {
                replacement.push(if self.rows[ix].kind == RowKind::Context {
                    SplitRow::Pair {
                        old: Some(ix),
                        new: Some(ix),
                    }
                } else {
                    SplitRow::Full(ix)
                });
                ix += 1;
            }
        }
        let from = self
            .split
            .iter()
            .position(|row| row.first() == start)
            .unwrap_or(0);
        let to = self.split[from..]
            .iter()
            .position(|row| row.first() >= end)
            .map_or(self.split.len(), |ix| from + ix);
        self.split.splice(from..to, replacement);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syntax_emphasis_follows_wrappers_without_highlighting_unchanged_content() {
        let before = "fn f() { call(value); }\n";
        let after = "fn f() { call(Some(value)); }\n";
        let mut patch = crate::parse(&format!(
            "diff --git a/a.rs b/a.rs\n@@ -1 +1 @@\n-{before}+{after}"
        ));
        patch.compare_file("a.rs", before, after);
        assert!(
            matches!(&patch.rows[0].kind, RowKind::File(file) if file.comparison == Comparison::Syntax)
        );
        let row = patch
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Added)
            .unwrap();
        let highlighted: String = row
            .emphasis
            .iter()
            .map(|range| &row.text[range.clone()])
            .collect();
        assert!(highlighted.contains("Some"), "{highlighted}");
        assert!(!highlighted.contains("value"), "{highlighted}");
    }

    #[test]
    fn formatting_stays_visible_without_syntax_emphasis_and_retains_git_counts() {
        let before = "fn f() {\n    call();\n}\n";
        let after = "fn f() {\n        call();\n}\n";
        let mut patch = crate::parse(
            "diff --git a/a.rs b/a.rs\n@@ -1,3 +1,3 @@\n fn f() {\n-    call();\n+        call();\n }\n",
        );
        patch.compare_file("a.rs", before, after);
        assert!(
            matches!(&patch.rows[0].kind, RowKind::File(file) if file.comparison == Comparison::NoSyntaxChanges && file.additions == 1 && file.deletions == 1)
        );
        assert!(patch.rows.iter().all(|row| row.emphasis.is_empty()));
        assert!(patch.rows.iter().any(|row| row.kind == RowKind::Added));
    }

    #[test]
    fn text_emphasis_handles_tabs_unicode_and_incomplete_syntax() {
        for path in ["a.txt", "a.rs"] {
            let before = "\tlet café = old\n";
            let after = "\tlet café = new\n";
            let mut patch = crate::parse(&format!(
                "diff --git a/{path} b/{path}\n@@ -1 +1 @@\n-{before}+{after}"
            ));
            patch.compare_file(path, before, after);
            let row = patch
                .rows
                .iter()
                .find(|row| row.kind == RowKind::Added)
                .unwrap();
            assert!(
                row.emphasis
                    .iter()
                    .any(|range| row.text[range.clone()].contains("new"))
            );
            assert!(
                row.emphasis
                    .iter()
                    .all(|range| row.text.is_char_boundary(range.start)
                        && row.text.is_char_boundary(range.end))
            );
        }
    }

    #[test]
    fn line_pairing_matches_edits_and_keeps_unrelated_insertions_separate() {
        let before = "let first = 1;\nlet last = 2;\n";
        let after = "unrelated();\nlet first = 3;\nlet last = 4;\n";
        let text = "diff --git a/a.txt b/a.txt\n@@ -1,2 +1,3 @@\n-let first = 1;\n-let last = 2;\n+unrelated();\n+let first = 3;\n+let last = 4;\n";
        let raw = crate::parse(text);
        let mut patch = raw.clone();
        patch.compare_file("a.txt", before, after);
        assert!(patch.valid_presentation_of(&raw));
        assert!(patch.split.contains(&SplitRow::Pair {
            old: Some(2),
            new: Some(5)
        }));
        assert!(patch.split.contains(&SplitRow::Pair {
            old: None,
            new: Some(4)
        }));
    }

    #[test]
    fn a_source_that_changed_during_collection_leaves_the_raw_comparison_intact() {
        let mut patch = crate::parse("diff --git a/a.rs b/a.rs\n@@ -1 +1 @@\n-old\n+new\n");
        let raw = patch.clone();
        patch.compare_file("a.rs", "old\n", "something else\n");
        assert_eq!(patch, raw);
    }

    #[test]
    fn malformed_remote_ranges_and_missing_rows_are_rejected() {
        let raw = crate::parse("diff --git a/a b/a\n@@ -1 +1 @@\n-é\n+ø\n");
        let mut invalid = raw.clone();
        invalid.rows[2].emphasis = std::iter::once(0..1).collect();
        assert!(!invalid.valid_presentation_of(&raw));
        let mut invalid = raw.clone();
        invalid.split.pop();
        assert!(!invalid.valid_presentation_of(&raw));
        let mut invalid = raw.clone();
        invalid.split.push(SplitRow::Full(usize::MAX));
        assert!(!invalid.valid_presentation_of(&raw));
        assert!(raw.valid_presentation_of(&raw));
    }
}
