#![windows_subsystem = "windows"]

mod battery;
mod config;
mod cover;
mod engine;
mod games;
mod games_page;
mod help;
mod i18n;
mod keyboard;
mod note;
mod overlay;
mod menu;
mod mixer;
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
    // Draws what shows on the TV into a picture file: `--overlay menu out.bmp`. Nothing opens.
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
        ..AppSpec::new("Bigger Picture", room::SIZE, ui::App::new, ui::view)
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
    let spec = TraySpec::new(ID, "Bigger Picture", tray_icon(false)).tooltip("Bigger Picture").menu(tray_menu());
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
                    t.set_tooltip(if s.active { i18n::t("Bigger Picture: Big Picture is on the TV") } else { "Bigger Picture" });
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
        TrayItem::action("open", t("Open Bigger Picture")),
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
            // Steam uses these controllers' own layouts in place of Bigger Picture's.
            all.insert("own_layouts".into(), serde_json::json!(own));
            serde_json::Value::Object(all)
        }
        other => serde_json::json!({ "problem": format!("{other:?}") }),
    };
    serde_json::to_string_pretty(&all).unwrap_or_default()
}

fn overlay_picture(name: &str, path: &str) -> Result<(), String> {
    use engine::Place;
    use note::{Icon, Note};
    use i18n::{t, tf};
    let s = String::from;
    let menu = |game: bool| menu::Content {
        game: game.then(|| s("Hollow Knight: Silksong")),
        more: s(if game { "1 h 12 min" } else { "" }),
        battery: Some(battery::Charge::exact(82, false)),
        clock: s("21:47"),
        places: [&[Place::Game][..usize::from(game)], &[Place::BigPicture, Place::Desktop]].concat(),
        here: 0,
        sound: s("JBL Quantum 360 Wireless Game"),
        sounds: 2,
        volume: Some(62),
        owner: None,
    };
    let program = |key: &str, name: &str, volume, muted| mixer::Program { key: key.into(), name: name.into(), volume, muted };
    let programs = || {
        vec![
            program(mixer::ALL, t("Everything"), 62, false),
            program(mixer::GAME, "Hollow Knight: Silksong", 45, false),
            program("discord", "Discord", 100, false),
            program("music", "Spotify", 30, true),
            program("steam", "Steam", 100, false),
            program("windows", t("Windows sounds"), 0, false),
        ]
    };
    let tell = |icon, title: &str, more: &str| note::picture(&Note::new(icon, title, more), path);
    let made = match name {
        "menu" => menu::picture(&menu(true), (0, 0), path),
        "menu-end" => menu::picture(&menu(true), (1, 1), path),
        "menu-no-game" => menu::picture(&menu(false), (0, 1), path),
        "menu-long" => {
            let mut m = menu(true);
            m.battery = Some(battery::Charge::step(0));
            m.game = Some(s("A game whose name goes on for longer than anyone would ever want to read on a TV"));
            m.sound = s("An output with a name that is far too long to be shown whole");
            menu::picture(&m, (0, 2), path)
        }
        "menu-charging" => {
            let mut m = menu(true);
            m.battery = Some(battery::Charge::exact(15, true));
            menu::picture(&m, (0, 0), path)
        }
        "mixer" => menu::mixer_picture(&menu(true), programs(), 1, path),
        "mixer-end" => menu::mixer_picture(&menu(true), programs(), 5, path),
        "mixer-muted" => menu::mixer_picture(&menu(true), programs(), 3, path),
        "mixer-alone" => menu::mixer_picture(&menu(false), programs()[..1].to_vec(), 0, path),
        "cover" => {
            let c = cover::Content {
                tv: s(""),
                picture: (s("Smart TV Pro"), config::Mode { w: 2560, h: 1440, hz: 120 }.to_string()),
                sound: (s("JBL Quantum 360 Wireless Game"), s(t("Sound on the headset"))),
            };
            cover::picture(&c, path)
        }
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

/// The logo, as in assets/bigger-picture.svg; its screen lights up while Big Picture is on the TV.
fn tray_icon(on: bool) -> TrayIcon {
    const N: usize = 32;
    const SAMPLES: usize = 4;
    let mut px = vec![0u8; N * N * 4];
    for (i, out) in px.chunks_exact_mut(4).enumerate() {
        let (mut sum, mut hits) = ([0u32; 3], 0);
        for s in 0..SAMPLES * SAMPLES {
            // Where this sample falls on the 96 by 96 drawing.
            let at = |p: usize, s: usize| (p as f32 + (s as f32 + 0.5) / SAMPLES as f32) * 96.0 / N as f32;
            if let Some(c) = logo_at(at(i % N, s % SAMPLES), at(i / N, s / SAMPLES), on) {
                sum = [sum[0] + c[0] as u32, sum[1] + c[1] as u32, sum[2] + c[2] as u32];
                hits += 1;
            }
        }
        if hits > 0 {
            let alpha = hits * 255 / (SAMPLES * SAMPLES) as u32;
            out.copy_from_slice(&[(sum[0] / hits) as u8, (sum[1] / hits) as u8, (sum[2] / hits) as u8, alpha as u8]);
        }
    }
    TrayIcon::rgba(N as u32, N as u32, px)
}

/// The colour of the logo at a point, or nothing outside its rounded square.
fn logo_at(x: f32, y: f32, on: bool) -> Option<[u8; 3]> {
    // The drawing mirrors both ways, so only its top left quarter is measured.
    let (mx, my) = (x.min(96.0 - x), y.min(96.0 - y));
    let inside = |left: f32, top: f32, r: f32| {
        mx >= left && my >= top && (left + r - mx).max(0.0).hypot((top + r - my).max(0.0)) <= r
    };
    if !inside(0.0, 0.0, 22.0) {
        return None;
    }
    // A corner: down the side, round a quarter circle and along the top. Thicker than in the
    // file, because the tray shows it small.
    let to_corner = if mx < 21.0 && my < 24.0 {
        ((mx - 21.0).hypot(my - 24.0) - 8.0).abs()
    } else {
        let side = (mx - 13.0).hypot(my - my.clamp(24.0, 33.0));
        let top = (mx - mx.clamp(21.0, 35.0)).hypot(my - 16.0);
        side.min(top)
    };
    Some(if to_corner <= 6.0 {
        if x < 48.0 { [255, 199, 31] } else { [239, 61, 86] }
    } else if inside(29.0, 34.0, 6.0) {
        if on { [247, 250, 251] } else { [100, 128, 143] }
    } else {
        [20, 35, 44]
    })
}
