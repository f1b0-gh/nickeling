# Working on Nickeling

- Use English for code, documentation and reports. Read `README.md` first;
  read `docs/extraction.md` before migrations or distribution changes.
- Keep discussions, plans and working notes in `.local/`; never commit them.
- Keep application logic in Rust, configuration in Nickel and builds in Nix.
  `nickel-util` stays domain-independent; `nickel-k8s` and `nickel-tf` stay
  independent. `nickel-plane` uses optional adapters. Library consumers use
  `default-features = false` to omit Clap.
- Fail closed: reject unknown inputs, symlinks and out-of-scope paths; enforce
  resource budgets before allocation or publication. Separate trusted Nix
  resources from confined, networkless project evaluation. Expose no raw host
  secrets or daemon sockets; never weaken confinement to pass a test.
- Compiler `check`, `render` and `lock` commands must not run project programs,
  OpenTofu or providers. Controller execution uses explicit adapters.
- Preserve state, locks, exports and ownership. No implicit adoption, migration
  or deletion. Test refusals, interruptions, limits and hostile paths with fixtures.
- Preserve versions and locks unless explicitly changing them. Follow
  [dependency policy](docs/dependencies.md) for every dependency change.
- Follow [development checks](docs/development.md#required-checks), including
  libraries without default features. Use pinned native tools, at most two Cargo
  jobs and build outputs outside Nix source trees. Reuse unchanged evidence;
  report failed, blocked or incomplete checks without overstating coverage.
- Keep internal paths repository-relative and external sources explicitly
  versioned. Preserve unique code and inputs; follow the
  [retention rules](docs/development.md#experiment-retention) before cleanup.
  Cleanup eligibility is not permission to delete active or unselected work.

## Shared skills

Use [skills-dev](https://github.com/f1b0-gh/skills-dev) for relevant work:
`skills/rust-discipline/SKILL.md` for Rust policy, `skills/rust-skills/` for
selected Rust references, and `skills/clickhouse-sql/SKILL.md` for ClickHouse.
Read these in the shared repository or an installed copy; project contracts,
dependency constraints and validation commands take precedence over examples.
Keep maintained instructions and documentation in English.

## Review user documentation

Check user-facing examples, defaults and prerequisites against the archive for the named release. Verify its registry checksum and source tag or packaged commit. Identify checkout-only features and the revision used for benchmarks. Follow documentation links from the packaged README as well as from the repository. Keep contributor work plans outside user guides, websites and distributed packages. Retain dated measurements, limitations and reproducible contracts with their evidence.

## Antislop

Before completing code changes, run the pinned Antislop tool and policy from
the Lo checkout at `~/codex/lo` or its local equivalent
(`scripts/check-antislop.py` and `config/antislop.json`).
Adapt the file selection to scan all changed source and test files.
Review findings in context, fix relevant issues, and explain false positives.
Report an unavailable tool or an unfinished scan instead of claiming a pass.
