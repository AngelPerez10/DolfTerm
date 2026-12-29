//! The variables inside of a text, as Windows puts their values.

use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;

/// `text` with each `%NAME%` that this process has in place of its name; the others stay. `None`
/// if Windows cannot do it. Like Windows, it ends at the first NUL.
pub(crate) fn variables(text: &str) -> Option<String> {
    let source: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let mut expanded: Vec<u16> = Vec::new();
    // Twice: how long it is, and then it. Another thread may make a variable longer meanwhile.
    for _ in 0..4 {
        let room = u32::try_from(expanded.len()).ok()?;
        // SAFETY: `source` ends in NUL and outlives the call, and `expanded` has room for `room`
        // units, all of them initialised. With no room nothing is written.
        let needed =
            unsafe { ExpandEnvironmentStringsW(source.as_ptr(), expanded.as_mut_ptr(), room) };
        let needed = usize::try_from(needed).ok().filter(|n| *n > 0)?;
        if needed <= expanded.len() {
            // With its NUL.
            return String::from_utf16(&expanded[..needed - 1]).ok();
        }
        expanded.resize(needed, 0);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_variables_are_replaced_and_the_rest_stays() {
        let root = std::env::var("SystemRoot").unwrap();
        for (text, expected) in [
            ("", String::new()),
            ("less -R", "less -R".to_owned()),
            ("100%", "100%".to_owned()),
            ("%no_such_variable%", "%no_such_variable%".to_owned()),
            (r"%systemroot%\ñ 漢", format!(r"{root}\ñ 漢")),
            ("%SystemRoot%\0rest", root.clone()),
        ] {
            assert_eq!(variables(text), Some(expected), "{text:?}");
        }
        let long = "%SystemRoot%".repeat(3000);
        assert_eq!(variables(&long), Some(root.repeat(3000)));
    }
}
