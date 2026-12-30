//! Where boxes and the layers they stand on are kept: in the user's own data folder, in files, with nothing running
//! when no command runs.

use std::fs;
use std::path::{Path, PathBuf};

/// `$XDG_DATA_HOME/cardboard`, or `~/.local/share/cardboard`.
pub fn home() -> Result<PathBuf, String> {
    let dir = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir =
        dir.or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share"))).ok_or("HOME isn't set")?;
    let home = dir.join("cardboard");
    if !home.exists() {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    }
    Ok(home)
}

/// A name that is safe as a folder's and easy to type: letters, digits, and `.`, `_`, `-` and `:` after the first.
pub fn named(what: &str, name: &str) -> Result<(), String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-:".contains(c);
    let ok = name.len() <= 100 && name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.chars().all(plain);
    match ok {
        true => Ok(()),
        false => Err(format!("`{name}` can't be the name of {what}: letters and digits, and . _ - : after the first")),
    }
}

/// The folders in a folder, by name.
pub fn folders(of: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(of)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

/// The time now, as a reader of a list wants it: this machine's own.
pub fn now() -> String {
    let mut text = [0u8; 40];
    // SAFETY: the calls write into the values that are handed to them and nowhere else, and never past their ends.
    let len = unsafe {
        let seconds = libc::time(std::ptr::null_mut());
        let mut parts: libc::tm = std::mem::zeroed();
        libc::localtime_r(&raw const seconds, &raw mut parts);
        libc::strftime(text.as_mut_ptr().cast(), text.len(), c"%Y-%m-%d %H:%M:%S %z".as_ptr(), &raw const parts)
    };
    String::from_utf8_lossy(&text[..len]).into_owned()
}

/// The time now, as a program that reads a record wants it: the same wherever it is read, to the thousandth of a
/// second, as `2026-12-28T13:03:22.123Z`.
pub fn moment() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let (days, of_day) = (now.as_secs() / 86_400, now.as_secs() % 86_400);
    let (year, month, day) = date(days as i64);
    let (hour, minute, second) = (of_day / 3600, of_day % 3600 / 60, of_day % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{:03}Z", now.subsec_millis())
}

/// The date of a day counted from the first of January 1970, by the calendar's own rule: 146097 days make 400
/// years, and a year is counted from the first of March, so that the day a leap year adds comes last.
pub fn date(days: i64) -> (i32, u8, u8) {
    let days = days + 719_468;
    let (era, of_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    ((year_of_era + era * 400 + i64::from(month <= 2)) as i32, month as u8, day as u8)
}

/// Takes the lock on an open file or folder where nobody holds it, for as long as that stays open.
pub fn taken(lock: &fs::File) -> bool {
    use std::os::fd::AsRawFd;
    // SAFETY: an open file of the caller's, which is asked for and not waited for.
    unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 }
}

/// A folder that is made where it is not there, and held for as long as what is handed back lives. Nothing where
/// somebody else holds it.
pub fn held(folder: &Path) -> Result<Option<fs::File>, String> {
    use std::os::unix::fs::MetadataExt;
    let during = |e: std::io::Error| format!("{}: {e}", folder.display());
    for _ in 0..64 {
        match fs::create_dir_all(folder) {
            Err(e)
                if e.kind() == std::io::ErrorKind::AlreadyExists && fs::metadata(folder).map_or(true, |is| is.is_dir()) =>
            {
                continue;
            }
            made => made.map_err(during)?,
        }
        let Ok(held) = fs::File::open(folder) else { continue };
        let ours = taken(&held);
        let same = |one: fs::Metadata, other: fs::Metadata| (one.dev(), one.ino()) == (other.dev(), other.ino());
        if ours && held.metadata().and_then(|one| Ok(same(one, fs::metadata(folder)?))).unwrap_or(false) {
            return Ok(Some(held));
        }
    }
    Ok(None)
}

/// Deletes a folder that may hold what its owner gave no write bit, and what an overlay left unreadable.
pub fn remove(dir: &Path) {
    if fs::remove_dir_all(dir).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound || dir.symlink_metadata().is_ok()) {
        let _ = std::process::Command::new("chmod").args(["-R", "u+rwX", "--"]).arg(dir).output();
        let _ = fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_has_its_date() {
        assert_eq!(date(0), (1970, 1, 1));
        assert_eq!(date(59), (1970, 3, 1));
        assert_eq!((date(19_782), date(19_783)), ((2024, 2, 29), (2024, 3, 1)));
        assert_eq!((date(20_818), date(20_819)), ((2026, 12, 31), (2027, 1, 1)));
        assert_eq!(date(11_016), (2000, 2, 29));
    }

    #[test]
    fn a_folder_that_many_hold_and_remove_by_turns_is_held_by_one_at_a_time() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let folder = std::env::temp_dir().join(format!("cardboard-held-{}", std::process::id()));
        let (inside, times) = (AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|all| {
            for _ in 0..12 {
                all.spawn(|| {
                    for _ in 0..500 {
                        let Some(_held) = held(&folder).unwrap() else { continue };
                        assert_eq!(inside.fetch_add(1, Ordering::SeqCst), 0);
                        times.fetch_add(1, Ordering::SeqCst);
                        inside.fetch_sub(1, Ordering::SeqCst);
                        fs::remove_dir(&folder).unwrap();
                    }
                });
            }
        });
        assert!(times.into_inner() > 0);
        let _ = fs::remove_dir(&folder);
    }

    #[test]
    fn a_moment_is_written_the_same_wherever_it_is_read() {
        let now = moment();
        let shape: String = now.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
        assert_eq!(shape, "0000-00-00T00:00:00.000Z", "{now}");
    }
}
