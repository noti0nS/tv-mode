//! What Bigger Picture says, in the language of the person reading it. The English sentence is the key:
//! `lang/<code>.json` holds the same sentence in another language, and one that is missing there
//! is said in English. To add a language, add its file and a line in `LANGUAGES`.
//!
//! Sentences with something filled in name it in braces, as in `tf("{name} is out.", ...)`.
use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::core::PWSTR;

pub struct Language {
    /// What `settings.json` calls it.
    pub code: &'static str,
    /// What it calls itself.
    pub name: &'static str,
    text: &'static str,
}

macro_rules! language {
    ($code:literal, $name:literal) => {
        Language { code: $code, name: $name, text: include_str!(concat!("../lang/", $code, ".json")) }
    };
}

/// English comes first: it is what the program is written in.
pub const LANGUAGES: [Language; 12] = [
    Language { code: "en", name: "English", text: "{}" },
    language!("pt-BR", "Português (Brasil)"),
    language!("es", "Español"),
    language!("fr", "Français"),
    language!("de", "Deutsch"),
    language!("it", "Italiano"),
    language!("pl", "Polski"),
    language!("tr", "Türkçe"),
    language!("ru", "Русский"),
    language!("ja", "日本語"),
    language!("ko", "한국어"),
    language!("zh-CN", "简体中文"),
];

/// In `settings.json`: as Windows is set.
pub const SYSTEM: &str = "System";

static TABLES: LazyLock<Vec<HashMap<String, String>>> =
    LazyLock::new(|| LANGUAGES.iter().map(|l| serde_json::from_str(l.text).unwrap_or_default()).collect());

/// English until `choose` is called, so tests read as they are written.
static NOW: AtomicUsize = AtomicUsize::new(0);
/// Set by `--lang`, to look at a language whatever the settings say.
static FORCED: AtomicUsize = AtomicUsize::new(usize::MAX);

/// Which of `LANGUAGES` suits a Windows language name such as `pt-PT` or `zh-Hans-SG`.
fn matching(tag: &str) -> Option<usize> {
    let exact = LANGUAGES.iter().position(|l| l.code.eq_ignore_ascii_case(tag));
    exact.or_else(|| {
        let mut parts = tag.split(['-', '_']);
        let main = parts.next().unwrap_or_default().to_ascii_lowercase();
        // Traditional Chinese is not the simplified one in other clothes: better English.
        if main == "zh" && parts.any(|p| ["Hant", "TW", "HK", "MO"].iter().any(|t| p.eq_ignore_ascii_case(t))) {
            return None;
        }
        LANGUAGES.iter().position(|l| l.code.split('-').next() == Some(main.as_str()))
    })
}

/// The language Windows shows its own menus in.
fn of_windows() -> usize {
    static FOUND: LazyLock<usize> = LazyLock::new(|| {
        let mut names = [0u16; 512];
        let (mut count, mut len) = (0, names.len() as u32);
        if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(names.as_mut_ptr())), &mut len) }.is_err() {
            return 0;
        }
        // A list of names, each ending in a zero: the first one that we have.
        let all = String::from_utf16_lossy(&names[..(len as usize).min(names.len())]);
        for tag in all.split('\0').filter(|t| !t.is_empty()) {
            if tag.starts_with("en") {
                return 0;
            }
            if let Some(i) = matching(tag) {
                return i;
            }
        }
        0
    });
    *FOUND
}

/// What a `language` in `settings.json` means. One that is not known follows Windows.
fn index(chosen: &str) -> usize {
    LANGUAGES.iter().position(|l| l.code.eq_ignore_ascii_case(chosen)).unwrap_or_else(of_windows)
}

/// Speaks this language from now on.
pub fn choose(chosen: &str) {
    let forced = FORCED.load(Relaxed);
    NOW.store(if forced < LANGUAGES.len() { forced } else { index(chosen) }, Relaxed);
}

/// Keeps to one language until the program ends. False: there is none by that code.
pub fn force(code: &str) -> bool {
    let Some(i) = matching(code) else { return false };
    FORCED.store(i, Relaxed);
    NOW.store(i, Relaxed);
    true
}

/// The code of the language being spoken, such as `pt-BR`.
pub fn code() -> &'static str {
    LANGUAGES[NOW.load(Relaxed)].code
}

/// The sentence in the language being spoken.
pub fn t(english: &str) -> &str {
    match TABLES[NOW.load(Relaxed)].get(english) {
        Some(s) if !s.is_empty() => s,
        _ => english,
    }
}

/// The same, with each `{name}` in it filled in.
pub fn tf(english: &str, with: &[(&str, &str)]) -> String {
    fill(t(english), with)
}

fn fill(sentence: &str, with: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(sentence.len());
    let mut rest = sentence;
    // One pass, so what is filled in is never looked into.
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let found = with.iter().find(|(name, _)| rest[1..].strip_prefix(name).is_some_and(|r| r.starts_with('}')));
        match found {
            Some((name, value)) => {
                out.push_str(value);
                rest = &rest[name.len() + 2..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Marks a sentence kept in a constant, to be said later with `t`, so the tests know of it.
#[macro_export]
macro_rules! tn {
    ($english:literal) => {
        $english
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// Every sentence given to `t`, `tf` or `tn!` anywhere in the program.
    fn sentences() -> BTreeSet<String> {
        let mut all = BTreeSet::new();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for file in std::fs::read_dir(src).unwrap().flatten() {
            if file.file_name() == "i18n.rs" {
                continue;
            }
            let code = std::fs::read_to_string(file.path()).unwrap();
            for call in ["t(", "tf(", "tn!("] {
                for (at, _) in code.match_indices(call) {
                    // `text(` and `format(` end in the same letters.
                    if code[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let Some(literal) = code[at + call.len()..].trim_start().strip_prefix('"') else { continue };
                    let mut end = 0;
                    let bytes = literal.as_bytes();
                    while bytes[end] != b'"' {
                        end += if bytes[end] == b'\\' { 2 } else { 1 };
                    }
                    all.insert(serde_json::from_str(&format!("\"{}\"", &literal[..end])).unwrap_or_else(|e| panic!("{}: {e}", &literal[..end])));
                }
            }
        }
        all
    }

    /// The `{name}`s in a sentence.
    fn slots(s: &str) -> Vec<&str> {
        let mut all: Vec<&str> = s.split('{').skip(1).filter_map(|p| p.split_once('}').map(|p| p.0)).collect();
        all.sort_unstable();
        all
    }

    /// `cargo test english_list -- --ignored` writes what there is to translate.
    #[test]
    #[ignore]
    fn english_list() {
        let all: BTreeMap<_, _> = sentences().into_iter().map(|s| (s, "")).collect();
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/target/sentences.json"), serde_json::to_string_pretty(&all).unwrap()).unwrap();
    }

    #[test]
    fn every_language_says_everything() {
        let all = sentences();
        assert!(all.len() > 100, "{all:?}");
        for l in &LANGUAGES[1..] {
            let table: BTreeMap<String, String> = serde_json::from_str(l.text).unwrap_or_else(|e| panic!("{}: {e}", l.code));
            let missing: Vec<_> = all.iter().filter(|s| table.get(*s).is_none_or(|t| t.is_empty())).collect();
            assert!(missing.is_empty(), "{} is missing {missing:#?}", l.code);
            let unused: Vec<_> = table.keys().filter(|k| !all.contains(*k)).collect();
            assert!(unused.is_empty(), "{} has sentences nothing says: {unused:#?}", l.code);
            for (english, said) in &table {
                assert_eq!(slots(english), slots(said), "{}: {english}", l.code);
            }
        }
    }

    #[test]
    fn windows_languages_find_theirs() {
        let code = |tag| matching(tag).map(|i| LANGUAGES[i].code);
        assert_eq!(code("pt-BR"), Some("pt-BR"));
        assert_eq!(code("pt-PT"), Some("pt-BR"));
        assert_eq!(code("es-MX"), Some("es"));
        assert_eq!(code("zh-Hans-SG"), Some("zh-CN"));
        assert_eq!(code("zh-TW"), None);
        assert_eq!(code("nl-NL"), None);
    }

    #[test]
    fn what_is_filled_in_is_left_as_it_is() {
        assert_eq!(fill("{a} and {b}", &[("a", "{b}"), ("b", "2")]), "{b} and 2");
        assert_eq!(fill("{x} {", &[("a", "1")]), "{x} {");
    }
}
