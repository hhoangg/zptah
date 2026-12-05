//! One-time cleanup of the retired ticket scoring settings. Ticket scoring used
//! to keep its AI assessor config (runner, model and an Anthropic API key) in
//! `contributors-ai.json` in the app data directory. Nothing reads it any more,
//! so the app removes it at startup instead of leaving a stored key behind.
use std::io::ErrorKind;
use std::path::Path;

const FILE: &str = "contributors-ai.json";

/// Removes `<data_dir>/contributors-ai.json` when it exists. Returns whether a
/// file was removed; a missing file is not an error.
pub fn remove(data_dir: &Path) -> std::io::Result<bool> {
    match std::fs::remove_file(data_dir.join(FILE)) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_the_file_once_and_keeps_its_neighbours() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), "{}").unwrap();
        std::fs::write(dir.path().join("clickup-config.json"), "{}").unwrap();
        assert!(remove(dir.path()).unwrap());
        assert!(!dir.path().join(FILE).exists());
        assert!(dir.path().join("clickup-config.json").exists());
        assert!(!remove(dir.path()).unwrap());
    }

    #[test]
    fn a_missing_folder_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!remove(&dir.path().join("absent")).unwrap());
    }
}
