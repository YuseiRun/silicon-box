use std::{
    fs,
    path::{Path, PathBuf},
};

/// Find a qcow2 VM image in `dir` (prefers `vm.qcow2`) and return it
/// together with its virtual size in bytes.
pub fn find_vm(dir: &Path) -> Option<(PathBuf, u64)> {
    let mut candidates: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "qcow2"))
        .collect();
    candidates.sort();

    if let Some(pos) = candidates
        .iter()
        .position(|path| path.file_name() == Some("vm.qcow2".as_ref()))
    {
        let vm = candidates.remove(pos);
        candidates.insert(0, vm);
    }

    candidates
        .into_iter()
        .find_map(|path| qcow2_virtual_size(&path).map(|size| (path, size)))
}

/// Read the virtual size straight from the qcow2 header (offset 24, u64 BE).
pub fn qcow2_virtual_size(path: &Path) -> Option<u64> {
    use std::io::Read;
    let mut file = fs::File::open(path).ok()?;
    let mut header = [0u8; 32];
    file.read_exact(&mut header).ok()?;
    if &header[0..4] != b"QFI\xfb" {
        return None;
    }
    Some(u64::from_be_bytes(header[24..32].try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_virtual_size_and_finds_vm() {
        let dir =
            std::env::temp_dir().join(format!("silicon-box-disk-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let path = dir.join("vm.qcow2");
        let mut header = vec![0u8; 32];
        header[0..4].copy_from_slice(b"QFI\xfb");
        header[4..8].copy_from_slice(&3u32.to_be_bytes());
        header[24..32].copy_from_slice(&(7u64 << 30).to_be_bytes());
        fs::write(&path, &header).unwrap();

        assert_eq!(qcow2_virtual_size(&path), Some(7 << 30));
        let (found, size) = find_vm(&dir).unwrap();
        assert_eq!(found, path);
        assert_eq!(size, 7 << 30);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ignores_non_qcow2_files() {
        let dir =
            std::env::temp_dir().join(format!("silicon-box-disk-test2-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("notes.txt"), "hi").unwrap();
        assert!(find_vm(&dir).is_none());
        fs::remove_dir_all(&dir).unwrap();
    }
}
