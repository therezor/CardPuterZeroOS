//! What Files says, in one place.

/// Help's About section.
pub const ABOUT: &str = "Copy or Cut, open another folder, then Paste. Mark \
(4 or Space) takes more than one. Tab flips between two places, A and B. Server \
passwords stay in the keyring; deleted files wait in the Trash.";

/// "1 item", "3 items".
pub fn items(n: usize) -> String {
    if n == 1 {
        gh0st_core::i18n::tr("1 item").into()
    } else {
        gh0st_core::i18n::tr_arg("{n} items", "{n}", n)
    }
}

/// "“notes.txt”" for one, "3 items" for more.
pub fn what(names: &[String]) -> String {
    match names {
        [one] => format!("\u{201c}{one}\u{201d}"),
        _ => items(names.len()),
    }
}

/// A fingerprint in groups of four, so a dialog can wrap it: the hash's
/// name goes, "SHA256:eV9BNqsF" gives "eV9B NqsF".
pub fn grouped(fp: &str) -> String {
    let body = fp.split_once(':').map_or(fp, |(_, b)| b);
    body.chars()
        .collect::<Vec<_>>()
        .chunks(4)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Translate the worker's UI messages at the receiving app. The worker
/// may run under pkexec, where the user's display language isn't set.
pub fn failure(text: &str) -> String {
    use gh0st_core::i18n::{diagnostic, tr_arg, tr_args};

    if let Some((need, free)) = text
        .strip_prefix("Not enough space: it needs ")
        .and_then(|detail| detail.strip_suffix(" is free"))
        .and_then(|detail| detail.split_once(", "))
    {
        return tr_args(
            "Not enough space: it needs {need}, {free} is free",
            &[("{need}", need), ("{free}", free)],
        );
    }
    if let Some((program, error)) = text
        .strip_prefix("Can't run \"")
        .and_then(|detail| detail.rsplit_once("\": "))
    {
        return tr_args(
            "Can't run \"{program}\": {error}",
            &[("{program}", program), ("{error}", &diagnostic(error))],
        );
    }
    for (prefix, suffix, template) in [
        ("Can't find ", "", "Can't find {detail}"),
        (
            "",
            " refused the connection",
            "{detail} refused the connection",
        ),
        ("", " didn't answer", "{detail} didn't answer"),
        ("Can't run ssh: ", "", "Can't run ssh: {detail}"),
        ("The server said: ", "", "The server said: {detail}"),
        ("curl failed (", ")", "curl failed ({detail})"),
        ("No server named ", "", "No server named {detail}"),
        ("ssh-keygen failed: ", "", "ssh-keygen failed: {detail}"),
        ("“", "” is taken", "“{detail}” is taken"),
        (
            "“",
            "” isn't there any more",
            "“{detail}” isn't there any more",
        ),
        (
            "Replacing “",
            "” would delete what moves",
            "Replacing “{detail}” would delete what moves",
        ),
        (
            "Replacing “",
            "” would delete what is copied",
            "Replacing “{detail}” would delete what is copied",
        ),
    ] {
        if let Some(detail) = text
            .strip_prefix(prefix)
            .and_then(|t| t.strip_suffix(suffix))
        {
            if matches!(
                prefix,
                "Can't run ssh: " | "The server said: " | "ssh-keygen failed: "
            ) {
                return tr_arg(template, "{detail}", diagnostic(detail));
            }
            return tr_arg(template, "{detail}", detail);
        }
    }
    diagnostic(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_names() {
        assert_eq!(items(1), "1 item");
        assert_eq!(what(&["a.txt".into()]), "\u{201c}a.txt\u{201d}");
        assert_eq!(what(&["a".into(), "b".into()]), "2 items");
        assert_eq!(grouped("SHA256:abcdefghi"), "abcd efgh i");
    }

    #[test]
    fn worker_errors_translate_without_changing_server_data() {
        use gh0st_core::i18n::{Language, set_language};
        let english = "NAS-UK refused the connection";
        assert_eq!(failure(english), english);
        set_language(Language::SimplifiedChinese);
        assert_eq!(failure(english), "NAS-UK 拒绝了连接");
        assert_eq!(failure("Can't find nas.local"), "找不到 nas.local");
        assert_eq!(failure("server E0003"), "server E0003");
    }
}
