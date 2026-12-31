# OpenTofu generation

To keep generated configuration consistent with a provider, the compiler evaluates Nickel and checks the result against a frozen provider schema before rendering OpenTofu JSON.

## State and failures

The caller selects the schema bundle. Schema or evaluation errors stop generation. A separate OpenTofu invocation owns planning and changes to the deployment.

[Implementation](src/lib.rs) · [Package manifest](Cargo.toml)
