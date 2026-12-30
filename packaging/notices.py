"""Writes the licences of all that is linked into a released cardboard into the folder that is named.

    python3 packaging/notices.py TARGET DIR

crates.txt has those of the Rust packages, each text once with the packages it is of. rust-library.html is the
Rust toolchain's own list for its standard library. A package without a licence file ends it with 1.
"""

import json
import pathlib
import shutil
import subprocess
import sys


CODE = (".rs", ".c", ".h", ".py", ".sh")


def said(*command):
    return subprocess.run(command, check=True, capture_output=True, text=True).stdout


def main(target, folder):
    folder = pathlib.Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    linked = said("cargo", "tree", "--locked", "--target", target, "-e", "normal,no-proc-macro", "--prefix", "none",
                  "--format", "{p}")
    linked = {tuple(line.split()[:2]) for line in linked.splitlines() if line.strip()}
    packages = json.loads(said("cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target))
    texts, listed, without = {}, [], []
    for package in sorted(packages["packages"], key=lambda p: p["name"]):
        name = f"{package['name']} {package['version']}"
        if package["source"] is None or (package["name"], "v" + package["version"]) not in linked:
            continue
        listed.append(f"{name}: {package['license']}, {package['repository']}")
        beside = pathlib.Path(package["manifest_path"]).parent
        found = [file for file in sorted(beside.rglob("*")) if file.is_file() and file.suffix not in CODE
                 and file.name.lower().startswith(("licen", "copying", "copyright", "notice", "unlicense"))]
        if not found:
            without.append(name)
        for file in found:
            texts.setdefault(file.read_text(encoding="utf-8").strip(), []).append(
                f"{name} ({file.relative_to(beside)})")
    if without or not listed:
        sys.exit(f"no licence file in: {', '.join(without) or 'anything, since nothing was found'}")
    line = "=" * 100
    parts = ["The Rust packages that are linked into cardboard, and their licences.\n\n" + "\n".join(listed)]
    parts += [f"{line}\n{', '.join(of)}\n{line}\n\n{text}" for text, of in texts.items()]
    (folder / "crates.txt").write_text("\n\n".join(parts) + "\n", encoding="utf-8")
    library = pathlib.Path(said("rustc", "--print", "sysroot").strip()) / "share/doc/rust/COPYRIGHT-library.html"
    shutil.copyfile(library, folder / "rust-library.html")
    print(f"{len(listed)} packages, {len(texts)} texts")


main(*sys.argv[1:])
