//! The released program carries two others: a bubblewrap, for the systems whose own is older than the sandboxes need or is not
//! there, and the server of files of a box with a kernel of its own.

fn main() {
    carries("CARDBOARD_BWRAP", "carried");
    carries("CARDBOARD_VIRTIOFSD", "carried_server");
}

/// Has the program carry the file that this variable names, where it is set.
fn carries(variable: &str, known_by: &str) {
    println!("cargo::rustc-check-cfg=cfg({known_by})");
    println!("cargo::rerun-if-env-changed={variable}");
    let Some(named) = std::env::var_os(variable).filter(|path| !path.is_empty()) else { return };
    let path = std::fs::canonicalize(&named).unwrap_or_else(|e| panic!("{variable} names {named:?}: {e}"));
    println!("cargo::rerun-if-changed={}", path.display());
    println!("cargo::rustc-env={variable}_FILE={}", path.display());
    println!("cargo::rustc-cfg={known_by}");
}
