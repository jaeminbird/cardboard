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
        // Says in a file that it listens, waits until it is told to end, and says in a second file that it was.
        ["until-told", path] => {
            // SAFETY: the handler sets a flag and nothing else.
            unsafe {
                signal(15, told as extern "C" fn(i32) as usize);
                signal(2, told as extern "C" fn(i32) as usize);
            }
            std::fs::write(format!("{path}.listens"), "").unwrap();
            while !TOLD.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            std::fs::write(path, "told to end").unwrap();
            return;
        }
        // Listens on a port of the box, and says the same line to whoever connects.
        ["serve", port] => {
            let listener = std::net::TcpListener::bind(("127.0.0.1", port.parse().unwrap())).unwrap();
            for connection in listener.incoming() {
                let _ = std::io::Write::write_all(&mut connection.unwrap(), b"from the box\n");
            }
            return;
        }
        // Says in a file that it is there, and then hears no word to end.
        ["deaf", path] => {
            // SAFETY: 1 is the word for a signal that is not to be heard.
            unsafe { signal(15, 1) };
            std::fs::write(path, "").unwrap();
            std::thread::sleep(std::time::Duration::from_secs(60));
            return;
        }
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
        // Asks the proxy a box is told of for a way to a host and port, and says the first line of its answer.
        ["connect", place] => connect(place),
        ["listens", port] => {
            std::net::TcpListener::bind(("0.0.0.0", port.parse().unwrap())).map(|_| "listens".to_string())
        }
        // The address a name has, asked as a program asks that knows of no proxy.
        ["lookup", name] => Ok(match std::net::ToSocketAddrs::to_socket_addrs(&(name.to_string(), 80u16)) {
            Ok(mut found) => found.next().map_or("no address".to_string(), |at| at.ip().to_string()),
            Err(_) => "no address".to_string(),
        }),
        ["wait", seconds] => {
            std::thread::sleep(std::time::Duration::from_secs(seconds.parse().unwrap_or(0)));
            Ok("waited".to_string())
        }
        _ => Err(std::io::Error::other(
            "id, write PATH TEXT, read PATH, give PATH USER, there PATH, remove PATH, env NAME, where, connect HOST:PORT, \
             wait SECONDS, pass, end CODE, serve PORT, until-told PATH or deaf PATH",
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

fn connect(place: &str) -> std::io::Result<String> {
    use std::io::{BufRead, Read, Write};
    let mut proxy = std::net::TcpStream::connect(("127.0.0.1", 3128))?;
    proxy.write_all(format!("CONNECT {place} HTTP/1.1\r\nHost: {place}\r\n\r\n").as_bytes())?;
    let mut answer = std::io::BufReader::new(proxy);
    let mut first = String::new();
    answer.read_line(&mut first)?;
    // A way that was opened stays open. A refusal is closed once it has said why, which is what a program in a box
    // is told.
    if first.contains(" 200 ") {
        return Ok(first.trim().to_string());
    }
    let mut rest = String::new();
    answer.take(4096).read_to_string(&mut rest)?;
    let told = rest.split_once("\r\n\r\n").map_or("", |(_, body)| body.trim());
    Ok(format!("{}: {told}", first.trim()))
}

static TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn told(_: i32) {
    TOLD.store(true, std::sync::atomic::Ordering::Relaxed);
}

unsafe extern "C" {
    #[link_name = "getuid"]
    fn libc_getuid() -> u32;
    fn signal(number: i32, handler: usize) -> usize;
}
