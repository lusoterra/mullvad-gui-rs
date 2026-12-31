//! Runtime translation lookup over the upstream Mullvad locale catalogs.
//!
//! The tables (`MESSAGES`, `RELAY_LOCATIONS`) are generated at build time
//! from `assets/locales/<code>/*.po` (copied from the upstream app, so
//! translations are 1:1 with the official client). Lookup is by English
//! msgid; missing entries fall back to the msgid itself (English).

include!(concat!(env!("OUT_DIR"), "/i18n.rs"));

type Catalog = &'static [(&'static str, &'static [&'static str])];
type Tables = &'static [(&'static str, Catalog)];

fn catalog<'a>(tables: Tables, locale: &str) -> Option<Catalog> {
    tables.iter().find(|(code, _)| *code == locale).map(|(_, c)| *c)
}

fn lookup<'a>(tables: Tables, locale: &str, id: &str) -> Option<&'static [&'static str]> {
    let cat = catalog(tables, locale)?;
    // Entries are stored sorted by msgid (BTreeMap in build.rs).
    match cat.binary_search_by(|(k, _)| (*k).cmp(id)) {
        Ok(i) => Some(cat[i].1),
        Err(_) => None,
    }
}

/// Translate `id` (the English msgid) into `locale`, singular form chosen.
pub fn translate(locale: &str, id: &str) -> String {
    lookup(MESSAGES, locale, id)
        .and_then(|forms| forms.first())
        .map(|s| s.to_string())
        .unwrap_or_else(|| id.to_string())
}

/// Translate with plural selection based on `n`.
/// `singular` is the msgid (e.g. "1 day left"); `plural` is its plural
/// msgid used only for the English fallback. `%d` / `%(count)d` in the
/// chosen form are replaced with `n`.
pub fn translate_plural(locale: &str, singular: &str, plural: &str, n: i64) -> String {
    let chosen = lookup(MESSAGES, locale, singular)
        .or_else(|| lookup(MESSAGES, locale, plural))
        .map(|forms| {
            let idx = plural_index(locale, n, forms.len());
            forms[idx].to_string()
        })
        .unwrap_or_else(|| if n == 1 { singular.to_string() } else { plural.to_string() });
    chosen
        .replace("%(count)d", &n.to_string())
        .replace("%(count)s", &n.to_string())
        .replace("%d", &n.to_string())
}

fn plural_index(locale: &str, n: i64, forms_len: usize) -> usize {
    if forms_len <= 1 {
        return 0;
    }
    if forms_len == 2 {
        return if n == 1 { 0 } else { 1 };
    }
    // Languages with 3+ plural forms used by our catalogs (ru/uk/pl: 3,
    // ar: 6). Approximate CLDR rules.
    let idx = match locale {
        "ru" | "uk" | "pl" => {
            let n10 = n % 10;
            let n100 = n % 100;
            if n10 == 1 && n100 != 11 {
                0
            } else if (2..=4).contains(&n10) && !(12..=14).contains(&n100) {
                1
            } else {
                2
            }
        }
        "ar" => {
            if n == 0 {
                0
            } else if n == 1 {
                1
            } else if n == 2 {
                2
            } else if (3..=10).contains(&(n % 100)) {
                3
            } else if (11..=99).contains(&(n % 100)) {
                4
            } else {
                5
            }
        }
        _ => {
            if n == 1 {
                0
            } else {
                1
            }
        }
    };
    idx.min(forms_len - 1)
}

/// Translate a relay location name (country/city English name) via the
/// upstream relay-locations catalog.
pub fn translate_relay(locale: &str, english_name: &str) -> String {
    lookup(RELAY_LOCATIONS, locale, english_name)
        .and_then(|forms| forms.first())
        .map(|s| s.to_string())
        .unwrap_or_else(|| english_name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_known_msgid() {
        assert_eq!(translate("de", "Log in"), "Anmelden");
        assert_eq!(translate("de", "Create new account"), "Neues Konto erstellen");
        // Unknown locale / msgid fall back to the msgid itself.
        assert_eq!(translate("de", "No such string anywhere"), "No such string anywhere");
        assert_eq!(translate("en", "Log in"), "Log in");
        assert!(LOCALES.contains(&"de"));
        assert!(LOCALES.contains(&"zh-CN"));
    }

    #[test]
    fn plural_selects_form() {
        let one = translate_plural("de", "1 day left", "%d days left", 1);
        let many = translate_plural("de", "1 day left", "%d days left", 40);
        assert!(one.contains("Tag"), "singular form: {one}");
        assert!(many.contains("Tage"), "plural form: {many}");
        assert!(many.contains("40"), "count substituted: {many}");
    }
}

/// Best-effort system locale code from LANG/LC_ALL/LC_MESSAGES,
/// normalized to one of the supported catalog codes (or "en").
pub fn system_locale() -> String {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(var) {
            let val = val.trim();
            if val.is_empty() || val == "C" || val.starts_with("POSIX") {
                continue;
            }
            let code = val
                .split(['.', '@'])
                .next()
                .unwrap_or("")
                .replace('_', "-");
            if LOCALES.contains(&code.as_str()) {
                return code;
            }
            let lang = code.split('-').next().unwrap_or("");
            if lang == "zh" {
                if code.contains("-TW") || code.contains("-HK") || code.contains("-MO") {
                    return "zh-TW".into();
                }
                return "zh-CN".into();
            }
            if let Some(found) = LOCALES.iter().find(|c| c.starts_with(lang)) {
                return found.to_string();
            }
            if lang == "en" {
                return "en".into();
            }
        }
    }
    "en".into()
}
