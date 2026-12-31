# From Nickel configuration to deployment inputs

Nickeling lets an operator inspect generated infrastructure inputs before applying them. The compiler for each target shares the same bounded configuration evaluation utilities.

## One operation

The [evaluation library](crates/nickel-util) loads and snapshots the configuration. The [Kubernetes compiler](crates/nickel-k8s) produces resource manifests. The [OpenTofu compiler](crates/nickel-tf) prepares infrastructure inputs. Each compiler can run independently.

```mermaid
flowchart TD
    N[Nickel configuration] --> U[Bounded evaluation]
    U --> K[Kubernetes compiler]
    U --> T[OpenTofu compiler]
    K -->|Manifest| C[Optional controller]
    T -->|Plan inputs| C
```

## State and failure handling

The [optional controller](crates/nickel-plane) coordinates execution across engines. It owns coordination state. The target systems own the actual resources, so a rendered document and an applied change have different meanings.

Evaluation must succeed within the configured limits before an engine receives usable inputs. The [composition tests](crates/nickel-plane/tests/composition.rs) exercise coordination. The [Kubernetes workflow tests](crates/nickel-k8s/tests/workflow.rs) cover a target-specific path.
