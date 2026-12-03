mod audio;
mod dsp;
mod instance;
mod presets;
mod tray;
mod ui;

use std::path::PathBuf;
use std::sync::Mutex;

use crate::instance::SingleInstance;
use crate::ui::RustFxApp;

struct CliArgs {
    screenshot: Option<PathBuf>,
}

fn parse_args() -> CliArgs {
    let mut args = std::env::args().skip(1);
    let mut screenshot = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--screenshot" => {
                if let Some(p) = args.next() {
                    screenshot = Some(PathBuf::from(p));
                } else {
                    eprintln!("Error: --screenshot requires a file path argument");
                    std::process::exit(2);
                }
            }
            "--help" | "-h" => {
                println!(
                    "RustFx - Native Linux Audio Enhancer (PipeWire)\n\n\
                     USAGE:\n  rustfx [OPTIONS]\n\n\
                     OPTIONS:\n  --screenshot <FILE.png>  Render window, save screenshot PNG, and exit\n  \
                     -h, --help               Print help"
                );
                std::process::exit(0);
            }
            other => {
                eprintln!("Unknown option: {other}\nRun with --help for usage.");
                std::process::exit(2);
            }
        }
    }

    CliArgs { screenshot }
}

fn main() -> iced::Result {
    let cli = parse_args();
    let screenshot_path = cli.screenshot;

    let instance_guard = if screenshot_path.is_none() {
        match SingleInstance::acquire() {
            Ok(Some(guard)) => Some(guard),
            Ok(None) => return Ok(()),
            Err(err) => {
                eprintln!("Warning: single-instance guard unavailable: {err}");
                None
            }
        }
    } else {
        None
    };

    let instance_slot = Mutex::new(instance_guard);

    iced::daemon(
        move || {
            let guard = instance_slot.lock().ok().and_then(|mut g| g.take());
            RustFxApp::boot(screenshot_path.clone(), guard)
        },
        RustFxApp::update,
        RustFxApp::view_window,
    )
    .title(RustFxApp::title_window)
    .subscription(RustFxApp::subscription)
    .theme(RustFxApp::theme_window)
    .run()
}
