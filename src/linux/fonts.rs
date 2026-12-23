//! Font files for the user's language, found through fontconfig's own
//! program so that no library of it is needed.

use std::path::PathBuf;
use std::process::Command;

use super::logic;

/// Where the fonts are for a system without fontconfig's program.
const FALLBACK: [&str; 6] = [
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/google-noto-sans-cjk-fonts/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
];

/// Languages whose fonts draw the names of devices in them, after the
/// user's own.
const OTHERS: [&str; 4] = ["ko", "ja", "zh-cn", "en"];

/// The files, best first. Those that lack the user's language come only
/// when no other has it.
pub fn files() -> Vec<PathBuf> {
    let locale = logic::locale(|name| std::env::var(name).ok());
    let own = language(&locale);
    let mut found: Vec<PathBuf> = Vec::new();
    for language in std::iter::once(own).chain(OTHERS) {
        let file = matching(language).filter(|file| !found.contains(file));
        found.extend(file);
    }
    for file in FALLBACK.map(PathBuf::from) {
        if !found.contains(&file) && file.exists() {
            found.push(file);
        }
    }
    found
}

/// The name fontconfig has for the language the program talks in.
fn language(locale: &str) -> &'static str {
    match logic::langid(locale) {
        0x0412 => "ko",
        0x0411 => "ja",
        0x0804 => "zh-cn",
        _ => "en",
    }
}

/// The desktop's sans-serif font for a language, None without one that has
/// its letters.
fn matching(language: &str) -> Option<PathBuf> {
    let pattern = format!("sans-serif:lang={language}:weight=regular");
    let output = Command::new("fc-match").args(["-f", "%{file}\n%{lang}", &pattern]).output().ok()?;
    parse(&String::from_utf8_lossy(&output.stdout), language)
}

fn parse(output: &str, language: &str) -> Option<PathBuf> {
    let (file, languages) = output.split_once('\n')?;
    let has = languages.split('|').any(|l| l.eq_ignore_ascii_case(language));
    // egui reads no bitmap or Type 1 fonts.
    let kind = [".ttf", ".otf", ".ttc", ".otc"].iter().any(|e| file.to_ascii_lowercase().ends_with(e));
    (has && kind).then(|| file.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_a_font_that_has_the_language() {
        let file = |text, language| parse(text, language).map(|p| p.display().to_string());
        assert_eq!(file("/f/a.ttc\nen|ja|ko|zh-cn", "ko").as_deref(), Some("/f/a.ttc"));
        assert_eq!(file("/f/a.ttf\nen|fr", "ko"), None);
        assert_eq!(file("/f/a.pfb\nen", "en"), None);
        assert_eq!(file("", "en"), None);
    }

    #[test]
    fn languages() {
        assert_eq!(language("ko_KR.UTF-8"), "ko");
        assert_eq!(language("zh_TW"), "zh-cn");
        assert_eq!(language("de_DE.UTF-8"), "en");
    }
}
