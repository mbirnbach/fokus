//! Writing files so that a crash, a full disk or a pulled plug never leaves a
//! half-written one behind.

use std::io::{self, Write};
use std::path::Path;

/// Replace `path` with `data`: written next to it first, then swapped in.
pub fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut name = path.as_os_str().to_owned();
    name.push(".tmp");
    let tmp = Path::new(&name);
    let written = std::fs::File::create(tmp).and_then(|mut f| {
        f.write_all(data)?;
        f.sync_all()
    });
    let done = written.and_then(|_| std::fs::rename(tmp, path));
    if done.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_the_file_and_leaves_nothing_else() {
        let dir = std::env::temp_dir().join(format!("fokus-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.json");
        write(&path, b"one").unwrap();
        write(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        // A folder that isn't there: an error, and nothing left behind.
        assert!(write(&dir.join("no/b.json"), b"x").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
