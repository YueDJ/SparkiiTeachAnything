//! 平台相关的小调用集中在这里，避免 Windows 专属命令散落在业务代码里。

use std::path::Path;

#[cfg(target_os = "windows")]
pub fn open_folder(path: &Path) {
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

#[cfg(target_os = "macos")]
pub fn open_folder(path: &Path) {
    let _ = std::process::Command::new("open").arg(path).spawn();
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn open_folder(path: &Path) {
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}
