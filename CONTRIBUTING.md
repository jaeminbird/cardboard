# Contributing

The most useful thing you can send is something that did not work in a box and works in a container: an image
that does not start, a package manager that stops as root, a program that the filter on calls breaks. Say the
image, the command and what `cardboard machine` prints.

For code, [`AGENTS.md`](AGENTS.md) says where things are and what to run. Pull requests written with an AI tool are
welcome if you say so and have read them.

## Releasing

For each release:

1. Set the version in `Cargo.toml`, run `cargo check` so that `Cargo.lock` follows, and give `CHANGELOG.md` a
   heading in exactly this form: `## X.Y.Z, YYYY-MM-DD`. The release notes are cut from under it.
2. Merge to `main` and wait for CI. Run the release workflow by hand on `main` (`gh workflow run release.yml`):
   without a tag it does everything but publish, on x86-64, on ARM64 and on the Ubuntu before.
3. Tag `vX.Y.Z` on `main` with a message (`git tag -m "cardboard X.Y.Z" vX.Y.Z`) and push the tag. The workflow
   checks that the tag is the version, builds a static program for both architectures with the bubblewrap it
   carries, puts the licenses of all that is in it into the release file and bubblewrap's source beside it, signs
   each archive, makes a draft release with a checksum for each, installs from the draft as a user would, and
   publishes it only then.

Before 1.0, a new minor version may change options, messages and where things are kept, and the changelog says so
when it does.
