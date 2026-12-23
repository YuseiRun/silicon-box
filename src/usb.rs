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
    scan_dir(Path::new("/sys/bus/usb/devices"))
}

/// Enumerate USB devices under a sysfs-like directory.
fn scan_dir(base: &Path) -> Vec<UsbDevice> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(base: &Path, name: &str, files: &[(&str, &str)]) {
        let dir = base.join(name);
        fs::create_dir_all(&dir).unwrap();
        for (file, value) in files {
            fs::write(dir.join(file), value).unwrap();
        }
    }

    #[test]
    fn scan_reads_sysfs_entries() {
        let base =
            std::env::temp_dir().join(format!("silicon-box-usb-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        // a normal device with manufacturer, product and geometry
        entry(
            &base,
            "2-1",
            &[
                ("idVendor", "1234\n"),
                ("idProduct", "abcd\n"),
                ("manufacturer", "Acme\n"),
                ("product", "Webcam\n"),
                ("busnum", "2\n"),
                ("devpath", "1\n"),
                ("speed", "480\n"),
            ],
        );
        // an interface entry is skipped
        entry(
            &base,
            "2-1:1.0",
            &[("idVendor", "1234"), ("idProduct", "abcd")],
        );
        // a root hub is skipped
        entry(
            &base,
            "1-1",
            &[
                ("idVendor", "0000"),
                ("idProduct", "0001"),
                ("bDeviceClass", "09"),
            ],
        );
        // no product id: skipped
        entry(&base, "3-1", &[("idVendor", "9999")]);
        // empty manufacturer falls back to the product name
        entry(
            &base,
            "3-2",
            &[
                ("idVendor", "5678"),
                ("idProduct", "ef01"),
                ("manufacturer", "\n"),
                ("product", "Keyboard\n"),
                ("busnum", "3\n"),
                ("devpath", "2\n"),
            ],
        );
        // a double-digit bus sorts as a number, after bus 3
        entry(
            &base,
            "10-1",
            &[
                ("idVendor", "cccc"),
                ("idProduct", "dddd"),
                ("busnum", "10\n"),
                ("devpath", "1\n"),
            ],
        );
        // nothing but ids: unknown device, sorts first (bus 0)
        entry(&base, "4-1", &[("idVendor", "aaaa"), ("idProduct", "bbbb")]);

        let found = scan_dir(&base);
        let ids: Vec<String> = found.iter().map(UsbDevice::id).collect();
        assert_eq!(
            ids,
            ["aaaa:bbbb", "1234:abcd", "5678:ef01", "cccc:dddd"],
            "sorted by bus number (numerically), unknown bus first"
        );
        assert_eq!(found[0].name, "unknown device");
        assert_eq!(found[0].display(), "aaaa:bbbb  unknown device");
        assert_eq!(found[0].bus, "");
        assert_eq!(found[1].name, "Acme Webcam");
        assert_eq!(found[1].display(), "1234:abcd  Acme Webcam  [480M]");
        assert_eq!(found[1].bus, "2");
        assert_eq!(found[1].port, "1");
        assert_eq!(found[1].speed, "480");
        assert_eq!(found[2].name, "Keyboard");
        assert_eq!(found[2].display(), "5678:ef01  Keyboard");
        assert_eq!(found[2].bus, "3");
        assert_eq!(found[2].port, "2");

        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn scan_of_a_missing_directory_is_empty() {
        assert!(scan_dir(Path::new("/nonexistent/silicon-box/usb")).is_empty());
    }

    #[test]
    fn scan_runs_on_this_host() {
        // the real sysfs path: empty on macOS/Windows, whatever is plugged in
        // on Linux - the call must simply not panic
        let _ = scan();
    }
}
