//! A small program that is linked statically, so that it starts in an image that holds nothing else: it does one
//! thing a test wants done inside a box and says how it went.
use std::os::unix::fs::MetadataExt;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    // The two that say nothing of their own: what comes in goes out as it is, and an end with a code.
    match words[..] {
        ["pass"] => {
            std::io::copy(&mut std::io::stdin().lock(), &mut std::io::stdout().lock()).unwrap();
            return;
        }
        ["end", code] => std::process::exit(code.parse().unwrap_or(2)),
        _ => {}
    }
    let said = match words[..] {
        // SAFETY: reads a number and can't fail.
        ["id"] => Ok(unsafe { libc_getuid() }.to_string()),
        ["write", path, text] => std::fs::write(path, text).map(|()| "written".to_string()),
        ["read", path] => std::fs::read_to_string(path).map(|text| text.trim().to_string()),
        ["give", path, user] => std::os::unix::fs::chown(path, user.parse().ok(), None)
            .and_then(|()| std::fs::metadata(path))
            .map(|is| format!("given, and it belongs to {}", is.uid())),
        ["there", path] => Ok(std::path::Path::new(path).exists().to_string()),
        ["remove", path] => std::fs::remove_file(path).map(|()| "removed".to_string()),
        ["env", name] => Ok(std::env::var(name).unwrap_or_else(|_| "not set".into())),
        ["where"] => std::env::current_dir().map(|folder| folder.display().to_string()),
        ["wait", seconds] => {
            std::thread::sleep(std::time::Duration::from_secs(seconds.parse().unwrap_or(0)));
            Ok("waited".to_string())
        }
        _ => Err(std::io::Error::other(
            "id, write PATH TEXT, read PATH, give PATH USER, there PATH, env NAME, where, wait SECONDS, pass or end CODE",
        )),
    };
    match said {
        Ok(said) => println!("{said}"),
        Err(e) => {
            println!("refused: {}", e.kind());
            std::process::exit(1);
        }
    }
}

unsafe extern "C" {
    #[link_name = "getuid"]
    fn libc_getuid() -> u32;
}
