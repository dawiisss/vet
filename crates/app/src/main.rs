mod app;
mod chrome_ui;
mod divider;
mod drag;
mod editor_surface;
mod icons;
mod input;
mod navigation;
mod palette_ui;
mod profile;
mod surface;
mod theme_ui;
mod ui_style;

use iced::Settings;
use std::{env, error::Error, path::PathBuf};
use vet_core::APP_ID;
use vet_terminal::Launch;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let mut root = None;
    let mut inspect = false;
    let mut close_on_exit = false;
    let mut max_active_override: Option<usize> = None;
    let mut edit_paths: Vec<PathBuf> = Vec::new();
    let mut explicit_program = false;
    let mut launch = Launch::local()?;
    while let Some(arg) = args.next() {
        if arg == "--close-on-exit" {
            close_on_exit = true;
            continue;
        }
        if arg == "--max-active-terminals" {
            let val = args
                .next()
                .ok_or("expected positive integer after --max-active-terminals")?;
            let parsed: usize = val
                .to_str()
                .and_then(|s| s.parse().ok())
                .filter(|&n| n >= 1)
                .ok_or("expected positive integer after --max-active-terminals")?;
            max_active_override = Some(parsed);
            continue;
        }
        if arg == "--edit" {
            edit_paths.push(
                args.next()
                    .ok_or("expected a file path after --edit")?
                    .into(),
            );
            continue;
        }
        if arg == "--" {
            explicit_program = true;
            launch.program = args.next().ok_or("expected a program after --")?;
            launch.args = args.collect();
            break;
        }
        if arg == "--cwd" {
            launch.cwd = args.next().ok_or("expected a working directory")?.into();
            continue;
        }
        if arg == "--env" {
            let kv = args.next().ok_or("expected KEY=VALUE")?;
            let (key, value) = kv
                .to_str()
                .and_then(|s| s.split_once('='))
                .filter(|(k, _)| !k.is_empty())
                .ok_or("expected KEY=VALUE")?;
            launch.env.push((key.into(), value.into()));
            continue;
        }
        if arg == "--profile" && root.is_none() {
            root = Some(PathBuf::from(args.next().ok_or("missing --profile path")?));
        } else if arg == "--paths" {
            inspect = true;
        } else if arg == "--help" || arg == "-h" {
            println!(
                "vet [--profile ABSOLUTE_DIRECTORY] [--paths] [--close-on-exit] [--max-active-terminals N] [--cwd DIR] [--env KEY=VALUE] [--edit PATH] [-- PROGRAM ARGS...]\n--paths validates and prints locations without creating them."
            );
            return Ok(());
        } else {
            return Err("unknown or duplicate option, try --help".into());
        }
    }

    let paths = profile::Paths::resolve(root)?;
    if inspect {
        println!("app_id={APP_ID}");
        for (key, path) in paths.entries() {
            println!("{key}={}", path.display());
        }
        return Ok(());
    }
    let _lease = paths.acquire()?;
    let config_path = paths.config.join("config.json5");
    let data_path = paths.data.clone();
    let state_path = paths.state.clone();
    let has_cli_override = !edit_paths.is_empty() || explicit_program;
    if env::var_os("VET_RENDERER_INFO").is_some() {
        log::set_logger(&AdapterLog).expect("renderer logger");
        log::set_max_level(log::LevelFilter::Info);
    }
    iced::daemon(
        move || {
            app::App::boot(app::BootConfig {
                launch: launch.clone(),
                edit_paths: edit_paths.clone(),
                close_on_exit,
                max_active_override,
                config_path: config_path.clone(),
                data_path: data_path.clone(),
                state_path: state_path.clone(),
                has_cli_override,
            })
        },
        app::App::update,
        app::App::view,
    )
    .settings(Settings {
        id: Some(APP_ID.into()),
        ..Settings::default()
    })
    .title(app::App::title)
    .subscription(app::App::subscription)
    .theme(app::App::theme)
    .run()?;
    Ok(())
}

// Opt-in renderer diagnostics only. Never forward terminal bytes to logs.
struct AdapterLog;
impl log::Log for AdapterLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata
            .target()
            .starts_with("iced_wgpu::window::compositor")
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            let message = record.args().to_string();
            if message.starts_with("Selected:") {
                eprintln!("{message}");
            }
        }
    }
    fn flush(&self) {}
}
