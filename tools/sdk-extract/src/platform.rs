#![cfg(unix)]
//! Unix implementations of symlink creation and file modes.
//! This module is only compiled on Unix targets (see `mod platform`
//! gating in main.rs), so `std::os::unix` never appears in code that
//! type-checks for Windows.

use std::fs;
use std::io;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;

pub fn make_symlink(target: &str, link: &Path) -> io::Result<()> {
    symlink(target, link)
}

pub fn set_file_mode(path: &Path, mode: u32) {
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
}
