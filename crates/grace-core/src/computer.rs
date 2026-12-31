//! This computer's memory and graphics, asked of the system's own commands,
//! to suggest only AIs that can run on it. Stays on this computer (R7).

use crate::process;
use serde::Serialize;
use std::process::Stdio;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Computer {
    /// `None` when the system didn't say.
    pub memory_gb: Option<f64>,
    pub graphics: Option<String>,
    /// The graphics card's own memory. `None` when it shares the computer's.
    pub graphics_gb: Option<f64>,
}

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

impl Computer {
    /// Whether something that needs this much memory can run here. The
    /// system keeps a little for itself, so 8 GB shows as 7.7.
    pub fn fits(&self, needs_gb: f64) -> bool {
        [self.memory_gb, self.graphics_gb]
            .into_iter()
            .flatten()
            .any(|has| has.ceil() >= needs_gb)
    }
}

/// Asked once: it doesn't change while Grace runs.
pub fn this() -> &'static Computer {
    static THIS: OnceLock<Computer> = OnceLock::new();
    THIS.get_or_init(look)
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let output = process::command(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (output.status.success() && !text.is_empty()).then_some(text)
}

/// Nvidia's own tool, on Windows and Linux: "NVIDIA GeForce RTX 4070, 12282".
#[cfg(not(target_os = "macos"))]
fn nvidia() -> Option<(String, f64)> {
    let args = [
        "--query-gpu=name,memory.total",
        "--format=csv,noheader,nounits",
    ];
    parse_nvidia(&output("nvidia-smi", &args)?)
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn parse_nvidia(text: &str) -> Option<(String, f64)> {
    let cards = text.lines().filter_map(|line| {
        let (name, mb) = line.rsplit_once(',')?;
        Some((
            name.trim().to_string(),
            mb.trim().parse::<f64>().ok()? / 1024.0,
        ))
    });
    cards.max_by(|a, b| a.1.total_cmp(&b.1))
}

#[cfg(windows)]
fn look() -> Computer {
    // The first line is the memory, the next ones the graphics cards.
    const ASK: &str = "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory; \
         (Get-CimInstance Win32_VideoController).Name";
    let said = output(
        "powershell",
        &["-NoProfile", "-NonInteractive", "-Command", ASK],
    );
    let said = said.unwrap_or_default();
    let mut lines = said.lines().map(str::trim);
    let memory_gb = lines.next().and_then(bytes_to_gb);
    with_graphics(memory_gb, lines.next().map(String::from))
}

#[cfg(target_os = "macos")]
fn look() -> Computer {
    let memory_gb = output("sysctl", &["-n", "hw.memsize"]).and_then(|text| bytes_to_gb(&text));
    // Apple's chips have their graphics built in, with the same memory.
    let chip = output("sysctl", &["-n", "machdep.cpu.brand_string"]);
    Computer {
        memory_gb,
        graphics: chip.filter(|name| name.starts_with("Apple")),
        graphics_gb: None,
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn look() -> Computer {
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    with_graphics(parse_meminfo(&info), None)
}

#[cfg(not(target_os = "macos"))]
fn with_graphics(memory_gb: Option<f64>, name: Option<String>) -> Computer {
    let card = nvidia();
    Computer {
        memory_gb,
        graphics_gb: card.as_ref().map(|(_, gb)| *gb),
        graphics: card.map(|(name, _)| name).or(name),
    }
}

#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn bytes_to_gb(text: &str) -> Option<f64> {
    Some(text.trim().parse::<f64>().ok()? / GB)
}

#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
fn parse_meminfo(text: &str) -> Option<f64> {
    let line = text.lines().find(|line| line.starts_with("MemTotal:"))?;
    let kb: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024.0 / GB)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_each_system_says() {
        assert_eq!(bytes_to_gb("8589934592\r"), Some(8.0));
        let info = "MemTotal:       16777216 kB\nMemFree:  1 kB\n";
        assert_eq!(parse_meminfo(info), Some(16.0));
        let two = "NVIDIA T400, 2048\nNVIDIA GeForce RTX 4070, 12288\n";
        assert_eq!(
            parse_nvidia(two),
            Some(("NVIDIA GeForce RTX 4070".into(), 12.0))
        );
        assert_eq!(parse_nvidia("No devices were found"), None);
    }

    #[test]
    fn knows_what_fits() {
        let laptop = Computer {
            memory_gb: Some(7.7),
            ..Computer::default()
        };
        assert!(laptop.fits(8.0));
        assert!(!laptop.fits(9.0));
        let with_card = Computer {
            graphics_gb: Some(12.0),
            ..laptop
        };
        assert!(with_card.fits(12.0));
        // When the system didn't say, nothing is promised.
        assert!(!Computer::default().fits(1.0));
    }

    #[test]
    fn this_computer_says_how_much_memory_it_has() {
        let memory = this().memory_gb.unwrap();
        assert!((1.0..5000.0).contains(&memory), "{memory}");
    }
}
