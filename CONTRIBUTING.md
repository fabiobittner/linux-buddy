# Contributing

## How we work

1. **Branch** from `main` for each topic, for example `feat/circling` or
   `fix/shortcut-names`.
2. **Commit** with messages like `fix: stop listening when the keys are let go`.
3. **Pull request** on
   [GitHub](https://github.com/fabiobittner/linux-buddy/pulls): say what changes
   for the user and how it was tested. If it needs another branch first, that
   branch is its target.
4. **After the merges,** update the copy on GitLab, once for all of them. Its
   pipeline then measures the coverage, which uses some of the monthly minutes.
   The remotes are called `github` and `gitlab` here:

   ```sh
   git switch main && git pull github main
   git push gitlab main
   ```

## Develop

[Nix](https://nixos.org) provides all tools:

```sh
nix develop
just setup    # once: install the Git hooks
just check    # look for mistakes in the Rust code
just test     # run the tests, or e.g. `just test history`
just coverage # run the tests and show how much of the code they reach
just dev      # run the app from this folder instead of the installed one
just dev-window # the same on a small GNOME desktop in a window
just tryout   # try the arrow in the browser
just lint     # run all hooks on all files
just wrap     # wrap the text of the documents at 80 characters
just build    # build the package, as it gets installed
just clean    # delete what builds and tests leave behind
```

The hooks in [`.pre-commit-config.yaml`](.pre-commit-config.yaml) run before
each commit. If one changes a file, add the file and commit again. Never skip
them with `--no-verify`. GitHub repeats the checks for each pull request.

- **Running the app:** `just dev` and `just dev-window` build and restart it
  after every change, the extension included. Both stop with Ctrl+C.
  - `just dev` needs the installed app, and one logout the first time. Then a
    small loader in `~/.local/share/gnome-shell/extensions` can change the
    extension while GNOME runs. Otherwise it shows the installed one, updates
    included. `just dev --remove` removes it. The app uses your real settings
    and history.
  - `just dev-window` needs neither. It has copies of your settings and history,
    and can't save API keys. If the installed app runs, it takes the keys,
    unless you choose "Input", "Inhibit system shortcuts" in the menu of the
    window.
- **Extension:** when its interface to the app changes, count up `VERSION` in
  `extension/extension.js` and `OVERLAY_VERSION` in `src/desktop/gnome.rs`. They
  must be the same.
- **New features:** when you add or change something that people can see or
  hear, add or update its part in "Test every feature…" of the settings, in
  [`src/selftest.rs`](src/selftest.rs). If it doesn't fit there, say why in the
  pull request.
- **Licenses:** new files are under the license of the project. If you add
  something from others, name its author and license in `REUSE.toml`, and get
  the license text with `reuse download --all`.
- **Security:** API keys belong in the keyring only. Claude's answers are
  untrusted: check coordinates, show text as plain text, and never run anything
  from them.
- **Pipelines:** `.gitlab-ci.yml` and `.github/workflows/pipeline.yml` do the
  same. If you change one, change the other, too.
- **Tool versions:** some jobs name them in these two files. A hook takes them
  from `nix develop`, except for glab: compare that one after `just update`.
- **More tests:** the [automatic test](docs/automatic-test.md) of every feature,
  and [`tests/offline_speech.rs`](tests/offline_speech.rs) with the real speech
  models
- **Look and movement of the arrow:** `just tryout` opens a page with controls
  for them. It runs the code of the extension, so changes there show after a
  reload, and it follows the accent color of GNOME. To keep what you like, press
  "Copy the values" and put them into `extension/look.js` and
  `extension/chase.js`. The voice behind the sound wave is made up there.

## Maintenance

```sh
just audit  # look for known vulnerabilities, without changing anything
just update # update the Rust packages, and the tools and libraries from Nix
```

Commit `Cargo.lock` and `flake.lock` separately, unless one needs the other.
Their commit bodies list the updates in tables, as [AGENTS.md](AGENTS.md)
describes.

## Releases

Versions follow [semantic versioning](https://semver.org), without a `v` in
front.

1. On a branch, add the notes at the top of [`CHANGELOG.md`](CHANGELOG.md), in
   the style of the other entries, and set the version in `Cargo.toml`,
   `Cargo.lock` and `extension/metadata.json`.
2. Once that is merged, tag `main`:

   ```sh
   git switch main && git pull github main
   git tag -a 0.6.0 -m "0.6.0 · <title>"
   git push github 0.6.0
   git push -o ci.skip gitlab main 0.6.0
   ```

GitHub then builds the packages and creates the release with the notes. If it
stops with an error, the versions or the changelog don't match the tag: remove
the tag, correct the files and tag again.
