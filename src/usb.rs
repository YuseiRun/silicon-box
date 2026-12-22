use std::fs;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct UsbDevice {
    pub vendor: String,
    pub product: String,
    pub name: String,
    pub bus: String,
    pub port: String,
    pub speed: String,
}

impl UsbDevice {
    pub fn id(&self) -> String {
        format!("{}:{}", self.vendor, self.product)
    }

    pub fn display(&self) -> String {
        if self.speed.is_empty() {
            format!("{}  {}", self.id(), self.name)
        } else {
            format!("{}  {}  [{}M]", self.id(), self.name, self.speed)
        }
    }
}

/// Enumerate USB devices from sysfs (root hubs excluded).
pub fn scan() -> Vec<UsbDevice> {
    let base = Path::new("/sys/bus/usb/devices");
    let mut out = Vec::new();

    let Ok(entries) = fs::read_dir(base) else {
        return out;
    };

    for entry in entries.flatten() {
        // skip interface entries (e.g. "2-1:1.0")
        if entry.file_name().to_string_lossy().contains(':') {
            continue;
        }
        let path = entry.path();
        let read = |file: &str| {
            fs::read_to_string(path.join(file))
                .ok()
                .map(|s| s.trim().to_string())
        };

        let (Some(vendor), Some(product)) = (read("idVendor"), read("idProduct")) else {
            continue;
        };
        if read("bDeviceClass").as_deref() == Some("09") {
            continue; // root hub
        }

        let name = match (read("manufacturer"), read("product")) {
            (Some(m), Some(p)) if !m.is_empty() => format!("{m} {p}"),
            (_, Some(p)) if !p.is_empty() => p,
            _ => "unknown device".to_string(),
        };

        out.push(UsbDevice {
            vendor,
            product,
            name,
            bus: read("busnum").unwrap_or_default(),
            port: read("devpath").unwrap_or_default(),
            speed: read("speed").unwrap_or_default(),
        });
    }

    out.sort_by_key(|d| (d.bus.parse::<u32>().unwrap_or(0), d.port.clone()));
    out
}
