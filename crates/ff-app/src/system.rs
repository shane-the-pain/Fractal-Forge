// SPDX-License-Identifier: GPL-3.0-or-later

//! What the operating system says about the computer: whether it asks for
//! less motion, and whether it runs on battery. Each call asks the system
//! afresh (it may run a small tool), so callers ask rarely.

/// Whether the system asks apps for less motion: on macOS, System
/// Settings > Accessibility > Display > Reduce motion. Elsewhere, no.
#[cfg(target_os = "macos")]
pub fn reduce_motion() -> bool {
    std::process::Command::new("defaults")
        .args(["read", "com.apple.universalaccess", "reduceMotion"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "1")
}

/// Whether the system asks apps for less motion (only macOS says).
#[cfg(not(target_os = "macos"))]
pub fn reduce_motion() -> bool {
    false
}

/// Whether the computer runs on battery now: `Some(true)` on battery,
/// `Some(false)` on mains power, `None` when the system does not say (a
/// desktop, or a system this does not know how to ask).
#[cfg(target_os = "macos")]
pub fn on_battery() -> Option<bool> {
    let out = std::process::Command::new("pmset")
        .args(["-g", "batt"])
        .output()
        .ok()?;
    parse_pmset(&String::from_utf8_lossy(&out.stdout))
}

/// Whether the computer runs on battery now (see the macOS version).
#[cfg(target_os = "linux")]
pub fn on_battery() -> Option<bool> {
    let supplies = std::fs::read_dir("/sys/class/power_supply").ok()?;
    let mut mains = None;
    for supply in supplies.flatten() {
        let read = |name: &str| {
            std::fs::read_to_string(supply.path().join(name))
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        if read("type") == "Mains" {
            let online = read("online") == "1";
            mains = Some(mains.unwrap_or(false) || online);
        }
    }
    mains.map(|online| !online)
}

/// Whether the computer runs on battery now (this system does not say).
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn on_battery() -> Option<bool> {
    None
}

/// Reads `pmset -g batt`, whose first line says where power comes from:
/// `Now drawing from 'Battery Power'` or `'AC Power'`.
pub fn parse_pmset(text: &str) -> Option<bool> {
    let line = text.lines().next()?;
    if line.contains("'Battery Power'") {
        Some(true)
    } else if line.contains("'AC Power'") || line.contains("'UPS Power'") {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pmset_says_where_power_comes_from() {
        let battery = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t87%; \
                       discharging; 6:12 remaining present: true\n";
        assert_eq!(parse_pmset(battery), Some(true));
        let mains = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t100%; charged\n";
        assert_eq!(parse_pmset(mains), Some(false));
        assert_eq!(parse_pmset(""), None);
        assert_eq!(parse_pmset("something else"), None);
    }

    #[test]
    fn asking_the_system_does_not_fail() {
        // Whatever the answer on this machine, asking works.
        let _ = reduce_motion();
        let _ = on_battery();
    }
}
