//! Helpers shared by the app tests: an app with temp folders and a temp
//! registry, key presses, and fake VM images.

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, registry};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn unique(name: &str) -> String {
    format!(
        "silicon-box-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// An app whose folders all live in one temp directory, removed on drop.
pub struct TempApp {
    pub app: App,
    pub dir: PathBuf,
}

impl Drop for TempApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub fn temp_app(name: &str) -> TempApp {
    let dir = std::env::temp_dir().join(unique(name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let registry = registry::Registry::open_at(&dir.join("registry.db")).ok();
    let mut app = App::with_registry(vec![], registry);
    app.work_dir = Some(dir.join("work"));
    app.vm_dir = dir.join("vms");
    app.iso_dir = dir.join("iso");
    std::fs::create_dir_all(app.work_dir.as_ref().unwrap()).unwrap();
    std::fs::create_dir_all(&app.vm_dir).unwrap();
    std::fs::create_dir_all(&app.iso_dir).unwrap();
    TempApp { app, dir }
}

/// A bare app with no registry (the folder fields still point at a temp dir).
pub fn bare_app(name: &str) -> TempApp {
    let dir = std::env::temp_dir().join(unique(name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = App::with_registry(vec![], None);
    app.work_dir = Some(dir.join("work"));
    app.vm_dir = dir.join("vms");
    app.iso_dir = dir.join("iso");
    std::fs::create_dir_all(app.work_dir.as_ref().unwrap()).unwrap();
    std::fs::create_dir_all(&app.vm_dir).unwrap();
    std::fs::create_dir_all(&app.iso_dir).unwrap();
    TempApp { app, dir }
}

pub fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

pub fn press(app: &mut App, code: KeyCode) {
    app.handle_key(key(code));
}

pub fn ctrl(app: &mut App, c: char) {
    app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
}

/// Write a minimal qcow2 header with the given virtual size in GiB.
pub fn write_qcow2(path: &Path, gib: u64) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let mut header = vec![0u8; 32];
    header[0..4].copy_from_slice(b"QFI\xfb");
    header[24..32].copy_from_slice(&(gib << 30).to_be_bytes());
    std::fs::write(path, header).unwrap();
}
