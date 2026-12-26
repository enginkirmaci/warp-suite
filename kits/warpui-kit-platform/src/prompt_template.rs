//! File-backed prompt templates shared by the suite's prompt builders: the
//! descriptor every template set is built from, seed-once loading under an
//! app-chosen assistant directory, write/reset/customized helpers, one-pass
//! placeholder filling and the no-tools suffix wand prompts end with.
//!
//! The app owns its template set and its assistant directory; this module
//! never resolves an app path. Warp Station keeps its wand templates and
//! Warp Agent its prompt-optimizer skill, and both call these helpers.

use std::path::{Path, PathBuf};

/// Appended to a filled prompt when the run must answer from the input alone
/// rather than explore the repository. Never part of the stored template body
/// — the files hold the raw template only.
pub const NO_TOOLS_SUFFIX: &str = "\n\nThe input above is complete — do not use any tools; reply with the final answer text directly.";

/// One user-editable prompt template: the overriding file under the assistant
/// folder, the placeholders the builder fills in, and the built-in default
/// body.
#[derive(Clone, Copy, Debug)]
pub struct PromptTemplate {
    pub id: &'static str,
    pub title: &'static str,
    pub file_name: &'static str,
    pub placeholders: &'static [&'static str],
    pub default: &'static str,
}

/// The template registered under `id`, or `None` when the set has no such
/// entry.
pub fn template_by_id<'a>(templates: &'a [PromptTemplate], id: &str) -> Option<&'a PromptTemplate> {
    templates.iter().find(|template| template.id == id)
}

/// The template's file under `dir`; the caller owns the directory choice.
pub fn template_path(dir: &Path, template: &PromptTemplate) -> PathBuf {
    dir.join(template.file_name)
}

/// The stored raw template body; `None` when the file is missing or cannot be
/// read. A missing file is not an error: the caller seeds it on first load.
pub fn read_template(dir: &Path, template: &PromptTemplate) -> Option<String> {
    std::fs::read_to_string(template_path(dir, template)).ok()
}

/// Writes the raw template body (no suffix, no placeholder filling). The
/// assistant directory is created defensively.
pub fn write_template(dir: &Path, template: &PromptTemplate, content: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .and_then(|_| std::fs::write(template_path(dir, template), content))
        .map_err(|err| format!("{err}"))
}

/// Restores the built-in default body.
pub fn reset_template(dir: &Path, template: &PromptTemplate) -> Result<(), String> {
    write_template(dir, template, template.default)
}

/// True when the stored body differs from the built-in default; a missing
/// file is not customized.
pub fn is_customized(dir: &Path, template: &PromptTemplate) -> bool {
    read_template(dir, template).is_some_and(|content| content != template.default)
}

/// The seed-once read behind a prompt builder: the user file when present,
/// else the built-in default written out for next time. Always returns a
/// body; a write failure still yields the default in memory.
pub fn load_template(dir: &Path, template: &PromptTemplate) -> String {
    if let Some(content) = read_template(dir, template) {
        return content;
    }
    let _ = std::fs::create_dir_all(dir);
    if std::fs::write(template_path(dir, template), template.default).is_ok() {
        return template.default.to_string();
    }
    template.default.to_string()
}

/// Fills the template in one pass. A value that itself contains another
/// placeholder (a diff containing `{context}`, say) stays literal because
/// inserted text is never rescanned. An empty placeholder key is ignored
/// rather than matching every position.
pub fn fill_placeholders(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while !rest.is_empty() {
        let next = values
            .iter()
            .filter(|(placeholder, _)| !placeholder.is_empty())
            .filter_map(|(placeholder, value)| {
                rest.find(placeholder)
                    .map(|position| (position, *placeholder, *value))
            })
            .min_by_key(|(position, _, _)| *position);
        match next {
            Some((position, placeholder, value)) => {
                out.push_str(&rest[..position]);
                out.push_str(value);
                rest = &rest[position + placeholder.len()..];
            }
            None => {
                out.push_str(rest);
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEMPLATES: &[PromptTemplate] = &[
        PromptTemplate {
            id: "readme",
            title: "README",
            file_name: "readme.md",
            placeholders: &["{repo_name}", "{file_tree}"],
            default: "default readme {repo_name}",
        },
        PromptTemplate {
            id: "commit-message",
            title: "Commit message",
            file_name: "commit-message.md",
            placeholders: &["{diff}"],
            default: "default commit {diff}",
        },
    ];

    fn template(id: &str) -> &'static PromptTemplate {
        template_by_id(TEMPLATES, id).expect("test template registered")
    }

    #[test]
    fn registry_lookup_finds_known_ids_and_refuses_unknown() {
        assert_eq!(template("readme").title, "README");
        assert_eq!(template("readme").file_name, "readme.md");
        assert!(template_by_id(TEMPLATES, "unknown").is_none());
    }

    #[test]
    fn path_is_under_the_supplied_assistant_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = template_path(dir.path(), template("readme"));
        assert_eq!(path, dir.path().join("readme.md"));
    }

    #[test]
    fn load_seeds_once_and_never_overwrites_an_existing_body() {
        let dir = tempfile::tempdir().expect("tempdir");
        let assistant = dir.path().join("assistant");
        let readme = template("readme");

        // nothing exists yet: the default is returned and written out
        assert_eq!(load_template(&assistant, readme), readme.default);
        assert_eq!(
            std::fs::read_to_string(template_path(&assistant, readme)).expect("seeded"),
            readme.default
        );

        // a second load reads the stored body instead of reseeding
        std::fs::write(template_path(&assistant, readme), "custom {repo_name}").expect("write");
        assert_eq!(load_template(&assistant, readme), "custom {repo_name}");
        assert_eq!(
            std::fs::read_to_string(template_path(&assistant, readme)).expect("stored"),
            "custom {repo_name}"
        );
    }

    #[test]
    fn read_write_reset_round_trip_customization() {
        let dir = tempfile::tempdir().expect("tempdir");
        let readme = template("readme");

        assert!(read_template(dir.path(), readme).is_none());
        assert!(!is_customized(dir.path(), readme));

        write_template(dir.path(), readme, "custom body {repo_name}").expect("write");
        assert_eq!(
            read_template(dir.path(), readme).as_deref(),
            Some("custom body {repo_name}")
        );
        assert!(is_customized(dir.path(), readme));

        reset_template(dir.path(), readme).expect("reset");
        assert_eq!(
            read_template(dir.path(), readme).as_deref(),
            Some(readme.default)
        );
        assert!(!is_customized(dir.path(), readme));
    }

    #[test]
    fn write_creates_a_missing_assistant_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let assistant = dir.path().join("nested").join("assistant");
        let readme = template("readme");
        write_template(&assistant, readme, "body").expect("write");
        assert_eq!(
            std::fs::read_to_string(assistant.join("readme.md")).expect("written"),
            "body"
        );
    }

    #[test]
    fn missing_files_read_as_none_and_are_not_customized() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("does-not-exist");
        for id in ["readme", "commit-message"] {
            let tpl = template(id);
            assert!(read_template(&missing, tpl).is_none());
            assert!(!is_customized(&missing, tpl));
        }
    }

    #[test]
    fn placeholder_fill_is_one_pass() {
        let filled = fill_placeholders(
            "files: {file_list}\ndiff: {diff}\ncontext: {context}",
            &[
                ("{file_list}", "a.rs"),
                ("{diff}", "format!(\"{context}\") // {file_list}"),
                ("{context}", "tone"),
            ],
        );
        assert!(filled.contains("format!(\"{context}\") // {file_list}"));
        assert!(filled.ends_with("context: tone"));
        assert_eq!(filled.matches("tone").count(), 1);
    }

    #[test]
    fn empty_placeholder_keys_are_ignored() {
        let filled = fill_placeholders("a {x} b", &[("", "boom"), ("{x}", "X")]);
        assert_eq!(filled, "a X b");
    }

    #[test]
    fn the_no_tools_suffix_is_the_wand_guard() {
        assert_eq!(
            NO_TOOLS_SUFFIX,
            "\n\nThe input above is complete — do not use any tools; reply with the final answer text directly."
        );
        assert!(NO_TOOLS_SUFFIX.starts_with("\n\n"));
        assert!(NO_TOOLS_SUFFIX.ends_with("directly."));
    }
}
