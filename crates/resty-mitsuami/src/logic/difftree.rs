//! A diff's flat list of paths as folders to walk through (`src/lib/difftree.ts`).

use std::collections::BTreeMap;

use resty_core::types::DiffEntry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Change {
    Added,
    Removed,
    Modified,
    /// A folder whose contents changed in more than one way.
    Mixed,
}

impl Change {
    fn of(entry: &DiffEntry) -> Change {
        match entry.change.as_str() {
            "added" => Change::Added,
            "removed" => Change::Removed,
            _ => Change::Modified,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Change::Added => "+ added",
            Change::Removed => "− removed",
            Change::Modified => "~ modified",
            Change::Mixed => "± mixed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub change: Change,
}

fn segments(path: &str) -> Vec<&str> {
    path.split('/').filter(|s| !s.is_empty()).collect()
}

/// What's directly inside `folder` ("" is the root): folders first, then by name.
pub fn children(entries: &[DiffEntry], folder: &str) -> Vec<Node> {
    let folder = segments(folder);
    let depth = folder.len();
    let mut nodes: BTreeMap<&str, Node> = BTreeMap::new();
    for entry in entries {
        let path = segments(&entry.path);
        if path.len() <= depth || path[..depth] != folder[..] {
            continue;
        }
        let (change, deeper) = (Change::of(entry), path.len() > depth + 1);
        nodes
            .entry(path[depth])
            .and_modify(|n| {
                n.is_dir |= deeper;
                if n.change != change {
                    n.change = Change::Mixed;
                }
            })
            .or_insert_with(|| Node {
                name: path[depth].to_owned(),
                path: format!("/{}", path[..=depth].join("/")),
                is_dir: deeper,
                change,
            });
    }
    let mut nodes: Vec<Node> = nodes.into_values().collect();
    nodes.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| super::plan::compare_names(&a.name, &b.name)));
    nodes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(list: &[(&str, &str)]) -> Vec<DiffEntry> {
        list.iter().map(|(path, change)| DiffEntry { path: (*path).into(), change: (*change).into() }).collect()
    }

    #[test]
    fn groups_by_the_next_segment_folders_first() {
        let e = entries(&[("/z.txt", "added"), ("/docs/a.txt", "added"), ("/docs/b/c.txt", "removed")]);
        let root = children(&e, "");
        assert_eq!(root.iter().map(|n| (n.name.as_str(), n.is_dir)).collect::<Vec<_>>(), [("docs", true), ("z.txt", false)]);
        assert_eq!(root[0].change, Change::Mixed);
        let docs = children(&e, "/docs");
        assert_eq!(docs.iter().map(|n| n.path.as_str()).collect::<Vec<_>>(), ["/docs/b", "/docs/a.txt"]);
        assert_eq!(docs[0].change, Change::Removed);
    }

    #[test]
    fn a_name_that_only_starts_the_same_is_another_folder() {
        let e = entries(&[("/doc/a", "added"), ("/docs/b", "added")]);
        assert_eq!(children(&e, "/doc").len(), 1);
        assert!(children(&e, "/nothing").is_empty());
    }
}
