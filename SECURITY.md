# Security

A box limits the damage of mistakes, and of an agent that was talked into something by what it read. One that shares this
machine's kernel is not a safe place for code you believe was written to break out. For that there is a box with a kernel
of its own, `cardboard create BOX --boundary vm`, which a box for an agent is by itself where the machine can give it one. No wall is
proof, and nobody outside this project has looked at this one: [docs/risks.md](docs/risks.md) says which box is for which risk.

What holds a box is in [docs/boundary.md](docs/boundary.md): namespaces, no rights in the kernel, a filter on calls,
and limits. What it may reach is in [docs/gate.md](docs/gate.md). In short:

- A command in a box sees the image's system, your folder under a layer of the box's own, and nothing else of this
  machine. Of this machine's variables it sees those given with `--env` alone, beside what the image sets and what a
  program needs to find the box's own proxy, and of its other folders those given with `--tool`.
- It has no network unless you give one. With `--network` it reaches everything this machine can reach except this
  machine's own localhost and the addresses at which a cloud tells a machine its secrets, and nothing reaches it. With `--allow` it reaches the hosts you name.
- With `--secret NAME@HOST` the value never enters the box. cardboard, outside it, puts the value into requests
  to that host alone, over a connection on which the host has shown a certificate this machine trusts. To read
  those requests it ends the box's side of the connection with a certificate from an authority that is made for the
  one command.
- With `--request` a host is reached for the requests that are named and no others. The body of a request that may
  be made is not looked into.
- `--as-root` is root over the box's own layer and over nothing of this machine.
- An image is unpacked in a sandbox that can write to its own folder alone, and each part is held against the
  checksum the registry named. A registry is trusted to name the image you asked for: ask by checksum
  (`name@sha256:...`) where that matters, or name the key it is to be signed by, with `--signed-by`: then nothing
  of it is taken unless it was signed with `cosign sign --key`. A signature that somebody made by signing in, without a
  key, is not checked.

Don't list folders with credentials under `--tool`. `~/.cargo` can hold a registry token; `~/.cargo/bin` is enough.

Please report a way out of a box privately, through "Report a vulnerability" on the repository's Security tab.

## Checking a release

Each archive of a release after 0.1.0 has a `.sigstore.json` beside it. It says that the file was made by the release workflow of
this repository, at a tag, and [cosign](https://github.com/sigstore/cosign) checks it:

```console
$ cosign verify-blob cardboard-VERSION-TARGET.tar.gz --bundle cardboard-VERSION-TARGET.tar.gz.sigstore.json \
    --certificate-identity-regexp '^https://github.com/jaeminbird/cardboard/\.github/workflows/release\.yml@refs/tags/v' \
    --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

`install.sh` checks the checksum alone, which comes from the same place as the file.
