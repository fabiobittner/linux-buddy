# Agent instructions

[CONTRIBUTING.md](CONTRIBUTING.md) describes how to work on this project. Read
all of it before you start, not only the section for the task at hand. It
applies to agents as it does to people.

- Before your first commit, make sure that the hooks are installed:
  `grep -qs prek "$(git rev-parse --git-path hooks)/pre-commit"`. If they
  aren't, tell the user and offer to run `just setup`. Don't install anything
  without their consent. Until then, run `just lint` before each commit.
- When a check fails, fix the cause. Never skip the hooks with `--no-verify`.
- Linters and formatters keep their default settings. Never relax a rule,
  exclude a file or switch a check off unless the user agrees to that exception.
- When you update dependencies, make the commit body plain-text tables like
  these, without the empty ones. Add a sentence only if something needs
  explaining, such as a breaking change. The description of the pull request
  doesn't need the tables. If it has any, make them Markdown tables.
  `n/a` marks a new or removed package. *Fixes* names the CVE, or else the GHSA
  or RUSTSEC number. From Nix, list nixpkgs and what `flake.nix` names:

```text
Security fixes:

Package  Version change  Pulled in by  Fixes
-------  --------------  ------------  -----------------
zbus     6.9.0 → 6.10.0  ashpd         RUSTSEC-2026-0740

Other package updates:

Package  Version change   Pulled in by
-------  ---------------  ------------
tokio    1.48.0 → 1.49.0  linux-buddy
mio      1.1.0 → 1.1.1    tokio
foo      n/a → 0.2.0      tokio
bar      0.3.1 → n/a      tokio

Updates from Nix:

Name     Version change
-------  -----------------------
nixpkgs  2026-12-18 → 2026-12-30
biome    2.6.6 → 2.6.8
```
