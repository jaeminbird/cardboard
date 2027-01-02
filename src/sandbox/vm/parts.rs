//! What a virtual machine is made of: the program that runs it and its kernel, which are fetched once from those who publish
//! them, and the server of files, which this program carries.

use super::during;
use crate::fetch;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The variable that names a folder with all three parts in it, in place of those that are fetched and carried.
pub const FOLDER: &str = "CARDBOARD_VM";

/// The parts by their names, in such a folder and in the one where cardboard keeps them.
pub const RUNS: &str = "cloud-hypervisor";
pub const SERVES: &str = "virtiofsd";
pub const KERNEL: &str = "kernel";

/// The server of files that the released program carries, as it was built for it.
#[cfg(carried_server)]
static CARRIED: &[u8] = include_bytes!(env!("CARDBOARD_VIRTIOFSD_FILE"));
#[cfg(not(carried_server))]
static CARRIED: &[u8] = &[];

/// A part that is fetched: its name here, where it is published, and its checksum.
struct Published {
    name: &'static str,
    at: &'static str,
    sum: &'static str,
}

/// The kernel that was built for this release of cardboard, by its checksum: `packaging/kernel.sh` makes it, and a build that is
/// no release's takes the one that Cloud Hypervisor publishes, which knows no IPv6.
const OURS: Option<&str> = option_env!("CARDBOARD_KERNEL_SUM");

macro_rules! of_this_release {
    ($processor:literal) => {
        concat!(
            "https://github.com/jaeminbird/cardboard/releases/download/v",
            env!("CARGO_PKG_VERSION"),
            "/cardboard-v",
            env!("CARGO_PKG_VERSION"),
            "-",
            $processor,
            "-kernel.gz"
        )
    };
}

/// The kernel of this release, or another one where there is none.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
const fn kernel(ours: &'static str, at: &'static str, sum: &'static str) -> Published {
    match OURS {
        Some(sum) => Published { name: KERNEL, at: ours, sum },
        None => Published { name: KERNEL, at, sum },
    }
}

#[cfg(target_arch = "x86_64")]
const PUBLISHED: [Published; 2] = [
    Published {
        name: RUNS,
        at: "https://github.com/cloud-hypervisor/cloud-hypervisor/releases/download/v55.0/cloud-hypervisor-static",
        sum: "sha256:ce7133bf535ed5a4e2a63ea1f26025445a5b1241f73ddfb81ff2fbcb2e803a59",
    },
    kernel(
        of_this_release!("x86_64"),
        "https://github.com/cloud-hypervisor/linux/releases/download/ch-release-v7.2.8-20261223/bzImage-x86_64",
        "sha256:e9ddc7a90e57e9b193b8b00c9ab2d4df979f161277db9a912104f2e4c6330cdf",
    ),
];

#[cfg(target_arch = "aarch64")]
const PUBLISHED: [Published; 2] = [
    Published {
        name: RUNS,
        at: "https://github.com/cloud-hypervisor/cloud-hypervisor/releases/download/v55.0/cloud-hypervisor-static-aarch64",
        sum: "sha256:446de7552dacc83bc86d1137e7ffa7c2d204cdda4850eac4f2d2666d63c0f697",
    },
    kernel(
        of_this_release!("aarch64"),
        "https://github.com/cloud-hypervisor/linux/releases/download/ch-release-v7.2.8-20261223/Image-arm64.gz",
        "sha256:51add7531f96006c048d0f7e22d481831216430a1f580fb7114af5b1d2013bcb",
    ),
];

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const PUBLISHED: [Published; 0] = [];

/// The parts of a virtual machine that lie on this one.
#[derive(Debug, Clone)]
pub struct Parts {
    pub runs: PathBuf,
    pub serves: PathBuf,
    pub kernel: PathBuf,
}

/// Where the fetched parts of this version of cardboard are kept: another version may want others.
fn kept() -> Result<PathBuf, String> {
    let which = crate::kept::hash(PUBLISHED.map(|part| part.sum));
    Ok(crate::store::home()?.join("vm").join(which))
}

/// The parts, where all of them are here.
pub fn here() -> Result<Parts, String> {
    let named = std::env::var_os(FOLDER).filter(|named| !named.is_empty()).map(PathBuf::from);
    let folder = named.clone().map_or_else(kept, Ok)?;
    let lacks = |part: &&str| !folder.join(part).is_file();
    let wanted: &[&str] = if named.is_some() || CARRIED.is_empty() { &[RUNS, KERNEL, SERVES] } else { &[RUNS, KERNEL] };
    let lacking: Vec<&str> = wanted.iter().copied().filter(|part| lacks(part)).collect();
    if named.is_some() && !lacking.is_empty() {
        return Err(format!("{FOLDER} names {}, which has no {}", folder.display(), lacking.join(" and no ")));
    }
    if lacking.iter().any(|part| *part != SERVES) {
        return Err("the parts of a virtual machine are not here: `cardboard vm pull` fetches them".to_string());
    }
    let serves = match lacking.is_empty() && (named.is_some() || CARRIED.is_empty()) {
        true => folder.join(SERVES),
        false if CARRIED.is_empty() => {
            return Err(format!(
                "the released cardboard carries the server of files that a virtual machine takes, and this one was built \
                 without: put {SERVES} into {}",
                folder.display()
            ));
        }
        false => crate::kept::written_out(SERVES, CARRIED)?,
    };
    let whole = |path: PathBuf| fs::canonicalize(&path).map_err(during(path.display()));
    Ok(Parts { runs: whole(folder.join(RUNS))?, serves: whole(serves)?, kernel: whole(folder.join(KERNEL))? })
}

/// Whether all that may be missing is what is published, and is fetched with the first box for an agent.
pub fn lacks_what_is_published() -> bool {
    let named = std::env::var_os(FOLDER).is_some_and(|named| !named.is_empty());
    let serves = !CARRIED.is_empty() || kept().is_ok_and(|kept| kept.join(SERVES).is_file());
    here().is_err() && !named && serves && !PUBLISHED.is_empty()
}

/// The parts, and those that are published are fetched first where only they are missing.
pub fn here_or_fetched(says: &dyn Fn(&str)) -> Result<Parts, String> {
    match lacks_what_is_published() {
        true => pull(says).and_then(|_| here()),
        false => here(),
    }
}

/// Fetches the parts that are not here yet, holds each against its checksum, and says where they lie.
pub fn pull(says: &dyn Fn(&str)) -> Result<PathBuf, String> {
    if PUBLISHED.is_empty() {
        return Err("no virtual machine is published for a processor like this one's".to_string());
    }
    let folder = kept()?;
    fs::create_dir_all(&folder).map_err(during(folder.display()))?;
    for part in PUBLISHED.iter().filter(|part| !folder.join(part.name).is_file()) {
        says(&format!("fetching {}", part.at));
        let new = folder.join(format!(".{}-{}", part.name, std::process::id()));
        let fetched = fetches(part, &new).and_then(|()| match part.name {
            KERNEL => unpacks(&new),
            _ => runs_from_now_on(&new),
        });
        let put = fetched.and_then(|()| fs::rename(&new, folder.join(part.name)).map_err(during(folder.display())));
        if put.is_err() {
            let _ = fs::remove_file(&new);
        }
        put?;
    }
    Ok(folder)
}

fn fetches(part: &Published, into: &Path) -> Result<(), String> {
    let mut c = Command::new("curl");
    c.args(["-fsSL", "--proto", "=https", "--proto-redir", "=https", "--connect-timeout", "20", "--retry", "3"]);
    let o = c.arg("-o").arg(into).arg("--url").arg(part.at).stdin(Stdio::null()).output();
    let o = o.map_err(|e| format!("curl, which fetches: {e}"))?;
    if !o.status.success() {
        let said = String::from_utf8_lossy(&o.stderr).trim().to_string();
        return Err(format!("{} could not be fetched: {}", part.at, said.lines().last().unwrap_or("curl said nothing")));
    }
    match fetch::checksum(into)? {
        sum if sum == part.sum => Ok(()),
        other => Err(format!("{} is {other} and not {}, so it is not used", part.at, part.sum)),
    }
}

fn runs_from_now_on(file: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).map_err(during(file.display()))
}

/// Unpacks a kernel that is published packed, so that no machine has to do that for itself each time it starts.
fn unpacks(file: &Path) -> Result<(), String> {
    let whole = fs::read(file).map_err(during(file.display()))?;
    let packed = packed(&whole).ok_or("the kernel is not packed as one is that is published")?;
    let mut c = Command::new("gzip");
    let mut gzip = c.arg("-dcq").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let gzip = gzip.as_mut().map_err(|e| format!("gzip, which unpacks the kernel: {e}"))?;
    let (to, from) = (gzip.stdin.take(), gzip.stdout.take());
    let (mut to, mut from) = to.zip(from).ok_or("gzip has no input")?;
    let mut kernel = vec![];
    std::thread::scope(|both| {
        both.spawn(move || _ = to.write_all(packed));
        from.read_to_end(&mut kernel)
    })
    .map_err(during("the kernel"))?;
    const DONE_WITH_A_WARNING: i32 = 2;
    let ended = gzip.wait().map_err(during("gzip"))?;
    let done = [Some(0), Some(DONE_WITH_A_WARNING)].contains(&ended.code());
    let whole = done && (kernel.starts_with(b"\x7fELF") || kernel.get(56..60) == Some(b"ARM\x64"));
    if !whole {
        return Err("the kernel did not unpack".to_string());
    }
    fs::write(file, kernel).map_err(during(file.display()))
}

/// What is packed in a kernel: all of a file that is that alone, and of one that unpacks itself the part that its header names.
fn packed(whole: &[u8]) -> Option<&[u8]> {
    const GZIP: [u8; 2] = [0x1f, 0x8b];
    if whole.starts_with(&GZIP) {
        return Some(whole);
    }
    let number = |at: usize| Some(u32::from_le_bytes(whole.get(at..at + 4)?.try_into().ok()?) as usize);
    let sectors = whole.get(0x1f1).map(|sectors| if *sectors == 0 { 4 } else { usize::from(*sectors) })?;
    let begins = (sectors + 1) * 512 + number(0x248)?;
    whole.get(begins..begins.checked_add(number(0x24c)?)?).filter(|part| part.starts_with(&GZIP))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_packed_in_a_kernel_is_found_by_its_header_and_no_other_file_is_taken_for_one() {
        let mut kernel = vec![0u8; 4096];
        kernel[0x1f1] = 1;
        kernel[0x248..0x24c].copy_from_slice(&100u32.to_le_bytes());
        kernel[0x24c..0x250].copy_from_slice(&6u32.to_le_bytes());
        kernel[1124..1130].copy_from_slice(&[0x1f, 0x8b, 1, 2, 3, 4]);
        assert_eq!(packed(&kernel), Some(&[0x1f, 0x8b, 1, 2, 3, 4][..]));
        kernel[0x24c..0x250].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(packed(&kernel), None, "a part that is longer than the file");
        assert_eq!(packed(b"<html>not found</html>"), None);
        assert_eq!(packed(&[0x1f, 0x8b, 9]), Some(&[0x1f, 0x8b, 9][..]));
    }
}
