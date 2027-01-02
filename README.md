# SaeOS userland

Init, shell, services, utilities and crypto adapters for [SaeOS](https://github.com/sae-os/distribution).

## Development

Follow the [distribution build guide](https://github.com/sae-os/distribution/blob/main/docs/build.md).
Edit this project at `sources/userland` and run the following from the distribution root.

```sh
make defconfig
make userspace
```

The base programs use `no_std`. The separate `dev-tools` package uses the
static Rust standard library. Build it with `make dev-tools` and run its
host tests with `cargo test -p saeos-dev-tools` at the distribution root.

Run `reuse lint` here. Send patches to saeos-devel@googlegroups.com as the
[development guide](https://github.com/sae-os/distribution/blob/main/docs/development.md)
describes, or open a pull request in this repository. For linked changes, test
the combined workspace and name the related series or pull requests.

The [MAINTAINERS](https://github.com/sae-os/distribution/blob/main/MAINTAINERS)
file of the distribution lists who looks after this repository.

## Licensing

See [AUTHORS](AUTHORS), [AGPL-3.0-only](LICENSE) and [file-level terms](REUSE.toml).
