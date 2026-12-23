//! Font files for a language, found through fontconfig's own program so that
//! no library of it is needed.

use std::process::Command;
use std::sync::Mutex;

use crate::lang::Lang;
use crate::ui::FontFile;

/// Where the fonts are for a system without fontconfig's program. The
/// collections hold Japanese, Korean, Simplified and Traditional Chinese in
/// this order.
const COLLECTIONS: [&str; 3] = [
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/google-noto-sans-cjk-fonts/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
];
const LATIN: [&str; 3] = [
    "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
];

/// Languages whose fonts draw the names of devices in them, after the
/// user's own.
const OTHERS: [Lang; 5] = [Lang::Ko, Lang::Ja, Lang::ZhCn, Lang::ZhTw, Lang::En];

/// The files for `own` and then the other languages, best first. Those that
/// lack the user's language come only when no other has it.
pub fn files(own: Lang) -> Vec<FontFile> {
    let matched = std::iter::once(own).chain(OTHERS).filter_map(matching);
    let known = [own, Lang::Ko, Lang::En].into_iter().flat_map(known).filter(|font| font.path.exists());
    let mut found: Vec<FontFile> = Vec::new();
    for font in matched.chain(known) {
        // The fonts of a collection mostly have the same letters.
        if found.iter().all(|f| f.path != font.path) {
            found.push(font);
        }
    }
    found
}

/// The fonts for one language, best first. Those after the first may not
/// exist.
pub fn of(lang: Lang) -> Vec<FontFile> {
    matching(lang).into_iter().chain(known(lang)).collect()
}

/// Whether no font has the letters of a language. One installed later counts
/// from the next start.
pub fn lacks(lang: Lang) -> bool {
    static KNOWN: Mutex<Vec<(Lang, bool)>> = Mutex::new(Vec::new());
    if !lang.needs_font() {
        return false;
    }
    let mut known = KNOWN.lock().unwrap();
    if let Some(&(_, lacks)) = known.iter().find(|k| k.0 == lang) {
        return lacks;
    }
    let lacks = !of(lang).iter().any(|font| font.path.exists());
    known.push((lang, lacks));
    lacks
}

fn known(lang: Lang) -> Vec<FontFile> {
    let index = match lang {
        Lang::Ja => 0,
        Lang::Ko => 1,
        Lang::ZhCn => 2,
        Lang::ZhTw => 3,
        Lang::En | Lang::De | Lang::Fr | Lang::Es => {
            return LATIN.map(|path| FontFile { path: path.into(), index: 0 }).into();
        }
    };
    COLLECTIONS.map(|path| FontFile { path: path.into(), index }).into()
}

/// The desktop's sans-serif font for a language, None without one that has
/// its letters.
fn matching(lang: Lang) -> Option<FontFile> {
    let language = lang.code().to_ascii_lowercase();
    let pattern = format!("sans-serif:lang={language}:weight=regular");
    let format = "%{file}\n%{index}\n%{lang}";
    let output = Command::new("fc-match").args(["-f", format, &pattern]).output().ok()?;
    parse(&String::from_utf8_lossy(&output.stdout), &language)
}

fn parse(output: &str, language: &str) -> Option<FontFile> {
    let mut lines = output.splitn(3, '\n');
    let (file, index, languages) = (lines.next()?, lines.next()?, lines.next()?);
    let has = languages.split('|').any(|l| l.trim().eq_ignore_ascii_case(language));
    // egui reads no bitmap or Type 1 fonts.
    let kind = [".ttf", ".otf", ".ttc", ".otc"].iter().any(|e| file.to_ascii_lowercase().ends_with(e));
    // Above 16 bits is which instance of a variable font it is.
    let index = index.trim().parse::<u32>().ok()? & 0xffff;
    (has && kind).then(|| FontFile { path: file.into(), index })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_a_font_that_has_the_language() {
        let file = |text, language| parse(text, language).map(|f| (f.path.display().to_string(), f.index));
        assert_eq!(file("/f/a.ttc\n1\nen|ja|ko|zh-cn", "ko"), Some(("/f/a.ttc".into(), 1)));
        assert_eq!(file("/f/a.otf\n262144\nko", "ko"), Some(("/f/a.otf".into(), 0)));
        assert_eq!(file("/f/a.ttc\n196609\nko", "ko"), Some(("/f/a.ttc".into(), 1)));
        assert_eq!(file("/f/a.ttf\n0\nen|fr", "ko"), None);
        assert_eq!(file("/f/a.pfb\n0\nen", "en"), None);
        assert_eq!(file("/f/a.ttf\nx\nen", "en"), None);
        assert_eq!(file("", "en"), None);
    }
}
