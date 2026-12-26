//! `Locale.getDefault()`

/// `getLanguage()`, with the old codes that Java 11 uses for some languages.
pub fn language() -> String {
    let name = locale_name().unwrap_or_default();
    let code = name.split(['-', '_', '.']).next().unwrap_or_default().to_lowercase();
    match code.as_str() {
        "" | "c" | "posix" => "en".to_owned(),
        "he" => "iw".to_owned(),
        "id" => "in".to_owned(),
        "yi" => "ji".to_owned(),
        _ => code,
    }
}

/// The language of the user interface, such as `en-GB`.
#[cfg(windows)]
fn locale_name() -> Option<String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
        fn LCIDToLocaleName(locale: u32, name: *mut u16, length: i32, flags: u32) -> i32;
    }
    let mut name = [0u16; 85];
    // SAFETY: the function writes at most the given number of units.
    let length = unsafe {
        LCIDToLocaleName(GetUserDefaultUILanguage().into(), name.as_mut_ptr(), name.len() as i32, 0)
    };
    // The length includes the terminating zero.
    let length = usize::try_from(length).ok()?.checked_sub(1)?;
    String::from_utf16(&name[..length]).ok()
}

#[cfg(not(windows))]
fn locale_name() -> Option<String> {
    let variables = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter();
    variables.filter_map(|name| std::env::var(name).ok()).find(|value| !value.is_empty())
}
