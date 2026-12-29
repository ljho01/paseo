//! The language the app starts in.

use super::login_shell::Environment;

/// The languages Chromium ships, spelled as its app folders are.
const CHROMIUM_LANGUAGES: &[&str] = &[
    "af", "am", "ar", "bg", "bn", "ca", "cs", "da", "de", "el", "en", "en_GB", "es", "es_419",
    "et", "fa", "fi", "fil", "fr", "gu", "he", "hi", "hr", "hu", "id", "it", "ja", "kn", "ko",
    "lt", "lv", "ml", "mr", "ms", "nb", "nl", "pl", "pt_BR", "pt_PT", "ro", "ru", "sk", "sl", "sr",
    "sv", "sw", "ta", "te", "th", "tr", "uk", "ur", "vi", "zh_CN", "zh_TW",
];

/// The variable ICU reads its default locale from when a user starts the app from Finder, where no
/// locale variable is set. It names the language of messages only, so sorting, numbers and the
/// character set of other programs do not depend on it.
const ICU_VARIABLE: &str = "LC_MESSAGES";

/// Like `navigator.languages`: the app's locale, then the user's languages in their order.
#[cfg(target_os = "macos")]
pub fn languages() -> Vec<String> {
    let mut languages = system_languages();
    languages.insert(0, app_locale(&languages));
    languages.dedup();
    languages
}

#[cfg(not(target_os = "macos"))]
pub fn languages() -> Vec<String> {
    let locale = ["LC_ALL", ICU_VARIABLE, "LANG"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|value| !value.is_empty()))
        .unwrap_or_else(|| "en_US.UTF-8".into());
    let name = locale.split('.').next().unwrap_or_default();
    vec![name.replace('_', "-")]
}

#[cfg(target_os = "macos")]
fn system_languages() -> Vec<String> {
    objc2_foundation::NSLocale::preferredLanguages()
        .iter()
        .map(|language| language.to_string())
        .collect()
}

/// The locale Chromium runs in for a user with these languages, which decides how `Intl` writes
/// times, numbers and lists when the app names no locale.
#[cfg(target_os = "macos")]
fn app_locale(languages: &[String]) -> String {
    use objc2_foundation::{NSArray, NSBundle, NSString};
    let strings = |texts: &mut dyn Iterator<Item = &str>| {
        NSArray::from_retained_slice(&texts.map(NSString::from_str).collect::<Vec<_>>())
    };
    let shipped = strings(&mut CHROMIUM_LANGUAGES.iter().copied());
    let wanted = strings(&mut languages.iter().map(String::as_str));
    let best = NSBundle::preferredLocalizationsFromArray_forPreferences(&shipped, Some(&wanted));
    match best.firstObject().map(|language| language.to_string()) {
        Some(language) if language != "en" => language.replace('_', "-"),
        _ => "en-US".into(),
    }
}

/// Gives ICU its default locale. Call it before the engine starts, while no other thread runs.
#[cfg(target_os = "macos")]
pub fn set_icu_default() {
    let inherited = std::env::var(ICU_VARIABLE).ok();
    ICU_VARIABLE_BEFORE.get_or_init(|| inherited);
    std::env::set_var(
        ICU_VARIABLE,
        app_locale(&system_languages()).replace('-', "_"),
    );
}

static ICU_VARIABLE_BEFORE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

/// The environment the app was started with, for the programs it starts.
pub fn inherited_environment() -> Environment {
    let mut environment: Environment = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    match ICU_VARIABLE_BEFORE.get() {
        Some(Some(before)) => {
            environment.insert(ICU_VARIABLE.into(), before.clone());
        }
        Some(None) => {
            environment.remove(ICU_VARIABLE);
        }
        None => {}
    }
    environment
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn picks_the_locale_chromium_picks() {
        for (languages, expected) in [
            (&["en-KR", "ko-KR"][..], "en-US"),
            (&["ko-KR", "en-KR"], "ko"),
            (&["en-GB"], "en-GB"),
            (&["en-AU"], "en-GB"),
            (&["pt-BR"], "pt-BR"),
            (&["pt-PT"], "pt-PT"),
            (&["zh-Hans-KR"], "zh-CN"),
            (&["zh-Hant-TW"], "zh-TW"),
            (&["es-MX"], "es-419"),
            (&["is-IS", "ja-JP"], "ja"),
            (&["is-IS"], "en-US"),
        ] {
            let languages: Vec<String> = languages.iter().map(ToString::to_string).collect();
            assert_eq!(app_locale(&languages), expected, "{languages:?}");
        }
    }
}
