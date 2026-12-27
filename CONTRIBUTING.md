# Contributing

## How we work

1. **Branch.** Every feature and every fix gets a topic branch of its own, starting at `main`. The name says what kind it is, for example `feat/circling`, `fix/shortcut-names` or `docs/contributing`. Nobody pushes to `main` directly.
2. **Commit.** Messages look like `<type>: <description>`, for example `fix: stop listening when the keys are let go in any order`.
3. **Merge request.** Open one for each branch. It says what changes for the user and how it was tested. If it needs another branch first, that branch is its target: GitLab changes the target to `main` once the other one is merged.
4. **Release.** When enough has come together, we write the release notes and add a version tag, see [Releases](#releases).

## Develop

With [Nix](https://nixos.org), `nix develop` opens a shell with everything the project needs.

```sh
nix develop
cargo test
cargo clippy --all-targets -- -D warnings
cargo deny check
```

Whenever the interface between the app and the GNOME extension changes, count up `VERSION` in `extension/extension.js` and `OVERLAY_VERSION` in `src/desktop/gnome.rs`. They must be the same.

The test with the real speech models is described in [`tests/offline_speech.rs`](tests/offline_speech.rs). The earlier desktop test app is in [`prototypes/gnome-probe`](prototypes/gnome-probe).

## Releases

Every release has a version tag, which follows [semantic versioning](https://semver.org), for example `0.6.0` without a `v` in front. The middle number grows with new features, and the last one with fixes only.

1. On a branch, add the release notes at the top of [`CHANGELOG.md`](CHANGELOG.md), in the style of the other entries: a title, a sentence or two that sum up the release in plain words, a very short list of changes, and the link that compares it with the version before.
2. On the same branch, set the version in `Cargo.toml`, `Cargo.lock`, `extension/metadata.json` and `README.md`.
3. Once that is merged, tag the newest commit of `main`. The tag's message is the heading of the entry:

   ```sh
   git switch main && git pull
   git tag -a 0.6.0 -m "0.6.0 · <title>"
   git push origin 0.6.0
   ```
