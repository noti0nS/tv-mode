#![windows_subsystem = "windows"]

mod config;
mod engine;
mod help;
mod keyboard;
mod note;
mod room;
mod shortcut_page;
mod shortcuts;
mod steam;
mod sys;
mod theme;
mod ui;
mod update;

use engine::{Cmd, Out};
use rune::{AppSpec, CloseResponse, Titlebar, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

const ID: &str = "io.tv-mode.app";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--devices") {
        println!("{}", devices());
        return;
    }
    if args.iter().any(|a| a == "--update") {
        let found = match update::check() {
            Ok(r) => serde_json::json!({ "current": update::current(), "newer": r.map(|r| r.version) }),
            Err(e) => serde_json::json!({ "current": update::current(), "problem": e }),
        };
        println!("{}", serde_json::to_string_pretty(&found).unwrap_or_default());
        return;
    }
    if args.iter().any(|a| a == "--layout") {
        println!("{}", layout());
        return;
    }
    let background = args.iter().any(|a| a == "--background");
    let tooling = args.iter().any(|a| a.starts_with("--") && a != "--background");
    if !tooling && !rune::single_instance(ID) {
        return;
    }

    let mut app = rune::App::new(AppSpec::<ui::App> {
        min_size: Some(room::SIZE),
        scenes: ui::SCENES,
        fonts: theme::FONTS,
        families: theme::FAMILIES,
        ..AppSpec::new("TV Mode", room::SIZE, ui::App::new, ui::view)
    })
    .args(args.into_iter().filter(|a| a != "--background"))
    .titlebar(Titlebar::new(36.0))
    // A still settings window needs no GPU. With one, a driver thread spins a full core while it is open
    // (seen on a Radeon RX 9060 XT, Rune 6974465).
    .cpu_first(rune::CpuFirst::Only)
    .keep_running()
    .release_gpu_when_closed()
    .on_close_request(|_, _| CloseResponse::Close);
    if tooling {
        app.run();
        return;
    }
    if background {
        app = app.windowless();
    }

    let (tx, rx) = mpsc::channel::<Cmd>();
    let handle = app.handle();
    let for_ui = tx.clone();
    let later = handle.clone();
    // Read here as well as by the engine, so the window does not open in the wrong colours.
    let theme = config::load::<config::Config>(config::SETTINGS).unwrap_or_default().theme;
    handle.update(move |a, _| {
        a.cfg.theme = theme;
        a.send = Some(for_ui);
        a.later = Some(Arc::new(move |f: ui::Change| later.update(move |a, _| f(a))));
    });
    shortcuts::watch(tx.clone());

    let tray: Arc<Mutex<Option<Tray>>> = Arc::default();
    let (tray_app, tray_tx) = (handle.clone(), tx.clone());
    let spec = TraySpec::new(ID, "TV Mode", tray_icon(false)).tooltip("TV Mode").menu(vec![
        TrayItem::action("open", "Open TV Mode"),
        TrayItem::Separator,
        TrayItem::action("start", "Big Picture on the TV"),
        TrayItem::action("desktop", "Big Picture or desktop"),
        TrayItem::action("sound", "Switch sound"),
        TrayItem::action("keyboard", "Controller keyboard"),
        TrayItem::Separator,
        TrayItem::action("quit", "Quit"),
    ]);
    let made = Tray::new(spec, move |e| match e {
        TrayEvent::Activate { .. } => tray_app.open(),
        TrayEvent::Menu(id) => {
            let _ = match id.as_str() {
                "start" => tray_tx.send(Cmd::Start),
                "desktop" => tray_tx.send(Cmd::SwitchDesktop),
                "sound" => tray_tx.send(Cmd::SwitchSound),
                "keyboard" => tray_tx.send(Cmd::Keyboard),
                "quit" => tray_tx.send(Cmd::Quit),
                _ => {
                    tray_app.open();
                    Ok(())
                }
            };
        }
        _ => {}
    });
    *tray.lock().unwrap() = made.ok();

    let tray_state = tray.clone();
    let window = handle.clone();
    let worker = std::thread::spawn(move || {
        let out = move |out| match out {
            Out::Config(c) => handle.update(move |a, _| a.cfg = c),
            Out::Snapshot(s) => {
                if let Some(t) = tray_state.lock().unwrap().as_ref() {
                    let _ = t.set_icon(tray_icon(s.active));
                    t.set_tooltip(if s.active { "TV Mode: Big Picture is on the TV" } else { "TV Mode" });
                }
                handle.update(move |a, _| a.snap = s);
            }
            Out::Toast(m) => note::show(m),
            Out::Quit => handle.quit(),
        };
        engine::run(rx, out, move || window.is_visible())
    });
    app.run();
    // Covers an end that did not come from the tray, so screens are never left moved.
    let _ = tx.send(Cmd::Quit);
    let _ = worker.join();
    tray.lock().unwrap().take();
}

/// What `settings.json` can name, as JSON, for setting up without the window.
fn devices() -> String {
    sys::init_com();
    let screens: Vec<_> = sys::screens()
        .unwrap_or_default()
        .iter()
        .map(|s| serde_json::json!({ "id": s.id, "name": s.name, "width": s.w, "height": s.h, "main": s.main() }))
        .collect();
    let outputs = sys::outputs().unwrap_or_default();
    let current = sys::default_output();
    let outputs: Vec<_> =
        outputs.iter().map(|(name, id)| serde_json::json!({ "name": name, "current": Some(id) == current.as_ref() })).collect();
    let all = serde_json::json!({ "version": env!("CARGO_PKG_VERSION"), "screens": screens, "outputs": outputs });
    serde_json::to_string_pretty(&all).unwrap_or_default()
}

/// Whether the controller layout is in Steam, as JSON: `ready`, `old` or `missing` for each kind.
fn layout() -> String {
    let all = match steam::layout() {
        steam::Layout::Found(parts, own) => {
            let kinds = steam::KINDS.iter().zip(parts).map(|((kind, _), p)| {
                (kind.to_string(), serde_json::json!(format!("{p:?}").to_lowercase()))
            });
            let mut all: serde_json::Map<_, _> = kinds.collect();
            // Steam uses these controllers' own layouts in place of TV Mode's.
            all.insert("own_layouts".into(), serde_json::json!(own));
            serde_json::Value::Object(all)
        }
        other => serde_json::json!({ "problem": format!("{other:?}") }),
    };
    serde_json::to_string_pretty(&all).unwrap_or_default()
}

/// A TV outline; its screen fills in while Big Picture is on the TV.
fn tray_icon(on: bool) -> TrayIcon {
    const N: i32 = 32;
    let mut px = vec![0u8; (N * N * 4) as usize];
    for y in 0..N {
        for x in 0..N {
            let body = (2..30).contains(&x) && (5..23).contains(&y);
            let inner = (5..27).contains(&x) && (8..20).contains(&y);
            let stand = (10..22).contains(&x) && (25..28).contains(&y);
            let c = if inner {
                if on { [255, 199, 31, 255] } else { [0, 0, 0, 0] }
            } else if body || stand {
                [237, 237, 239, 255]
            } else {
                [0, 0, 0, 0]
            };
            let i = ((y * N + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&c);
        }
    }
    TrayIcon::rgba(N as u32, N as u32, px)
}
