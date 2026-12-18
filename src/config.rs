//! The folder for the program's own files: `%APPDATA%\rsst\` (design D43). Plain text, written whole.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

/// `%APPDATA%\rsst`, `None` when Windows gives no such folder.
pub fn dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("rsst"))
}

/// The text of file `name` in the folder. `None`: there is no file, or it cannot be read.
pub fn read(name: &str) -> Option<String> {
    fs::read_to_string(dir()?.join(name)).ok()
}

/// Saves `text` as file `name`. Empty `text` removes the file: nothing differs from the defaults then.
/// The file is written beside its final name and renamed, so a crash never leaves half a file.
pub fn write(name: &str, text: &str) -> Result<(), String> {
    let Some(dir) = dir() else {
        return Err("Windows gives no settings folder (APPDATA).".to_owned());
    };
    let path = dir.join(name);
    if text.is_empty() {
        return match fs::remove_file(&path) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{name}.tmp"));
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}
