# Contributing

## How we work

1. **Branch.** Every feature and every fix gets a topic branch of its own, starting at `main`. The name says what kind it is, for example `feat/circling`, `fix/shortcut-names` or `docs/contributing`. Nobody pushes to `main` directly.
2. **Commit.** Messages look like `<type>: <description>`, for example `fix: stop listening when the keys are let go in any order`.
3. **Merge request.** Open one for each branch. It says what changes for the user and how it was tested. If it needs another branch first, that branch is its target: GitLab changes the target to `main` once the other one is merged.
4. **Release.** When enough has come together, we write the release notes and add a version tag, see [Releases](#releases).

## Develop

With [Nix](https://nixos.org), `nix develop` opens a shell with everything the project needs. With [direnv](https://direnv.net), that happens by itself when you enter the folder.

```sh
nix develop
just setup    # once: install the Git hooks
just check    # look for mistakes in the Rust code
just test     # run the tests, or e.g. `just test history`
just coverage # run the tests and show how much of the code they reach
just lint     # run all hooks on all files
just build    # build the package, as it gets installed
just clean    # delete what builds and tests leave behind
```

Run `just` to see all recipes.

[prek](https://prek.j178.dev) runs the hooks in [`.pre-commit-config.yaml`](.pre-commit-config.yaml) before each commit. They check the format of the files and the commit message, and look for passwords and keys. When a hook changes a file, the commit stops: add the file and commit again. Never skip the hooks with `--no-verify`.

GitLab runs the same checks for each merge request, scans the whole history for passwords and keys, and reports known vulnerabilities in the Rust packages. If the app changes, it also runs the tests and builds the package. On `main` it runs the tests again and measures how much of the code they reach, for the coverage badge. The [automatic test](docs/automatic-test.md) doesn't count there, so the parts that need a real desktop show a low number. A commit that changes only documents can be pushed without a pipeline: `git push -o ci.skip`.

Whenever the interface between the app and the GNOME extension changes, count up `VERSION` in `extension/extension.js` and `OVERLAY_VERSION` in `src/desktop/gnome.rs`. They must be the same.

`nix run .#automatic-test` tests every feature in a desktop that nobody sees, see [`docs/automatic-test.md`](docs/automatic-test.md). The test with the real speech models is described in [`tests/offline_speech.rs`](tests/offline_speech.rs). The earlier desktop test app is in [`prototypes/gnome-probe`](prototypes/gnome-probe).

## Releases

Adding a version tag makes GitLab create the [release](https://gitlab.com/fabio-totti-05/linux-buddy/-/releases) with the notes from the changelog, so the two are always identical. It also builds a `.deb` and an `.rpm` package with `just packages` and [nFPM](https://nfpm.goreleaser.com), stores them in the [package registry](https://gitlab.com/fabio-totti-05/linux-buddy/-/packages) and links them from the release. The tag follows [semantic versioning](https://semver.org), for example `0.6.0` without a `v` in front. The middle number grows with new features, and the last one with fixes only.

1. On a branch, add the release notes at the top of [`CHANGELOG.md`](CHANGELOG.md), in the style of the other entries: a title, a sentence or two that sum up the release in plain words, a very short list of changes, and the link that compares it with the version before.
2. On the same branch, set the version in `Cargo.toml`, `Cargo.lock`, `extension/metadata.json` and `README.md`.
3. Once that is merged, tag the newest commit of `main`. The tag's message is the heading of the entry:

   ```sh
   git switch main && git pull
   git tag -a 0.6.0 -m "0.6.0 · <title>"
   git push origin 0.6.0
   ```

GitLab stops with an error if the changelog has no entry for the tag, or if `Cargo.toml` names another version. Then remove the tag, correct the files and tag again.
