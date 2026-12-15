---
title: Building Nginized for FreeBSD
description: "Guide to building Nginized from source on FreeBSD."
---

# Building Nginized for FreeBSD

> **Note:** These build instructions are inherited from upstream Zed and adapted for the Nginized fork. Nginized does not currently publish official FreeBSD packages; build from source to get Nginized on FreeBSD.

FreeBSD is not currently a supported platform, so this guide is a work in progress.

## Repository

Clone the [Nginized repository](https://github.com/Ethan-Fung/nginiz-ed).

## Dependencies

- Install the necessary system packages and rustup:

  ```sh
  script/freebsd
  ```

  If preferred, you can inspect [`script/freebsd`](https://github.com/Ethan-Fung/nginiz-ed/blob/main/script/freebsd) and perform the steps manually.

## Building from source

Once the dependencies are installed, you can build Nginized using [Cargo](https://doc.rust-lang.org/cargo/).

For a debug build of the editor:

```sh
cargo run
```

And to run the tests:

```sh
cargo test --workspace
```

In release mode, the primary user interface is the `cli` crate. You can run it in development with:

```sh
cargo run -p cli
```

### WebRTC Notice

Building `webrtc-sys` on FreeBSD currently fails due to missing upstream support and unavailable prebuilt binaries. As a result, collaboration features that depend on WebRTC (audio calls and screen sharing) are temporarily disabled.

See upstream [Issue #15309: FreeBSD Support](https://github.com/zed-industries/zed/issues/15309) and upstream [Discussion #29550: Unofficial FreeBSD port](https://github.com/zed-industries/zed/discussions/29550) for more background. Those links belong to the upstream Zed project, not to Nginized issue trackers.

## Troubleshooting

### Cargo errors claiming that a dependency is using unstable features

Try `cargo clean` and `cargo build`.
