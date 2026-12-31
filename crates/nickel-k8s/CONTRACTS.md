# Reproducing the Kubernetes 1.37 contracts

The [provenance record](nickel/contracts/v1.37.0/provenance.json) lists the
SHA-256 of every input and output. The schema inputs come from
[kubernetes-json-schema at d1c4696](https://github.com/yannh/kubernetes-json-schema/tree/d1c4696e4196b30341bd6831f1eaead0585ce936/v1.37.0-standalone-strict)
under [Apache 2.0](nickel/contracts/v1.37.0/LICENSE). Generation uses
[json-schema-to-nickel at 6ba6950](https://github.com/nickel-lang/json-schema-to-nickel/tree/6ba6950a06f79f4e5b43a2bda87c68c22918436e)
and the existing [support library](nickel/contracts/upstream/NOTICE).
These are maintenance inputs. The compiler works offline using the checked-in
Nickel modules.

## Verify the inputs

1. Check out the exact generator revision outside this workspace. From that
   checkout, build with `cargo build --locked --jobs 2` and an external
   `CARGO_TARGET_DIR`. Set `GENERATOR` to the absolute path of the resulting
   `debug/json-schema-to-nickel` executable.
2. Fetch only the ten files listed under `schemas` from the pinned
   `v1.37.0-standalone-strict` directory. Put them in a dedicated directory
   named by `SCHEMAS`. Check their SHA-256 values before generation.
   These standalone schemas contain no `$ref` entries and need no bundling.
3. From this crate directory, compare the outputs using Bash, jq and GNU
   coreutils. Redirect all three generator streams so terminal width does
   not affect formatting. The generator uses its default width of 80.

```bash
set -euo pipefail
new=nickel/contracts/v1.37.0
old=nickel/contracts/upstream/v1.34.0
receipt=$new/provenance.json
jq -r '.schemas | to_entries[] | "\(.value)  \(.key)"' "$receipt" |
  (cd "$SCHEMAS" && sha256sum --check)
for schema in "$SCHEMAS"/*.json; do
  module=$(basename "$schema" .json).ncl
  if grep -Fq '"$ref"' "$schema"; then exit 1; fi
  if jq -e --arg key "$module" '.files | has($key)' "$receipt" >/dev/null; then
    library=$(jq -r '.generator.library_path' "$receipt")
    expected=$new/$module
  else
    jq -e --arg key "$module" '.shared_from_v1_34_0 | has($key)' "$receipt" >/dev/null
    library=.js2n-lib/main.ncl
    expected=$old/$module
  fi
  "$GENERATOR" --library-path "$library" "$schema" </dev/null 2>&1 | cmp - "$expected"
done
```

The original comparison used `.js2n-lib/main.ncl` for both schema versions.
Regenerating the ten [1.34.0 inputs](nickel/contracts/upstream/schema-equivalence.json)
must reproduce the original modules byte for byte. Contracts common to both
versions use those files directly. The distinct 1.37 modules import the same
support library from the path in the provenance record. The compiler checks
the pinned manifests and the staged modules before evaluation.
