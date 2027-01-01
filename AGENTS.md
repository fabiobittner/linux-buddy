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
