//! What the machine is, as the OS console's `fetch` reports it: the kernel's system-information pages (readable by any program), shared by the terminal and the Settings page.
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use metallium_programs::*;

fn name(a: u64, b: u64) -> String {
    let bytes: Vec<u8> = a
        .to_le_bytes()
        .iter()
        .chain(b.to_le_bytes().iter())
        .copied()
        .take_while(|&c| c != 0)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn cpu_name(midr: u64) -> String {
    let (implementer, part) = (midr >> 24 & 0xff, midr >> 4 & 0xfff);
    match (implementer, part) {
        (0x00, _) | (0x51, _) => "QEMU virtual CPU".to_string(),
        (0x41, 0xd03) => "Cortex-A53".to_string(),
        (0x41, 0xd05) => "Cortex-A55".to_string(),
        (0x41, 0xd07) => "Cortex-A57".to_string(),
        (0x41, 0xd08) => "Cortex-A72".to_string(),
        (0x41, 0xd0b) => "Cortex-A76".to_string(),
        (0x41, p) => format!("ARM part {p:#x}"),
        (i, p) => format!("implementer {i:#x} part {p:#x}"),
    }
}

/// Milliseconds since boot.
pub fn now_ms() -> u32 {
    let hz = svc(SYSINFO, 0, 0, 0, 0, 0)[5].max(1);
    (ticks() * 1000 / hz) as u32
}

/// The rows of the summary (label, value). `screen` is the display's size.
pub fn rows(screen: (i32, i32)) -> Vec<(&'static str, String)> {
    let sys = |page: u64| svc(SYSINFO, page, 0, 0, 0, 0);
    let (s0, s1, dev) = (sys(0), sys(1), sys(19));
    let secs = ticks() / s0[5].max(1);
    let (gpu, disk) = if dev[0] as i64 == 0 {
        (name(dev[1], dev[2]), name(dev[3], dev[4]))
    } else {
        ("virtio-gpu".to_string(), "virtio-blk".to_string())
    };
    let iommu = if s1[1] != 0 {
        format!("Arm SMMUv3, {} devices confined", s1[2])
    } else {
        "none".to_string()
    };
    alloc::vec![
        ("KERNEL", "Metallium-OS 0.1 aarch64 microkernel".to_string()),
        (
            "UPTIME",
            format!("{}h {}m {:02}s", secs / 3600, secs / 60 % 60, secs % 60)
        ),
        ("CPU", format!("{}x {}", s0[4], cpu_name(s0[1]))),
        ("GPU", format!("{} {}x{}", gpu, screen.0, screen.1)),
        (
            "RAM",
            format!(
                "{} MiB / {} MiB",
                (s0[2] - s0[3]) * 4096 >> 20,
                s0[2] * 4096 >> 20
            )
        ),
        ("STORAGE", disk),
        ("IOMMU", iommu),
        (
            "TASKS",
            format!("{} running, {} driver restarts", s1[3], s1[4])
        ),
    ]
}
