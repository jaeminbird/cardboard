//! The released program carries a bubblewrap of its own, for the systems whose own is older than the sandboxes need
//! or is not there. `SHAKETABLE_BWRAP` names it when the program is built: a bubblewrap that is linked statically, as
//! the release workflow makes one. Built without it, the program uses the system's bubblewrap and has no other.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(carried)");
    println!("cargo::rerun-if-env-changed=SHAKETABLE_BWRAP");
    let Some(named) = std::env::var_os("SHAKETABLE_BWRAP").filter(|path| !path.is_empty()) else { return };
    let path = std::fs::canonicalize(&named).unwrap_or_else(|e| panic!("SHAKETABLE_BWRAP names {named:?}: {e}"));
    println!("cargo::rerun-if-changed={}", path.display());
    println!("cargo::rustc-env=SHAKETABLE_BWRAP_FILE={}", path.display());
    println!("cargo::rustc-cfg=carried");
}
