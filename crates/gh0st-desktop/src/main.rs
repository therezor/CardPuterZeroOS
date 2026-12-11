use gh0st_desktop::{app, look, menu, real, session};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: gh0st-desktop              the Desktop app
       gh0st-desktop session      run the desktop on HDMI until it ends
       gh0st-desktop launch ID    start an app in the session, in its sandbox
       gh0st-desktop look DIR     write the look for the current palette into DIR";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] | ["--sim", _] => gh0st_app::run(app::App::new(Box::new(real::Real::new()))),
        ["session"] => {
            let paths = match session::Paths::from_env() {
                Ok(p) => p,
                Err(e) => return fail(&e),
            };
            match session::run(&paths) {
                Ok(0) => ExitCode::SUCCESS,
                Ok(code) => ExitCode::from(code.clamp(1, 255) as u8),
                Err(e) => fail(&e),
            }
        }
        // sway's keys start apps through this: the sandbox and
        // cgroup the Desktop gives them, then exec.
        ["launch", id] => {
            let Some(app) = menu::APPS.iter().find(|a| a.id == *id) else {
                eprintln!("gh0st-desktop: no app {id}");
                return ExitCode::from(2);
            };
            let (Ok(paths), Ok(display)) =
                (session::Paths::from_env(), std::env::var("WAYLAND_DISPLAY"))
            else {
                eprintln!("gh0st-desktop: not in a desktop session");
                return ExitCode::FAILURE;
            };
            let cg = gh0st_core::sandbox::Cgroups::of_shell();
            // sway sets DISPLAY for what it starts while Xwayland is on.
            let x11 = std::env::var("DISPLAY")
                .ok()
                .and_then(|d| session::x11_display(&d));
            match real::command(&paths, &display, x11.as_deref(), cg.as_ref(), app) {
                Ok(mut cmd) => {
                    use std::os::unix::process::CommandExt;
                    let e = cmd.exec();
                    fail(&e)
                }
                Err(e) => {
                    eprintln!("gh0st-desktop: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        ["look", dir] => {
            let s = session::Settings::read(&gh0st_core::config::default_path());
            for f in look::files(&s.palette) {
                let p = Path::new(dir).join(&f.path);
                let wrote = p
                    .parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|_| std::fs::write(&p, f.body));
                if let Err(e) = wrote {
                    return fail(&e);
                }
            }
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn fail(e: &std::io::Error) -> ExitCode {
    eprintln!("gh0st-desktop: {e}");
    ExitCode::FAILURE
}
