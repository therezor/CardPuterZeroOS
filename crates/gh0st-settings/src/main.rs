use gh0st_app::portal;
use gh0st_settings::app::Settings;
use gh0st_settings::join::Joining;

/// Settings asking about the Wi-Fi code of portal request `id`.
fn code(id: &str) -> Result<Settings, String> {
    let id: u64 = id.parse().map_err(|_| "not a request")?;
    let (mut conn, uri, app) = portal::take_uri(id)?;
    let mut uri = uri.into_bytes();
    let code = std::str::from_utf8(&uri)
        .map_err(|_| "not text")
        .and_then(gh0st_core::wifi_code::parse);
    gh0st_core::password::wipe(&mut uri);
    let done = move || {
        if let Err(e) = portal::done_uri(&mut conn, id) {
            eprintln!("gh0st-settings: answer for {id}: {e}");
        }
    };
    Ok(Settings::for_code(Joining::new(code?), app, Box::new(done)))
}

fn main() {
    // First-boot setup is the same program: it reuses Settings' pages.
    if std::env::args().any(|a| a == "--setup") {
        gh0st_settings::setup::run();
    }
    // The wallpaper's crop runs here, apart from the page's loop. The
    // portal names its own DST, kept only after the user's yes.
    let args: Vec<String> = std::env::args().collect();
    if let [_, flag, src, rest @ ..] = args.as_slice()
        && flag == "--import-wallpaper"
        && rest.len() <= 1
    {
        let dst = match rest.first() {
            Some(d) => d.into(),
            None => gh0st_settings::wallpaper::kept(),
        };
        match gh0st_settings::wallpaper::import(std::path::Path::new(src), &dst) {
            Ok(()) => std::process::exit(0),
            Err(e) => {
                eprintln!("gh0st-settings: {e}");
                std::process::exit(1);
            }
        }
    }
    // The shell runs us over an app that read a Wi-Fi code (docs/portal.md).
    if let [_, flag, id, ..] = args.as_slice()
        && flag == "--wifi"
    {
        match code(id) {
            Ok(s) => gh0st_app::run(s),
            Err(e) => {
                eprintln!("gh0st-settings: no Wi-Fi code for {id}: {e}");
                std::process::exit(1);
            }
        }
    }
    gh0st_app::run(Settings::new());
}
