//! How full the controller is. Windows knows the percentage of controllers on Bluetooth, and of those
//! that speak Xbox's own language by cable or wireless adapter. The others only have XInput's four steps.
use crate::keyboard;
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};
use windows::Gaming::Input::RawGameController;
use windows::System::Power::BatteryStatus;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::*;
use windows::Win32::Foundation::DEVPROPKEY;
use windows::Win32::UI::Input::XboxController::*;
use windows::core::{GUID, HSTRING};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Charge {
    /// 0 to 3: almost empty, low, half full and full.
    pub level: u8,
    /// None when the controller only tells the level.
    pub percent: Option<u8>,
    pub charging: bool,
}

impl Charge {
    pub fn exact(percent: u8, charging: bool) -> Self {
        let percent = percent.min(100);
        let level = match percent {
            0..=10 => 0,
            11..=20 => 1,
            21..=65 => 2,
            _ => 3,
        };
        Self { level, percent: Some(percent), charging }
    }

    pub fn step(level: u8) -> Self {
        Self { level: level.min(3), percent: None, charging: false }
    }

    pub fn low(&self) -> bool {
        self.level <= 1 && !self.charging
    }

    /// Well above low, so a value that wavers around the line does not count.
    pub fn recovered(&self) -> bool {
        self.charging || self.percent.map_or(self.level >= 2, |p| p >= 30)
    }

    /// To compare one that says the percentage with one that does not.
    fn rank(&self) -> (u8, u8) {
        (self.level, self.percent.unwrap_or(0))
    }
}

/// How long a reading is good for.
const FRESH: Duration = Duration::from_secs(10);

static LAST: Mutex<(Option<Charge>, Option<Instant>)> = Mutex::new((None, None));
static READING: AtomicBool = AtomicBool::new(false);

/// The emptiest connected controller, as last read. None with a cable and no battery, or when it does
/// not say. Asking can be slow, so an old reading is replaced in the background.
pub fn now() -> Option<Charge> {
    let (last, at) = *LAST.lock().unwrap_or_else(|e| e.into_inner());
    if at.is_none_or(|t| t.elapsed() >= FRESH) && !READING.swap(true, SeqCst) {
        std::thread::spawn(|| {
            crate::sys::init_com();
            let read = read();
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = (read, Some(Instant::now()));
            READING.store(false, SeqCst);
        });
    }
    last
}

fn read() -> Option<Charge> {
    // Nobody else looks for controllers when no shortcut needs it.
    keyboard::read_pad();
    let pads = keyboard::connected();
    if pads.is_empty() {
        return None;
    }
    pick(&by_bluetooth(), &by_windows(), &by_xinput(&pads))
}

/// The emptiest. The same controller can answer in all three ways, and then the percentage counts.
fn pick(bluetooth: &[Charge], windows: &[Charge], xinput: &[Charge]) -> Option<Charge> {
    let exact = if bluetooth.len() >= windows.len() { bluetooth } else { windows };
    // More of them than percentages: one of these is a controller that only has the steps.
    let steps = if xinput.len() > exact.len() { xinput } else { &[] };
    let least = |all: &[Charge]| all.iter().copied().min_by_key(Charge::rank);
    match (least(exact), least(steps)) {
        // On the same level it may well be the same one.
        (Some(e), Some(s)) => Some(if s.level < e.level { s } else { e }),
        (e, s) => e.or(s),
    }
}

fn by_xinput(pads: &[u32]) -> Vec<Charge> {
    pads.iter()
        .filter_map(|i| {
            let mut b = XINPUT_BATTERY_INFORMATION::default();
            let rc = unsafe { XInputGetBatteryInformation(*i, BATTERY_DEVTYPE_GAMEPAD, &mut b) };
            let known = b.BatteryType == BATTERY_TYPE_ALKALINE || b.BatteryType == BATTERY_TYPE_NIMH;
            (rc == 0 && known).then_some(Charge::step(b.BatteryLevel.0))
        })
        .collect()
}

/// The controllers as Windows' own games see them, with what is left and what fits.
fn by_windows() -> Vec<Charge> {
    static ASKED: AtomicBool = AtomicBool::new(false);
    let Ok(mut all) = RawGameController::RawGameControllers() else { return Vec::new() };
    if !ASKED.swap(true, SeqCst) {
        // The first time, Windows only starts looking for them.
        std::thread::sleep(Duration::from_millis(700));
        match RawGameController::RawGameControllers() {
            Ok(again) => all = again,
            Err(_) => return Vec::new(),
        }
    }
    let one = |i: u32| -> windows::core::Result<Option<Charge>> {
        let b = all.GetAt(i)?.TryGetBatteryReport()?;
        let status = b.Status()?;
        if status == BatteryStatus::NotPresent {
            return Ok(None);
        }
        let (left, whole) = (b.RemainingCapacityInMilliwattHours()?.Value()?, b.FullChargeCapacityInMilliwattHours()?.Value()?);
        Ok(share(left, whole).map(|p| Charge::exact(p, status == BatteryStatus::Charging)))
    };
    (0..all.Size().unwrap_or(0)).filter_map(|i| one(i).ok().flatten()).collect()
}

fn share(left: i32, whole: i32) -> Option<u8> {
    (whole > 0 && left >= 0).then(|| (f64::from(left) / f64::from(whole) * 100.0).round().min(100.0) as u8)
}

// ---------- Bluetooth ----------

const HID_CLASS: &str = "{745a17a0-74d3-11d0-b6fe-00a0c90f57da}";
const BLUETOOTH_CLASS: &str = "{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}";
/// The percentage that Settings shows beside a Bluetooth device.
const BATTERY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };
const CONNECTED: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x83da6326_97a6_4088_9453_a1923f573b29), pid: 15 };

fn by_bluetooth() -> Vec<Charge> {
    let charged: Vec<(Vec<u8>, u8)> = present(BLUETOOTH_CLASS)
        .into_iter()
        .filter(|d| property(*d, &CONNECTED).is_none_or(|c| c.first() != Some(&0)))
        .filter_map(|d| Some((property(d, &DEVPKEY_Device_ContainerId)?, *property(d, &BATTERY)?.first()?)))
        .filter(|(_, percent)| *percent <= 100)
        .collect();
    if charged.is_empty() {
        return Vec::new();
    }
    // Headsets and mice have one too: only what is also a game controller counts.
    let pads: HashSet<Vec<u8>> = present(HID_CLASS)
        .into_iter()
        .filter(|d| property(*d, &DEVPKEY_Device_HardwareIds).is_some_and(|ids| is_controller(&text(&ids))))
        .filter_map(|d| property(d, &DEVPKEY_Device_ContainerId))
        .collect();
    let mut seen = HashSet::new();
    charged.into_iter().filter(|(c, _)| pads.contains(c) && seen.insert(c.clone())).map(|(_, p)| Charge::exact(p, false)).collect()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf16_lossy(&bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>())
}

/// A joystick or a gamepad, as devices describe themselves, or one that XInput reads.
fn is_controller(hardware_ids: &str) -> bool {
    let ids = hardware_ids.to_uppercase();
    ["HID_DEVICE_UP:0001_U:0004", "HID_DEVICE_UP:0001_U:0005", "&IG_"].iter().any(|id| ids.contains(id))
}

/// The devices of a class that are there now.
fn present(class: &str) -> Vec<u32> {
    let (class, how) = (HSTRING::from(class), CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT);
    let mut len = 0;
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut len, &class, how) != CR_SUCCESS || len == 0 {
            return Vec::new();
        }
        let mut ids = vec![0u16; len as usize];
        if CM_Get_Device_ID_ListW(&class, &mut ids, how) != CR_SUCCESS {
            return Vec::new();
        }
        ids.split(|c| *c == 0)
            .filter(|id| !id.is_empty())
            .filter_map(|id| {
                let mut device = 0;
                (CM_Locate_DevNodeW(&mut device, &HSTRING::from_wide(id), CM_LOCATE_DEVNODE_NORMAL) == CR_SUCCESS).then_some(device)
            })
            .collect()
    }
}

fn property(device: u32, key: &DEVPROPKEY) -> Option<Vec<u8>> {
    let (mut kind, mut len) = (DEVPROPTYPE::default(), 0);
    unsafe {
        if CM_Get_DevNode_PropertyW(device, key, &mut kind, None, &mut len, 0) != CR_BUFFER_SMALL {
            return None;
        }
        let mut value = vec![0u8; len as usize];
        (CM_Get_DevNode_PropertyW(device, key, &mut kind, Some(value.as_mut_ptr()), &mut len, 0) == CR_SUCCESS).then_some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_percentage_counts_before_the_steps() {
        let (p, s) = (|n| Charge::exact(n, false), Charge::step);
        assert_eq!(pick(&[], &[], &[]), None);
        assert_eq!(pick(&[], &[], &[s(2)]), Some(s(2)));
        // One controller that answers in every way.
        assert_eq!(pick(&[p(48)], &[p(50)], &[s(1)]), Some(p(48)));
        assert_eq!(pick(&[], &[p(50)], &[s(1)]), Some(p(50)));
        // Two of them, and the one without a percentage is emptier, or is not.
        assert_eq!(pick(&[p(48)], &[], &[s(2), s(0)]), Some(s(0)));
        assert_eq!(pick(&[p(15)], &[], &[s(1), s(3)]), Some(p(15)));
        assert_eq!(pick(&[], &[p(80), p(33)], &[]), Some(p(33)));
    }

    #[test]
    fn low_is_said_once_and_not_while_charging() {
        assert!(Charge::exact(20, false).low() && !Charge::exact(21, false).low());
        assert!(!Charge::exact(5, true).low() && Charge::exact(5, true).recovered());
        assert!(!Charge::exact(22, false).recovered() && Charge::exact(30, false).recovered());
        assert!(Charge::step(1).low() && Charge::step(2).recovered());
    }

    #[test]
    fn what_is_left_is_a_share_of_what_fits() {
        assert_eq!(share(1500, 2000), Some(75));
        assert_eq!(share(2100, 2000), Some(100));
        assert_eq!((share(10, 0), share(-1, 10)), (None, None));
    }

    #[test]
    fn only_game_controllers_are_looked_at() {
        assert!(is_controller("HID\\VID_045E&PID_0B13\0HID_DEVICE_UP:0001_U:0005\0"));
        assert!(is_controller("HID\\{00001812-0000}&Dev&VID_045e&PID_0b13&IG_00\0"));
        assert!(!is_controller("HID\\VID_0ECB\0HID_DEVICE_UP:000B_U:0005\0"));
        assert!(!is_controller("HID_DEVICE_UP:0001_U:0002\0"));
    }

    /// `cargo test this_pc_says -- --ignored --nocapture` with a controller on shows each answer.
    #[test]
    #[ignore = "says what the connected controllers answer"]
    fn this_pc_says() {
        crate::sys::init_com();
        keyboard::read_pad();
        let pads = keyboard::connected();
        println!("XInput {pads:?}: {:?}", by_xinput(&pads));
        println!("Windows: {:?}, of {:?}", by_windows(), RawGameController::RawGameControllers().and_then(|a| a.Size()));
        println!("Bluetooth: {:?}, of {} devices", by_bluetooth(), present(BLUETOOTH_CLASS).len());
        let hid = present(HID_CLASS);
        assert!(!hid.is_empty() && hid.iter().any(|d| property(*d, &DEVPKEY_Device_HardwareIds).is_some_and(|i| text(&i).contains("HID"))));
    }
}
