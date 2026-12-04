//! Drops transcription output that is not speech in the configured language: empty or
//! punctuation-only text, and text written mostly in another script (the usual shape of a
//! recogniser hallucination on near-silence, e.g. Hangul or Cyrillic output for `en`).

#[derive(Clone, Copy, PartialEq, Eq)]
enum Script {
    Latin,
    Cyrillic,
    Greek,
    Arabic,
    Hebrew,
    Devanagari,
    Thai,
    Hangul,
    Kana,
    Han,
    Other,
}

fn script_of(c: char) -> Script {
    match c as u32 {
        0x41..=0x24F | 0x1E00..=0x1EFF => Script::Latin,
        0x370..=0x3FF | 0x1F00..=0x1FFF => Script::Greek,
        0x400..=0x52F => Script::Cyrillic,
        0x590..=0x5FF => Script::Hebrew,
        0x600..=0x6FF | 0x750..=0x77F => Script::Arabic,
        0x900..=0x97F => Script::Devanagari,
        0xE00..=0xE7F => Script::Thai,
        0x3040..=0x30FF => Script::Kana,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF => Script::Han,
        0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => Script::Hangul,
        _ => Script::Other,
    }
}

/// Scripts the language is normally written in; `None` = unknown language, no script check.
fn expected(language: &str) -> Option<&'static [Script]> {
    // An empty language means auto-detect: any script is plausible.
    let lang = language.trim().to_ascii_lowercase();
    let primary = lang.split(['-', '_']).next().unwrap_or("");
    Some(match primary {
        "ru" | "uk" | "bg" | "sr" | "be" | "mk" => &[Script::Cyrillic, Script::Latin],
        "el" => &[Script::Greek, Script::Latin],
        "ar" | "fa" | "ur" => &[Script::Arabic, Script::Latin],
        "he" => &[Script::Hebrew, Script::Latin],
        "hi" | "mr" | "ne" => &[Script::Devanagari, Script::Latin],
        "th" => &[Script::Thai, Script::Latin],
        "ko" => &[Script::Hangul, Script::Han, Script::Latin],
        "ja" => &[Script::Kana, Script::Han, Script::Latin],
        "zh" => &[Script::Han, Script::Latin],
        // Latin-script languages (en, de, fr, es, pt, it, nl, pl, tr, vi, id, ...): a few foreign
        // words are fine, so only a majority in another script is rejected.
        "en" | "de" | "fr" | "es" | "pt" | "it" | "nl" | "pl" | "tr" | "sv" | "da" | "no"
        | "nb" | "fi" | "cs" | "ro" | "hu" | "id" | "ms" | "vi" | "ca" | "hr" | "sk" | "sl" => {
            &[Script::Latin]
        }
        _ => return None,
    })
}

/// True when `text` should not become a caption for `language`.
pub fn is_noise(text: &str, language: &str) -> bool {
    let mut letters = 0usize;
    let mut foreign = 0usize;
    let allowed = expected(language);
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        letters += 1;
        if let Some(allowed) = allowed {
            let s = script_of(c);
            if s != Script::Other && !allowed.contains(&s) {
                foreign += 1;
            }
        }
    }
    if letters == 0 {
        // No letters: reject unless it carries digits ("42").
        return !text.chars().any(|c| c.is_numeric());
    }
    foreign * 2 > letters
}

#[cfg(test)]
mod tests {
    use super::is_noise;

    #[test]
    fn rejects_empty_punctuation_and_foreign_script() {
        for t in [
            "",
            "  ",
            ".",
            "...",
            "?!",
            "-",
            "말했다",
            "와",
            "Спасибо за просмотр",
            "ありがとう",
            "谢谢",
        ] {
            assert!(is_noise(t, "en"), "{t:?}");
        }
        assert!(is_noise("你好", "ru"));
        assert!(!is_noise("你好", "ko"), "Han is allowed for Korean");
    }

    #[test]
    fn keeps_real_speech() {
        for t in [
            "Tell me about yourself.",
            "42",
            "Why café?",
            "Use the Straße lookup",
            "Walk me through 北京 traffic",
        ] {
            assert!(!is_noise(t, "en"), "{t:?}");
        }
        assert!(!is_noise("Привет, мир", "ru"));
        assert!(!is_noise("안녕하세요", "ko"));
        assert!(
            !is_noise("anything", "xx"),
            "unknown language: no script check"
        );
        assert!(!is_noise("안녕", ""), "empty language = auto-detect");
    }
}
