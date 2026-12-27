set quiet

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

# Report known vulnerabilities and unsuitable licenses in the Rust packages
[group('lifecycle')]
audit:
    cargo deny check

# Run all hooks on all files
[group('develop')]
lint:
    prek run --all-files

# Look for mistakes in the Rust code
[group('develop')]
check:
    cargo clippy --all-targets --locked -- --deny warnings

# Run the tests, or the ones named, e.g. `just test history`
[group('test')]
test *names:
    cargo test --locked {{ names }}

# Build the package, as it gets installed
[group('build')]
build:
    nix build --print-build-logs

# Create the GitLab Release of a version tag from its entry in CHANGELOG.md
[group('release')]
[no-quiet]
release tag:
    grep '^version = "{{ tag }}"$' Cargo.toml
    grep '^## {{ tag }} ' CHANGELOG.md
    glab release create {{ tag }} \
      --name "$(sed -n 's/^## \({{ tag }} .*\)/\1/p' CHANGELOG.md)" \
      --notes "$(sed -n '/^## {{ tag }} /,/^## /{/^## /!p}' CHANGELOG.md)"
