use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn dragging_an_icon_saves_the_order() {
    let dir = std::env::temp_dir().join(format!("gh0st-home-order-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in [
        "home/.config/cardputerzero",
        "frames",
        "ours",
        "stock",
        "icons",
    ] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    std::fs::write(
        dir.join("home/.config/cardputerzero/config.json"),
        "{\"gh0st\":{\"lock\":{\"password\":false}}}",
    )
    .unwrap();
    for name in ["Alpha", "Beta", "Gamma"] {
        std::fs::write(
            dir.join(format!("ours/{name}.desktop")),
            format!("[Desktop Entry]\nType=Application\nName={name}\nExec=sh {name}\n"),
        )
        .unwrap();
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_gh0st"))
        .args(["shell", "--sim"])
        .arg(dir.join("frames"))
        .env("HOME", dir.join("home"))
        .env("GH0ST_APPS_OURS", dir.join("ours"))
        .env("GH0ST_APPS_STOCK", dir.join("stock"))
        .env("GH0ST_ICON_ROOT", dir.join("icons"))
        .env("GH0ST_LOG", "debug")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"wait 500\nm\nwait 100\npress 30 50\nmove 100 50\nrelease 100 50\nwait 200\n6\nwait 100\n").unwrap();
    let out = child.wait_with_output().unwrap();
    let path = dir.join("home/.local/state/gh0st/home-order");
    let order = std::fs::read_to_string(path)
        .unwrap_or_else(|_| panic!("no order: {}", String::from_utf8_lossy(&out.stderr)));
    assert!(
        order.contains("Alpha.desktop") && order.contains("Beta.desktop"),
        "{order}"
    );
    let alpha = order.find("Alpha.desktop").unwrap();
    let beta = order.find("Beta.desktop").unwrap();
    assert!(beta < alpha, "{order}");
    let _ = std::fs::remove_dir_all(dir);
}
