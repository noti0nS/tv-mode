#![windows_subsystem = "windows"]

mod config;
mod cover;
mod ending;
mod engine;
mod games;
mod games_page;
mod help;
mod i18n;
mod keyboard;
mod note;
mod overlay;
mod panel;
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
/// A copy that tries things out on stand-in windows runs beside the real one.
const TRYING_ID: &str = "io.tv-mode.trying";

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // `--lang pt-BR` shows everything in that language, for one run.
    if let Some(i) = args.iter().position(|a| a == "--lang") {
        let code = args.get(i + 1).cloned().unwrap_or_default();
        if !i18n::force(&code) {
            eprintln!("There is no language called {code:?}.");
            std::process::exit(1);
        }
        args.drain(i..i + 2);
    }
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
    // Draws what shows on the TV into a picture file: `--overlay panel out.bmp`. Nothing opens.
    if let Some(i) = args.iter().position(|a| a == "--overlay") {
        let name = args.get(i + 1).map_or("", String::as_str);
        if let Err(e) = overlay_picture(name, args.get(i + 2).map_or("overlay.bmp", String::as_str)) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    let background = args.iter().any(|a| a == "--background");
    let tooling = args.iter().any(|a| a.starts_with("--") && a != "--background");
    if !tooling && !rune::single_instance(if sys::trying_out() { TRYING_ID } else { ID }) {
        return;
    }

    let mut app = rune::App::new(AppSpec::<ui::App> {
        min_size: Some(room::SIZE),
        scenes: ui::SCENES,
        fonts: theme::FONTS,
        families: theme::FAMILIES,
        setup: Some(|a, waker| a.games.cache = Some(rune::ImageCache::new(waker))),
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

    let saved = config::settings().unwrap_or_default();
    i18n::choose(&saved.language);
    let (tx, rx) = mpsc::channel::<Cmd>();
    let handle = app.handle();
    let for_ui = tx.clone();
    let later = handle.clone();
    // Read here as well as by the engine, so the window does not open in the wrong colours.
    let (theme, language) = (saved.theme, saved.language);
    handle.update(move |a, _| {
        (a.cfg.theme, a.cfg.language) = (theme, language);
        a.send = Some(for_ui);
        a.later = Some(Arc::new(move |f: ui::Change| later.update(move |a, _| f(a))));
    });
    shortcuts::watch(tx.clone());

    let tray: Arc<Mutex<Option<Tray>>> = Arc::default();
    let (tray_app, tray_tx) = (handle.clone(), tx.clone());
    let spec = TraySpec::new(ID, "TV Mode", tray_icon(false)).tooltip("TV Mode").menu(tray_menu());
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
    let for_engine = tx.clone();
    let worker = std::thread::spawn(move || {
        let spoken = std::cell::Cell::new(i18n::code());
        let out = move |out| match out {
            Out::Config(c) => {
                if spoken.replace(i18n::code()) != i18n::code()
                    && let Some(t) = tray_state.lock().unwrap().as_ref()
                {
                    t.set_menu(tray_menu());
                }
                handle.update(move |a, _| a.cfg = c)
            }
            Out::Snapshot(s) => {
                if let Some(t) = tray_state.lock().unwrap().as_ref() {
                    let _ = t.set_icon(tray_icon(s.active));
                    t.set_tooltip(if s.active { i18n::t("TV Mode: Big Picture is on the TV") } else { "TV Mode" });
                }
                handle.update(move |a, _| a.snap = s);
            }
            Out::Toast(n) => note::tell(n),
            Out::Quit => handle.quit(),
        };
        engine::run(rx, for_engine, out, move || window.is_visible())
    });
    app.run();
    // Covers an end that did not come from the tray, so screens are never left moved.
    let _ = tx.send(Cmd::Quit);
    let _ = worker.join();
    tray.lock().unwrap().take();
}

fn tray_menu() -> Vec<TrayItem> {
    use i18n::t;
    vec![
        TrayItem::action("open", t("Open TV Mode")),
        TrayItem::Separator,
        TrayItem::action("start", t("Big Picture on the TV")),
        TrayItem::action("desktop", t("Big Picture or desktop")),
        TrayItem::action("sound", t("Switch sound")),
        TrayItem::action("keyboard", t("Controller keyboard")),
        TrayItem::Separator,
        TrayItem::action("quit", t("Quit")),
    ]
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

fn overlay_picture(name: &str, path: &str) -> Result<(), String> {
    use note::{Icon, Note};
    use i18n::{t, tf};
    use shortcuts::Button;
    let s = String::from;
    let panel = |place: usize, sound: usize, game: bool| panel::Content {
        title: s(if game { "Hollow Knight: Silksong" } else { "Big Picture" }),
        more: s(if game { "1 h 12 min" } else { "" }),
        battery: Some(2),
        clock: s("21:47"),
        places: [&[t("Game")][..usize::from(game)], &["Big Picture", t("Desktop")]].concat().into_iter().map(s).collect(),
        place,
        sounds: vec![s("Smart TV Pro"), s("JBL Quantum 360 Wireless Game")],
        sound: Some(sound),
        volume: Some(62),
        keys: vec![(Button::Up, s("Snipping Tool")), (Button::B, s(t("End the session")))],
        hint: s(t("Let go of Xbox to keep playing.")),
    };
    let tell = |icon, title: &str, more: &str| note::picture(&Note::new(icon, title, more), path);
    let made = match name {
        "panel" => panel::picture(&panel(0, 1, true), path),
        "panel-desktop" => panel::picture(&panel(2, 0, true), path),
        "panel-no-game" => panel::picture(&panel(0, 0, false), path),
        "panel-many" => {
            let mut p = panel(1, 1, true);
            p.battery = Some(1);
            p.title = s("A game whose name goes on for longer than anyone would ever want to read");
            p.keys = shortcuts::BUTTONS.iter().map(|(b, n)| (*b, format!("Something on {n}"))).collect();
            panel::picture(&p, path)
        }
        "cover" => {
            let c = cover::Content {
                tv: s(""),
                picture: (s("Smart TV Pro"), config::Mode { w: 2560, h: 1440, hz: 120 }.to_string()),
                sound: (s("JBL Quantum 360 Wireless Game"), s(t("Sound on the headset"))),
            };
            cover::picture(&c, path)
        }
        "ending" => ending::picture(Some("Hollow Knight: Silksong"), path),
        "ending-no-game" => ending::picture(None, path),
        "note" => tell(Icon::None, t("Big Picture is not open"), ""),
        "note-sound" => tell(Icon::Sound, t("Sound is on the headset"), &tf("{name} was turned on", &[("name", "JBL Quantum 360")])),
        "note-no-sound" => tell(Icon::NoSound, t("The headset is turned off"), t("The sound is on the TV")),
        "note-picture" => tell(Icon::Picture, t("The game is on the TV now"), &tf("It had opened on {screen}", &[("screen", "VG259Q5A")])),
        "note-no-picture" => tell(Icon::NoPicture, t("The TV is not answering yet"), t("Big Picture moves there by itself when it does")),
        "note-battery" => tell(Icon::Battery, t("Controller battery is low"), t("Charge it, or change the batteries")),
        _ => return Err(format!("There is no overlay called {name:?}.")),
    };
    made.map_err(|e| e.to_string())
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
