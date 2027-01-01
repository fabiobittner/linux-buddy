# Contributing

## How we work

1. **Branch** from `main` for each topic, for example `feat/circling` or `fix/shortcut-names`.
2. **Commit** with messages like `fix: stop listening when the keys are let go`.
3. **Merge request:** say what changes for the user and how it was tested. If it needs another branch first, that branch is its target.

## Develop

[Nix](https://nixos.org) provides all tools:

```sh
nix develop
just setup    # once: install the Git hooks
just check    # look for mistakes in the Rust code
just test     # run the tests, or e.g. `just test history`
just coverage # run the tests and show how much of the code they reach
just tryout   # try the arrow in the browser
just lint     # run all hooks on all files
just build    # build the package, as it gets installed
just clean    # delete what builds and tests leave behind
```

The hooks in [`.pre-commit-config.yaml`](.pre-commit-config.yaml) run before each commit. If one changes a file, add the file and commit again. Never skip them with `--no-verify`. GitLab repeats the checks for each merge request, and GitHub for each push to `main`.

- **Extension:** when its interface to the app changes, count up `VERSION` in `extension/extension.js` and `OVERLAY_VERSION` in `src/desktop/gnome.rs`. They must be the same.
- **Licenses:** new files are under the license of the project. If you add something from others, name its author and license in `REUSE.toml`, and get the license text with `reuse download --all`.
- **Security:** API keys belong in the keyring only. Claude's answers are untrusted: check coordinates, show text as plain text, and never run anything from them.
- **Pipelines:** `.gitlab-ci.yml` and `.github/workflows/pipeline.yml` do the same. If you change one, change the other, too.
- **Tool versions:** some jobs name them in these two files. After `just update`, compare them with those in `nix develop`.
- **More tests:** the [automatic test](docs/automatic-test.md) of every feature, and [`tests/offline_speech.rs`](tests/offline_speech.rs) with the real speech models
- **Look and movement of the arrow:** `just tryout` opens a page with controls for them. It runs the code of the extension, so changes there show after a reload, and it follows the accent color of GNOME. To keep what you like, press "Copy the values" and put them into `extension/look.js` and `extension/chase.js`. The voice behind the sound wave is made up there.

## Releases

Versions follow [semantic versioning](https://semver.org), without a `v` in front.

1. On a branch, add the notes at the top of [`CHANGELOG.md`](CHANGELOG.md), in the style of the other entries, and set the version in `Cargo.toml`, `Cargo.lock` and `extension/metadata.json`.
2. Once that is merged, tag `main`. The remotes are called `gitlab` and `github` here:

   ```sh
   git switch main && git pull
   git tag -a 0.6.0 -m "0.6.0 · <title>"
   git push gitlab 0.6.0
   git push github 0.6.0
   ```

GitLab and GitHub then each build the packages and create a release with the notes. If it stops with an error, the versions or the changelog don't match the tag: remove the tag, correct the files and tag again.
