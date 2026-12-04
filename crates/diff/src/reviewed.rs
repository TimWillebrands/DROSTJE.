use crate::{Patch, Row, RowKind};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct ReviewedFiles(BTreeMap<String, String>);

impl ReviewedFiles {
    pub fn contains(&self, path: &str, fingerprint: &str) -> bool {
        self.0.get(path).is_some_and(|saved| saved == fingerprint)
    }

    pub fn toggle(&mut self, patch: &Patch, path: &str, fingerprint: &str) -> bool {
        if !patch.rows.iter().any(|row| {
            row.text.as_ref() == path
                && matches!(&row.kind, RowKind::File(file) if file.fingerprint.as_deref() == Some(fingerprint))
        }) {
            return false;
        }
        if self.contains(path, fingerprint) {
            self.0.remove(path);
        } else {
            self.0.insert(path.into(), fingerprint.into());
        }
        true
    }

    pub fn reconcile(&mut self, patch: &Patch) -> bool {
        let before = self.0.len();
        let current: BTreeMap<_, _> = patch
            .rows
            .iter()
            .filter_map(|row| match &row.kind {
                RowKind::File(file) => file
                    .fingerprint
                    .as_deref()
                    .map(|fingerprint| (row.text.as_ref(), fingerprint)),
                _ => None,
            })
            .collect();
        self.0.retain(|path, fingerprint| {
            current
                .get(path.as_str())
                .is_some_and(|current| *current == fingerprint)
        });
        self.0.len() != before
    }
}

pub(super) fn fingerprint_files(rows: &mut [Row], text: &str) {
    let mut files: BTreeMap<String, (Sha256, bool)> = BTreeMap::new();
    let sections = text
        .split_inclusive('\n')
        .fold(Vec::<String>::new(), |mut sections, line| {
            if line.starts_with("diff --git ") {
                sections.push(String::new());
            }
            if let Some(section) = sections.last_mut() {
                section.push_str(line);
            }
            sections
        });
    let truncated = text
        .lines()
        .any(|line| line == "Diff truncated at 512 KiB.");
    for (row, section) in rows
        .iter()
        .filter(|row| matches!(row.kind, RowKind::File(_)))
        .zip(sections)
    {
        let (hash, complete) = files
            .entry(row.text.to_string())
            .or_insert_with(|| (Sha256::new(), !truncated));
        hash.update(section.trim_end_matches('\n').as_bytes());
        *complete &= !section.lines().any(|line| {
            !line.starts_with(['+', '-', ' '])
                && (line.contains("content omitted") || line.starts_with("Special untracked file"))
        });
    }
    let fingerprints: BTreeMap<_, _> = files
        .into_iter()
        .map(|(path, (hash, complete))| {
            (
                path,
                complete.then(|| {
                    hash.finalize()
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect()
                }),
            )
        })
        .collect();
    for row in rows {
        if let RowKind::File(file) = &mut row.kind {
            file.fingerprint = fingerprints.get(row.text.as_ref()).cloned().flatten();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(a: &str, b: &str) -> Patch {
        crate::parse(&format!(
            "diff --git a/a b/a\nindex before..{a}\n@@ -1 +1 @@\n-old\n+{a}\ndiff --git a/b b/b\n@@ -1 +1 @@\n-old\n+{b}\n"
        ))
    }

    fn fingerprint(patch: &Patch, path: &str) -> String {
        patch
            .rows
            .iter()
            .find_map(|row| match &row.kind {
                RowKind::File(file) if row.text.as_ref() == path => file.fingerprint.clone(),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn changing_one_file_clears_only_its_review_and_never_resurrects_it() {
        let first = patch("first", "second");
        let mut reviewed = ReviewedFiles::default();
        let a = fingerprint(&first, "a");
        let b = fingerprint(&first, "b");
        assert!(reviewed.toggle(&first, "a", &a));
        assert!(reviewed.toggle(&first, "b", &b));
        assert!(!reviewed.reconcile(&first));
        assert!(reviewed.reconcile(&patch("edited", "second")));
        assert!(!reviewed.contains("a", &a));
        assert!(reviewed.contains("b", &b));
        reviewed.reconcile(&first);
        assert!(!reviewed.contains("a", &a));
        assert!(!reviewed.toggle(&patch("edited", "second"), "a", &a));
    }

    #[test]
    fn review_round_trips_and_can_be_unchecked_or_removed() {
        let patch = patch("first", "second");
        let a = fingerprint(&patch, "a");
        let mut reviewed = ReviewedFiles::default();
        reviewed.toggle(&patch, "a", &a);
        let encoded = serde_json::to_string(&reviewed).unwrap();
        let mut restored: ReviewedFiles = serde_json::from_str(&encoded).unwrap();
        assert!(restored.contains("a", &a));
        restored.toggle(&patch, "a", &a);
        assert!(!restored.contains("a", &a));
        assert!(reviewed.reconcile(&Patch::default()));
        assert!(!reviewed.contains("a", &a));
    }

    #[test]
    fn omitted_and_truncated_files_cannot_be_reviewed() {
        for suffix in [
            "Untracked file is larger than 128 KiB; content omitted.\n",
            "Diff truncated at 512 KiB.\n",
        ] {
            let patch = crate::parse(&format!("diff --git a/a b/a\n{suffix}"));
            assert!(
                matches!(&patch.rows[0].kind, RowKind::File(file) if file.fingerprint.is_none())
            );
        }
    }

    #[test]
    fn adding_another_file_does_not_invalidate_review_of_the_preceding_file() {
        let text = "diff --git a/a b/a\n@@ -1 +1 @@\n-old\n+new\n";
        let first = crate::parse(text);
        let a = fingerprint(&first, "a");
        let mut reviewed = ReviewedFiles::default();
        reviewed.toggle(&first, "a", &a);
        let expanded = crate::parse(&format!(
            "{text}\ndiff --git a/b b/b\nnew file mode 100644\n@@ -0,0 +1 @@\n+other\n"
        ));
        assert!(!reviewed.reconcile(&expanded));
        assert!(reviewed.contains("a", &a));
    }
}
