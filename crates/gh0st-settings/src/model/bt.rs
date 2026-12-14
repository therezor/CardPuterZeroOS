//! BlueZ's errors in words, and a device's kind as an icon and a word.
//! `crate::bluez` talks to BlueZ; this only says what it has.

/// A failed pair, connect, disconnect or forget of `name`, from BlueZ's
/// error name and text: what to do next, where there is something to do.
pub fn explain(err: &str, name: &str) -> String {
    let has = |words: &[&str]| words.iter().any(|w| err.contains(w));
    if has(&[
        "ConnectionAttemptFailed",
        "page-timeout",
        "Page Timeout",
        "Host is down",
        "DoesNotExist",
    ]) {
        gh0st_core::i18n::tr_arg(
            "{name} didn't answer. Is it on and in pairing mode?",
            "{name}",
            name,
        )
    } else if has(&["AuthenticationFailed", "AuthenticationRejected", "Rejected"]) {
        gh0st_core::i18n::tr_arg("{name} refused to pair", "{name}", name)
    } else if has(&["AuthenticationCanceled", "AuthenticationTimeout"]) {
        gh0st_core::i18n::tr_arg("{name} stopped pairing. Try again", "{name}", name)
    } else if has(&["profile-unavailable"]) {
        gh0st_core::i18n::tr_arg("{name} has nothing this device can use", "{name}", name)
    } else if has(&["InProgress", "Busy"]) {
        "Bluetooth is busy. Try again".into()
    } else if has(&["NotReady"]) {
        "Bluetooth is off".into()
    } else {
        gh0st_core::i18n::tr_arg("Couldn't reach {name}", "{name}", name)
    }
}

/// A failed scan, from BlueZ's error name and text: what to do next.
pub fn scan_failed(err: &str) -> String {
    let has = |words: &[&str]| words.iter().any(|w| err.contains(w));
    if has(&["Busy", "InProgress"]) {
        gh0st_core::i18n::tr("Bluetooth is busy. Turn it off and on").into()
    } else if has(&["NotReady"]) {
        "Bluetooth is off".into()
    } else {
        gh0st_core::i18n::tr("Couldn't scan for devices. Try again").into()
    }
}

/// BlueZ's `Icon` as a Lucide icon for the row.
pub fn icon(kind: &str, connected: bool) -> &'static str {
    if connected {
        return "check";
    }
    match kind {
        "input-gaming" => "gamepad-2",
        "input-keyboard" => "keyboard",
        "input-mouse" => "mouse",
        "input-tablet" => "tablet",
        "audio-headset" | "audio-headphones" | "audio-card" => "volume-2",
        "phone" => "smartphone",
        "computer" => "laptop",
        "camera-photo" | "camera-video" => "camera",
        "printer" => "file",
        "network-wireless" => "wifi",
        _ => "bluetooth",
    }
}

/// A device's name, or what kind it is and the end of its address. A
/// gamepad often has no name until it is connected.
pub fn label(name: &str, mac: &str, icon: &str) -> String {
    let name = name.trim();
    // BlueZ may hand the address over as the name.
    let named = !name.is_empty() && !name.replace('-', ":").eq_ignore_ascii_case(mac);
    if named {
        return name.to_string();
    }
    let kind = gh0st_core::i18n::tr(kind(icon));
    // By char: a slice by byte would panic on what is not an address.
    let skip = mac.chars().count().saturating_sub(5);
    let end: String = mac.chars().skip(skip).collect();
    if end.is_empty() {
        kind.to_string()
    } else {
        format!("{kind} {end}")
    }
}

/// What BlueZ's `Icon` is, in words, for a device with no name.
pub fn kind(kind: &str) -> &'static str {
    match kind {
        "input-gaming" => "Gamepad",
        "input-keyboard" => "Keyboard",
        "input-mouse" => "Mouse",
        "input-tablet" => "Tablet",
        "audio-headset" => "Headset",
        "audio-headphones" => "Headphones",
        "audio-card" => "Speaker",
        "phone" => "Phone",
        "computer" => "Computer",
        "camera-photo" | "camera-video" => "Camera",
        "printer" => "Printer",
        "network-wireless" => "Network",
        _ => "Bluetooth device",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_say_what_to_do() {
        let say = |err| explain(err, "JBL");
        assert_eq!(
            say("org.bluez.Error.ConnectionAttemptFailed: Page Timeout"),
            "JBL didn't answer. Is it on and in pairing mode?"
        );
        assert_eq!(
            say("org.bluez.Error.Failed: br-connection-page-timeout"),
            "JBL didn't answer. Is it on and in pairing mode?"
        );
        assert_eq!(
            say("org.bluez.Error.AuthenticationRejected: Authentication Rejected"),
            "JBL refused to pair"
        );
        assert_eq!(
            say("org.bluez.Error.Failed: br-connection-profile-unavailable"),
            "JBL has nothing this device can use"
        );
        assert_eq!(
            say("org.bluez.Error.Failed: Input/output error"),
            "Couldn't reach JBL"
        );
    }

    #[test]
    fn a_busy_scan_says_to_power_it_off_and_on() {
        assert_eq!(
            scan_failed("org.bluez.Error.InProgress: Operation already in progress"),
            "Bluetooth is busy. Turn it off and on"
        );
        assert_eq!(scan_failed("org.bluez.Error.NotReady"), "Bluetooth is off");
        assert_eq!(
            scan_failed("org.bluez.Error.Failed"),
            "Couldn't scan for devices. Try again"
        );
    }

    #[test]
    fn a_gamepad_has_a_gamepad_icon_and_a_word() {
        assert_eq!(icon("input-gaming", false), "gamepad-2");
        assert_eq!(icon("input-gaming", true), "check");
        assert_eq!(kind("input-gaming"), "Gamepad");
        assert_eq!(icon("audio-card", false), "volume-2");
        assert_eq!(kind("audio-card"), "Speaker");
        assert_eq!(icon("", false), "bluetooth");
        assert_eq!(kind(""), "Bluetooth device");
    }
}
