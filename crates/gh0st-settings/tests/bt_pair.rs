//! Bluetooth from the real keys against a fake BlueZ: a scan finds a
//! speaker, Enter pairs it with the adapter pairable for that pairing
//! only, trusts and connects it, and Forget held on Del drops a device.

use gh0st_app::testing::Driver;
use gh0st_settings::app::Settings;

mod common;
use common::fakebluez::{self, ADAPTER, Dev};

#[test]
fn scan_pair_and_forget() {
    common::stub_tools();
    let mut buds = Dev::new("AA:BB:CC:DD:EE:01", "Buds");
    buds.paired = true;
    let mut jbl = Dev::new("D8:37:3B:35:E0:81", "JBL Xtreme 3");
    jbl.hidden = true;
    let (buds_path, jbl_path) = (buds.path.clone(), jbl.path.clone());
    let (conn, bluez) = fakebluez::start(true, vec![buds, jbl]);

    let mut d = Driver::new(Settings::new().with_bluez(conn));
    d.jobs(2000).pump(200);
    d.keys("x\nx\nx\nenter").pump(200);
    assert_eq!(d.title(), "Bluetooth");

    // Scan, for its time, then stop.
    d.keys("u").pump(200);
    assert!(bluez.called(&format!("StartDiscovery {ADAPTER}")));
    d.wait(20_100).pump(200);
    assert!(bluez.called(&format!("StopDiscovery {ADAPTER}")));

    // The switch, Buds (paired), then JBL (found).
    d.keys("x\nx\nenter").pump(300);
    let calls = bluez.calls();
    let order = [
        format!("Set {ADAPTER} PairableTimeout=180"),
        format!("Set {ADAPTER} Pairable=true"),
        format!("Pair {jbl_path}"),
        format!("Set {ADAPTER} Pairable=false"),
        format!("Set {jbl_path} Trusted=true"),
        format!("Connect {jbl_path}"),
    ];
    let at: Vec<usize> = order
        .iter()
        .map(|c| calls.iter().position(|x| x == c).expect(c))
        .collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{calls:?}");
    assert_eq!(d.toast(), Some("Paired with JBL Xtreme 3"));
    assert!(!bluez.called("RequestDefaultAgent /org/bluez"));

    // JBL, connected, is first now: the third row is Buds. A tap asks for
    // a hold; the hold forgets.
    d.keys("backspace").pump(200);
    assert_eq!(d.toast(), Some("Hold to forget"));
    assert!(!bluez.called(&format!("RemoveDevice {buds_path}")));
    d.keys("down backspace")
        .wait(1000)
        .keys("up backspace")
        .pump(300);
    assert!(bluez.called(&format!("RemoveDevice {buds_path}")));
    assert_eq!(d.toast(), Some("Forgot Buds"));
}

#[test]
fn a_refusal_says_so() {
    common::stub_tools();
    let mut jbl = Dev::new("D8:37:3B:35:E0:81", "JBL Xtreme 3");
    jbl.hidden = true;
    jbl.refuse = Some("org.bluez.Error.AuthenticationRejected");
    let (conn, bluez) = fakebluez::start(true, vec![jbl]);
    let mut d = Driver::new(Settings::new().with_bluez(conn));
    d.jobs(2000).pump(200);
    d.keys("x\nx\nx\nenter").pump(200);
    d.keys("u").pump(200);
    d.wait(20_100).pump(200);
    d.keys("x\nenter").pump(300);
    assert_eq!(d.toast(), Some("JBL Xtreme 3 refused to pair"));
    assert!(bluez.called(&format!("Set {ADAPTER} Pairable=false")));
}

#[test]
fn a_paired_speaker_that_does_not_connect_stays_trusted() {
    common::stub_tools();
    let mut jbl = Dev::new("D8:37:3B:35:E0:81", "JBL Xtreme 3");
    jbl.hidden = true;
    jbl.connect_refuse = Some("org.bluez.Error.Failed");
    let path = jbl.path.clone();
    let (conn, bluez) = fakebluez::start(true, vec![jbl]);
    let mut d = Driver::new(Settings::new().with_bluez(conn));
    d.jobs(2000).pump(200);
    d.keys("x\nx\nx\nenter").pump(200);
    d.keys("u").pump(200).wait(20_100).pump(200);
    d.keys("x\nenter").pump(300);
    // It is bonded: the session brings back only what is trusted.
    assert!(bluez.called(&format!("Set {path} Trusted=true")));
    assert_eq!(d.toast(), Some("Couldn't reach JBL Xtreme 3"));
}

/// Settings on the Bluetooth page, after Enter on `pad`, which a scan
/// found with no name.
fn pair_pad(mut pad: Dev) -> (Driver, fakebluez::Fake) {
    common::stub_tools();
    pad.icon = "input-gaming".into();
    pad.hidden = true;
    let (conn, bluez) = fakebluez::start(true, vec![pad]);
    let mut d = Driver::new(Settings::new().with_bluez(conn));
    d.jobs(2000).pump(200);
    d.keys("x\nx\nx\nenter").pump(200);
    d.keys("u").pump(200).wait(20_100).pump(200);
    // Row 1 is the pad: the list keeps it though its name is empty.
    d.keys("x\nenter").pump(400);
    (d, bluez)
}

/// Each of `order` was called, after the one before it.
fn called_in_order(bluez: &fakebluez::Fake, order: &[String]) {
    let calls = bluez.calls();
    let mut from = 0;
    for c in order {
        let at = calls[from..].iter().position(|x| x == c);
        let at = at.unwrap_or_else(|| panic!("{c} after {from}: {calls:?}"));
        from += at + 1;
    }
}

/// The retry was Settings' default agent, and gave it back: unregistered,
/// then an agent again.
fn agent_given_back(bluez: &fakebluez::Fake) {
    let a = "/org/bluez";
    called_in_order(
        bluez,
        &[
            format!("RequestDefaultAgent {a}"),
            format!("UnregisterAgent {a}"),
            format!("RegisterAgent {a}"),
        ],
    );
}

#[test]
fn a_nameless_gamepad_whose_pair_fails_bonds_by_connecting() {
    let mut pad = Dev::new("AA:BB:CC:DD:EE:02", "");
    pad.refuse = Some("org.bluez.Error.AuthenticationFailed");
    pad.bonds = true;
    let path = pad.path.clone();
    let (d, bluez) = pair_pad(pad);
    // Default agent for the retry alone: BlueZ asks no other outside Pair.
    called_in_order(
        &bluez,
        &[
            format!("Set {ADAPTER} Pairable=true"),
            format!("Pair {path}"),
            "RequestDefaultAgent /org/bluez".to_string(),
            format!("Connect {path}"),
            format!("Set {ADAPTER} Pairable=false"),
            format!("Set {path} Trusted=true"),
            "UnregisterAgent /org/bluez".to_string(),
            "RegisterAgent /org/bluez".to_string(),
        ],
    );
    assert_eq!(d.toast(), Some("Paired with Gamepad EE:02"));
}

#[test]
fn a_gamepad_that_bonds_after_its_connect_is_trusted_then() {
    let mut pad = Dev::new("AA:BB:CC:DD:EE:05", "");
    pad.refuse = Some("org.bluez.Error.AuthenticationFailed");
    pad.bonds = true;
    pad.bonds_late = true;
    let path = pad.path.clone();
    let (d, bluez) = pair_pad(pad);
    // The pairing went on past Connect's reply, pairable and the default
    // agent, till the bond.
    called_in_order(
        &bluez,
        &[
            format!("Connect {path}"),
            format!("Set {ADAPTER} Pairable=false"),
            format!("Set {path} Trusted=true"),
            "UnregisterAgent /org/bluez".to_string(),
            "RegisterAgent /org/bluez".to_string(),
        ],
    );
    assert_eq!(d.toast(), Some("Paired with Gamepad EE:05"));
}

#[test]
fn a_gamepad_paired_without_keys_kept_is_not_trusted() {
    let mut pad = Dev::new("AA:BB:CC:DD:EE:08", "");
    pad.refuse = Some("org.bluez.Error.AuthenticationFailed");
    pad.bonds = true;
    pad.keeps_keys = false;
    let path = pad.path.clone();
    let (d, bluez) = pair_pad(pad);
    assert!(!bluez.called(&format!("Set {path} Trusted=true")));
    agent_given_back(&bluez);
    assert_eq!(d.toast(), Some("Connected to Gamepad EE:08"));
}

#[test]
fn a_gamepad_that_drops_before_its_bond_is_not_trusted() {
    let mut pad = Dev::new("AA:BB:CC:DD:EE:04", "");
    pad.refuse = Some("org.bluez.Error.AuthenticationFailed");
    let path = pad.path.clone();
    let (mut d, bluez) = pair_pad(pad);
    assert!(bluez.called(&format!("Connect {path}")));
    // Connected, no bond yet: still pairing, pairable, the default agent.
    assert!(!bluez.called(&format!("Set {ADAPTER} Pairable=false")));
    assert!(!bluez.called("UnregisterAgent /org/bluez"));
    bluez.drop_link(&path);
    d.pump(300);
    assert!(!bluez.called(&format!("Set {path} Trusted=true")));
    assert!(bluez.called(&format!("Set {ADAPTER} Pairable=false")));
    agent_given_back(&bluez);
    assert_eq!(d.toast(), Some("Gamepad EE:04 refused to pair"));
}

#[test]
fn a_gamepad_that_says_no_is_not_connected() {
    let mut pad = Dev::new("AA:BB:CC:DD:EE:06", "");
    pad.refuse = Some("org.bluez.Error.AuthenticationRejected");
    let path = pad.path.clone();
    let (d, bluez) = pair_pad(pad);
    assert!(!bluez.called(&format!("Connect {path}")));
    assert!(!bluez.called(&format!("Set {path} Trusted=true")));
    assert!(!bluez.called("RequestDefaultAgent /org/bluez"));
    assert_eq!(d.toast(), Some("Gamepad EE:06 refused to pair"));
}

#[test]
fn a_gamepad_whose_connect_fails_too_says_why_its_pair_did() {
    let mut pad = Dev::new("AA:BB:CC:DD:EE:07", "");
    pad.refuse = Some("org.bluez.Error.AuthenticationFailed");
    pad.connect_refuse = Some("org.bluez.Error.Failed");
    let path = pad.path.clone();
    let (d, bluez) = pair_pad(pad);
    assert!(bluez.called(&format!("Connect {path}")));
    assert!(!bluez.called(&format!("Set {path} Trusted=true")));
    assert!(bluez.called(&format!("Set {ADAPTER} Pairable=false")));
    agent_given_back(&bluez);
    assert_eq!(d.toast(), Some("Gamepad EE:07 refused to pair"));
}

#[test]
fn a_refused_scan_ends_the_pairing_that_waited() {
    common::stub_tools();
    let mut pad = Dev::new("AA:BB:CC:DD:EE:03", "");
    pad.icon = "input-gaming".into();
    pad.hidden = true;
    let (conn, bluez) = fakebluez::start(true, vec![pad]);
    let mut d = Driver::new(Settings::new().with_bluez(conn));
    d.jobs(2000).pump(200);
    d.keys("x\nx\nx\nenter").pump(200);
    // A scan finds the pad; stopping it drops it, as BlueZ does with what
    // it never paired. The page keeps the row for an input device.
    d.keys("u").pump(200).wait(20_100).pump(200);
    // Pairing looks for it again, and a discovery the kernel still thinks
    // runs says Busy.
    bluez.refuse_scan(Some("org.bluez.Error.InProgress"));
    d.keys("x\nenter").pump(400);
    assert_eq!(d.toast(), Some("Bluetooth is busy. Turn it off and on"));
    // The pairing ended with the scan. Enter on the pad, which kept its
    // row, starts a new one, instead of "One moment" for good.
    let start = format!("StartDiscovery {ADAPTER}");
    let before = bluez.calls().iter().filter(|c| *c == &start).count();
    d.keys("enter").pump(400);
    assert_ne!(d.toast(), Some("One moment"));
    let after = bluez.calls().iter().filter(|c| *c == &start).count();
    assert_eq!(after, before + 1, "{:?}", bluez.calls());
}

#[test]
fn a_second_scan_still_lists_what_bluez_saw_lately() {
    common::stub_tools();
    let mut jbl = Dev::new("D8:37:3B:35:E0:81", "JBL Xtreme 3");
    jbl.hidden = true;
    let jbl_path = jbl.path.clone();
    let (conn, bluez) = fakebluez::start(true, vec![jbl]);
    let mut d = Driver::new(Settings::new().with_bluez(conn));
    d.jobs(2000).pump(200);
    d.keys("x\nx\nx\nenter").pump(200);
    // The first scan finds it; the second hears nothing new of it.
    d.keys("u").pump(200).wait(20_100).pump(200);
    d.keys("u").pump(200).wait(20_100).pump(200);
    assert_ne!(d.toast(), Some("Nothing found. Is it in pairing mode?"));
    d.keys("x\nenter").pump(300);
    assert!(bluez.called(&format!("Pair {jbl_path}")));
}

#[test]
fn a_pairing_that_found_its_device_leaves_no_scan_timer_behind() {
    common::stub_tools();
    let mut jbl = Dev::new("D8:37:3B:35:E0:81", "JBL Xtreme 3");
    jbl.hidden = true;
    let (conn, bluez) = fakebluez::start(true, vec![jbl]);
    let mut d = Driver::new(Settings::new().with_bluez(conn));
    d.jobs(2000).pump(200);
    d.keys("x\nx\nx\nenter").pump(200);
    // Found, then dropped when the scan stops: pairing looks for it again,
    // finds it at once and stops that scan.
    d.keys("u").pump(200).wait(20_100).pump(200);
    d.keys("x\nenter").pump(400);
    assert!(bluez.called("Pair /org/bluez/hci0/dev_D8_37_3B_35_E0_81"));
    assert_eq!(d.toast(), Some("Paired with JBL Xtreme 3"));
    // The stopped scan's timer would say "Nothing found" now.
    d.wait(20_100).pump(200);
    assert_ne!(d.toast(), Some("Nothing found. Is it in pairing mode?"));
}
