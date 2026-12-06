//! The notes store's shared read side: per-repo note folders under the store
//! root (default `~/notes`), sanitized names, capped content search.
//! warp-notes rides this for its page search and name sanitizing, and
//! warp-station-core for its global search over the same on-disk format —
//! the two copies had drifted into identical files with identical tests.
//! Tree loading, CRUD and the markdown editing ops stay app-side (warp-notes).

use std::path::{Path, PathBuf};

const SEARCH_CONTENT_CAP_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct NotesSearchHit {
    pub path: PathBuf,
    pub title: String,
    pub relative: String,
    pub excerpt: String,
}

/// The store root for a configured path: the setting when set, the app's
/// default otherwise (`~/notes`).
pub fn resolve_store_root(configured: &str, default_root: &Path) -> PathBuf {
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        default_root.to_path_buf()
    } else {
        PathBuf::from(trimmed)
    }
}

/// The store subfolder that groups one folder per repository. Repo notes live
/// under it, so a store that doubles as a user folder (an Obsidian vault, for
/// one) keeps its own top-level folders free for notes that belong to no repo.
pub const PROJECTS_DIR: &str = "projects";

/// One repository's notes folder: `<store_root>/projects/<sanitized repo name>`.
pub fn repo_notes_root(store_root: &Path, repo_name: &str) -> PathBuf {
    store_root.join(PROJECTS_DIR).join(folder_for(repo_name))
}

/// The one folder name a repository gets inside `projects/`.
///
/// The sanitised name is the folder for every repository that has one, so the
/// folders users already have keep their names. A name the sanitiser turns
/// into pure punctuation (`???` and `///` both become `---`) carries no
/// identity, and two such repositories would share one folder; those get a
/// stable hash of the original name instead. Nothing moves: a real repository
/// name always keeps at least one alphanumeric character.
fn folder_for(repo_name: &str) -> String {
    match sanitize_entry_name(repo_name, false) {
        Some(cleaned) if cleaned.chars().any(char::is_alphanumeric) => cleaned,
        _ => format!("repo-{:016x}", fnv1a(repo_name)),
    }
}

/// FNV-1a, 64-bit: a stable name hash for a folder whose repository name
/// sanitises to nothing. `DefaultHasher` is not guaranteed stable across
/// releases, and this value is a directory on the user's disk.
fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Path-name sanitizer: invalid filename chars and separators become '-',
/// edges trimmed; `None` when nothing survives.
pub fn sanitize_entry_name(name: &str, enforce_markdown_extension: bool) -> Option<String> {
    let mut cleaned: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'..='\u{1f}' => '-',
            other => other,
        })
        .collect();
    cleaned = cleaned.trim_matches([' ', '.']).to_string();
    if cleaned.is_empty() {
        return None;
    }
    if enforce_markdown_extension && !cleaned.to_lowercase().ends_with(".md") {
        cleaned.push_str(".md");
    }
    Some(cleaned)
}

/// The search scans a small per-repo file budget (the notes page uses 2000,
/// the global search 40 per repo); `file_cap` is the number of files the walk
/// visits at most. The budget counts scanned files, not hits: a term that
/// rarely matches must not content-read the whole folder to prove it.
pub fn search_capped(repo_notes_root: &Path, term: &str, file_cap: usize) -> Vec<NotesSearchHit> {
    if !repo_notes_root.is_dir() || term.trim().is_empty() {
        return Vec::new();
    }
    let term = term.trim();
    let mut hits = Vec::new();
    for path in enumerate_note_files(repo_notes_root, file_cap) {
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let name_match = file_name.to_lowercase().contains(&term.to_lowercase());
        // A hit has to say where its term is. A name match has no body hit to
        // show, so it keeps an empty excerpt — filling it from the note's first
        // content line would print a line that never contains the term the
        // user searched for.
        let excerpt = if name_match {
            String::new()
        } else {
            match read_excerpt(&path, term) {
                Some(e) => e,
                None => continue,
            }
        };
        let relative = path
            .strip_prefix(repo_notes_root)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        hits.push(NotesSearchHit {
            title: file_name
                .trim_end_matches(".md")
                .trim_end_matches(".MD")
                .to_string(),
            excerpt,
            path,
            relative,
        });
    }
    hits
}

/// The note files under `root` in walk order, at most `limit` of them: the
/// search budget bounds the walk itself, so a large folder is not materialised
/// to be mostly ignored.
fn enumerate_note_files(root: &Path, limit: usize) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut queue = std::collections::VecDeque::new();
    queue.push_back(root.to_path_buf());
    while let Some(current) = queue.pop_front() {
        if files.len() >= limit {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            if files.len() >= limit {
                break;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            match entry.file_type() {
                Ok(t) if t.is_dir() => {
                    if !name.starts_with('.') {
                        queue.push_back(entry.path());
                    }
                }
                Ok(_) if name.to_lowercase().ends_with(".md") => files.push(entry.path()),
                _ => {}
            }
        }
    }
    files
}

fn read_excerpt(path: &Path, term: &str) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > SEARCH_CONTENT_CAP_BYTES {
        return None;
    }
    let content = std::fs::read_to_string(path).ok()?;
    for raw_line in content.lines() {
        let line: String = raw_line.split_whitespace().collect::<Vec<_>>().join(" ");
        let Some(index) = line.to_lowercase().find(&term.to_lowercase()) else {
            continue;
        };
        // the offset was found in the lowercased copy, whose byte length can
        // differ (İ U+0130 lowercases to 3 bytes) and even exceed the original
        // line — clamp it, then walk back onto the original line's char
        // boundaries before slicing (see code_search::excerpt_around for the
        // same pattern)
        let mut start = index.saturating_sub(40).min(line.len());
        while start > 0 && !line.is_char_boundary(start) {
            start -= 1;
        }
        let mut end = (start + 160).min(line.len());
        while end < line.len() && !line.is_char_boundary(end) {
            end += 1;
        }
        let mut excerpt = String::new();
        if start > 0 {
            excerpt.push('…');
        }
        excerpt.push_str(&line[start..end]);
        if end < line.len() {
            excerpt.push('…');
        }
        return Some(excerpt);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_replaces_invalid_and_enforces_md() {
        assert_eq!(
            sanitize_entry_name("a/b\\c:d", false).as_deref(),
            Some("a-b-c-d")
        );
        assert_eq!(
            sanitize_entry_name("  ..note.. ", false).as_deref(),
            Some("note")
        );
        assert_eq!(sanitize_entry_name("   ", false), None);
        assert_eq!(
            sanitize_entry_name("todo", true).as_deref(),
            Some("todo.md")
        );
        assert_eq!(
            sanitize_entry_name("TODO.MD", true).as_deref(),
            Some("TODO.MD")
        );
    }

    #[test]
    fn search_scans_the_repo_folder() {
        let tmp = std::env::temp_dir().join(format!("dt-notes-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("My Repo");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("alpha.md"), "# Title\n\nhello needle here\n").unwrap();
        std::fs::write(root.join("sub/beta.md"), "nothing relevant\n").unwrap();
        std::fs::write(root.join(".hidden.md"), "needle").unwrap();

        // hidden FILES match by name (only dot-DIRECTORIES are skipped)
        let hits = search_capped(&root, "needle", 40);
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().any(|h| h.excerpt.contains("needle")));
        assert!(hits.iter().all(|h| h.path.starts_with(&root)));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_file_budget_counts_scanned_files_not_hits() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("sub")).unwrap();
        // the walk visits the root's own file before it descends, so a budget
        // of one is spent on the non-match and the note under sub/ is never
        // read — the old hit-counted budget read both and found the needle
        std::fs::write(root.join("plain.md"), "nothing here\n").unwrap();
        std::fs::write(root.join("sub/note.md"), "a needle in the body\n").unwrap();

        assert!(search_capped(root, "needle", 1).is_empty());

        // the same folder with the normal budget still finds the note
        let hits = search_capped(root, "needle", 40);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].excerpt.contains("needle"));
    }

    #[test]
    fn the_walk_stops_at_the_budget() {
        let tmp = tempfile::tempdir().unwrap();
        for index in 0..10 {
            std::fs::write(tmp.path().join(format!("note-{index}.md")), "body\n").unwrap();
        }
        assert_eq!(enumerate_note_files(tmp.path(), 3).len(), 3);
        assert_eq!(enumerate_note_files(tmp.path(), 40).len(), 10);
    }

    #[test]
    fn excerpt_stays_on_char_boundaries_when_the_lowercase_is_longer() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("wide.md");
        let line = format!("{} needle", '\u{130}'.to_string().repeat(50));
        std::fs::write(&path, line).unwrap();

        // every İ lowercases to three bytes, so the match offset lands past the
        // end of the original line: the walk must clamp instead of running on
        let excerpt = read_excerpt(&path, "needle").expect("the term is in the file");
        assert!(excerpt.starts_with('…'), "{excerpt}");
    }

    #[test]
    fn resolve_store_root_prefers_the_setting() {
        let default = Path::new("/home/e/.warp/notes");
        assert_eq!(
            resolve_store_root("  ", default),
            PathBuf::from("/home/e/.warp/notes")
        );
        assert_eq!(
            resolve_store_root(" /mnt/notes ", default),
            PathBuf::from("/mnt/notes")
        );
    }

    #[test]
    fn repo_folders_sit_under_projects() {
        let root = Path::new("/home/e/notes");
        assert_eq!(
            repo_notes_root(root, "warp-suite"),
            PathBuf::from("/home/e/notes/projects/warp-suite")
        );
        // the name still goes through the sanitizer
        assert_eq!(
            repo_notes_root(root, "a/b"),
            PathBuf::from("/home/e/notes/projects/a-b")
        );
    }

    /// A name that sanitises to nothing must still map one repository to one
    /// folder: a shared fallback put every such repository in the same place.
    #[test]
    fn unsanitizable_repo_names_keep_their_own_folders() {
        let root = Path::new("/store");
        let a = repo_notes_root(root, "???");
        let b = repo_notes_root(root, "///");
        assert_ne!(a, b, "two repositories must not share one notes folder");
        assert_eq!(a, repo_notes_root(root, "???"), "the mapping is stable");
        assert!(
            a.starts_with(root.join(PROJECTS_DIR)),
            "the folder stays under projects/"
        );
    }

    /// A hit whose only match is the file name has no body line to quote: the
    /// excerpt must stay empty rather than print a line without the term.
    #[test]
    fn a_name_only_hit_quotes_no_body_line() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::write(
            root.join("needle-plan.md"),
            "# Quarterly plan\n\nThe body never says the search term.\n",
        )
        .unwrap();

        let hits = search_capped(root, "needle", 40);
        assert_eq!(hits.len(), 1, "the file name matched");
        assert_eq!(
            hits[0].excerpt, "",
            "a name match must not claim a body hit: {:?}",
            hits[0].excerpt
        );
    }
}
