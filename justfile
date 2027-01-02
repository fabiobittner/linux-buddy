set quiet

version := `sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml`

# Show this usage screen (default)
[private]
@help:
    just --list --unsorted

# Set up the project for development: install the Git hooks
[group('lifecycle')]
setup:
    prek install

# Update the tools and libraries that Nix provides, and the Rust packages
[group('lifecycle')]
update:
    nix flake update
    cargo update

# Delete what builds and tests leave behind, but only files that Git ignores
[group('lifecycle')]
clean:
    git clean -dX --force -- target result coverage.xml linux-buddy-test \
      tests/automatic/__pycache__ \
      ':(glob)linux-buddy-*.rpm' ':(glob)linux-buddy_*.deb'

# Report known vulnerabilities and unsuitable licenses in the Rust packages
[group('lifecycle')]
audit:
    cargo deny check

# Run the app from this folder instead of the installed one, and restart it after each change
[group('develop')]
dev *options:
    python3 tests/dev/run.py {{ options }}

# Do the same on a small GNOME desktop in a window, e.g. to try the extension
[group('develop')]
dev-window:
    nix run .#dev-window

# Run all hooks on all files
[group('develop')]
lint:
    prek run --all-files

# Wrap the text of the documents at 80 characters
[group('develop')]
wrap:
    rumdl check --fix --no-cache --enable MD013 --config 'MD013.reflow = true' .

# Look for mistakes in the Rust code
[group('develop')]
check:
    cargo clippy --all-targets --locked -- --deny warnings

# Run the tests, or the ones named, e.g. `just test history`
[group('test')]
test *names:
    cargo test --locked {{ names }}

# Run the tests and show how much of the code they reach
[group('test')]
coverage:
    cargo llvm-cov --locked --no-report
    cargo llvm-cov report --cobertura --output-path coverage.xml
    cargo llvm-cov report

# Try the arrow in the browser, with controls for its look and its movement
[group('test')]
tryout:
    python3 tests/tryout/serve.py

# Build the package, as it gets installed
[group('build')]
build:
    nix build --print-build-logs

# Build a .deb and an .rpm package for systems without Nix, see nfpm.yaml (on Debian 13)
[group('release')]
packages:
    cargo build --release --locked
    patchelf --set-rpath '$ORIGIN' target/release/linux-buddy
    rm -rf target/licenses && mkdir target/licenses
    cd "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/ && find . -mindepth 2 -maxdepth 2 -type f \
      -regex '.*/\(LICEN[CS]E\|COPYING\|NOTICE\).*' \
      -exec cp --parents --target-directory={{ justfile_directory() }}/target/licenses {} +
    VERSION={{ version }} nfpm package --packager deb
    VERSION={{ version }} nfpm package --packager rpm

# Create the GitLab Release of a version tag from its entry in CHANGELOG.md, with the packages
[group('release')]
[no-quiet]
release tag:
    grep '^version = "{{ tag }}"$' Cargo.toml
    grep '^## {{ tag }} ' CHANGELOG.md
    glab release create {{ tag }} linux-buddy_*.deb linux-buddy-*.rpm \
      --use-package-registry --package-name linux-buddy \
      --name "$(sed -n 's/^## \({{ tag }} .*\)/\1/p' CHANGELOG.md)" \
      --notes "$(sed -n '/^## {{ tag }} /,/^## /{/^## /!p}' CHANGELOG.md)"

# Create the same release on GitHub, which would show a wrapped line as two lines
[group('release')]
[no-quiet]
release-github tag:
    grep '^version = "{{ tag }}"$' Cargo.toml
    grep '^## {{ tag }} ' CHANGELOG.md
    gh release create {{ tag }} *.deb *.rpm --verify-tag \
      --title "$(sed -n 's/^## \({{ tag }} .*\)/\1/p' CHANGELOG.md)" \
      --notes "$(sed -n '/^## {{ tag }} /,/^## /{/^## /!p}' CHANGELOG.md \
        | sed -Ez 's/([^\n])\n *([^-\n ])/\1 \2/g')"
