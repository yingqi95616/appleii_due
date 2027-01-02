//! Disk image discovery and menu state shared by the terminal and X11
//! frontends (port of the Arduino sketch's `getdskfile()` / `file_list()`).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub const MAX_ENTRIES: usize = 20;
const NAME_WIDTH: usize = 36;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum MenuKey {
    Up,
    Down,
    Left,
    Right,
    Digit(u8),
    Enter,
    Escape,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum MenuInput {
    Key(MenuKey),
    Quit,
}

#[derive(Clone, Debug)]
pub enum MenuOutcome {
    Selected(PathBuf),
    Skipped,
    Quit,
}

pub struct DiskMenu {
    entries: Vec<PathBuf>,
    selected: usize,
    drive: usize,
}

impl DiskMenu {
    pub fn new(entries: &[PathBuf], drive: usize) -> Self {
        Self {
            entries: entries.to_vec(),
            selected: 0,
            drive,
        }
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn title(&self) -> String {
        format!("CHOOSE AN IMAGE FOR DISK {}. [ESC]=SKIP", self.drive)
    }

    pub fn rows(&self) -> Vec<String> {
        self.entries
            .iter()
            .enumerate()
            .map(|(i, path)| {
                let raw = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.to_string_lossy().into_owned())
                    .to_ascii_uppercase();
                let name: String = raw.chars().take(NAME_WIDTH).collect();
                format!("{:>2}. {}", i + 1, name)
            })
            .collect()
    }

    pub fn handle_key(&mut self, key: MenuKey) -> Option<MenuOutcome> {
        match key {
            MenuKey::Up | MenuKey::Left => {
                if !self.entries.is_empty() {
                    self.selected = if self.selected == 0 {
                        self.entries.len() - 1
                    } else {
                        self.selected - 1
                    };
                }
            }
            MenuKey::Down | MenuKey::Right => {
                if !self.entries.is_empty() {
                    self.selected = (self.selected + 1) % self.entries.len();
                }
            }
            MenuKey::Digit(digit) => {
                let index = (digit as usize).saturating_sub(1);
                if index < self.entries.len() {
                    self.selected = index;
                }
            }
            MenuKey::Enter => {
                if self.entries.is_empty() {
                    return Some(MenuOutcome::Skipped);
                }
                return Some(MenuOutcome::Selected(
                    self.entries[self.selected].clone(),
                ));
            }
            MenuKey::Escape => return Some(MenuOutcome::Skipped),
        }
        None
    }
}

fn is_disk_image(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "dsk" | "do" | "po" | "nib"
    )
}

fn scan_dir(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_file() && is_disk_image(&path) {
            if !out.contains(&path) {
                out.push(path);
            }
        }
    }
}

/// Find disk images in the default `disks/` directory next to the working
/// directory or executable, matching the Arduino sketch's SD-card picker.
pub fn discover_disk_images() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        let d = cwd.join("disks");
        if d.is_dir() {
            dirs.push(d);
        }
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            let d = parent.join("disks");
            if d.is_dir() && !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }

    let mut images = Vec::new();
    for dir in dirs {
        scan_dir(&dir, &mut images);
    }
    images.sort_by(|a, b| {
        let an = a
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let bn = b
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        an.cmp(&bn)
    });
    images.truncate(MAX_ENTRIES);
    images
}

pub fn load_selected(machine: &mut crate::machine::Machine, drive_index: usize, path: &Path) {
    match machine.disk.load(drive_index, path) {
        Ok(()) => println!("Drive {}: loaded {}", drive_index + 1, path.display()),
        Err(e) => eprintln!("Drive {}: {e}", drive_index + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_menu_navigation_and_selection() {
        let disks = vec![
            PathBuf::from("disks/A.dsk"),
            PathBuf::from("disks/B.po"),
            PathBuf::from("disks/C.nib"),
        ];
        let mut menu = DiskMenu::new(&disks, 1);
        assert!(menu.rows()[0].contains("A.DSK"));
        assert!(menu.handle_key(MenuKey::Down).is_none());
        assert_eq!(menu.selected(), 1);
        assert!(menu.handle_key(MenuKey::Up).is_none());
        assert_eq!(menu.selected(), 0);
        assert!(menu.handle_key(MenuKey::Up).is_none());
        assert_eq!(menu.selected(), 2);
        assert!(menu.handle_key(MenuKey::Digit(2)).is_none());
        assert_eq!(menu.selected(), 1);
        assert!(menu.handle_key(MenuKey::Digit(9)).is_none());
        assert_eq!(menu.selected(), 1);
        assert!(menu.handle_key(MenuKey::Down).is_none());
        assert_eq!(menu.selected(), 2);
        match menu.handle_key(MenuKey::Enter) {
            Some(MenuOutcome::Selected(p)) => assert_eq!(p, PathBuf::from("disks/C.nib")),
            other => panic!("unexpected outcome: {:?}", other),
        }
        assert!(matches!(menu.handle_key(MenuKey::Escape), Some(MenuOutcome::Skipped)));
    }

    #[test]
    fn disk_extensions_are_recognized() {
        assert!(is_disk_image(Path::new("Foo.DSK")));
        assert!(is_disk_image(Path::new("Foo.po")));
        assert!(is_disk_image(Path::new("Foo.nib")));
        assert!(is_disk_image(Path::new("Foo.do")));
        assert!(!is_disk_image(Path::new("Foo.txt")));
    }
}
