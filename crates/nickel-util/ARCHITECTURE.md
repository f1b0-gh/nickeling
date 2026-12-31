# Evaluation limits

The compilers need consistent input limits. This library wraps file reads, JSON processing and child processes so callers can bound the work involved in evaluating Nickel.

## State and failures

The caller selects the sources and limits and decides how to present errors. A failed evaluation supplies no configuration for a deployment.

[Implementation](src/lib.rs) · [Package manifest](Cargo.toml)
