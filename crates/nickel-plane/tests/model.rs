use nickel_plane::model::*;
use serde_json::{json, Value};
use std::collections::BTreeSet;
fn document() -> Value {
    json!({"apiVersion":"nickel-plane/v1","id":"demo","composition":{"name":"application","version":"1"},"units":{
     "infra":{"backend":"opentofu","target":"local","schema":"local","configuration":{"resource":{}},"outputs":{"endpoint":{"pointer":"/outputs/endpoint"}}},
     "app":{"backend":"kubernetes","target":"cluster","configuration":{"url":"pending"},"bindings":[{"fromUnit":"infra","output":"endpoint","to":"/url","condition":"applied"}]}
    }})
}
#[test]
fn stable_graph_and_roundtrip() -> Result<(), Box<dyn std::error::Error>> {
    let instance: Instance = serde_json::from_value(document())?;
    assert_eq!(instance.policy.mode, Management::Observe);
    assert_eq!(instance.policy.deletion, Deletion::Retain);
    assert_eq!(
        instance.validate(&BTreeSet::from(["local".into(), "cluster".into()]))?,
        vec!["infra", "app"]
    );
    assert_eq!(
        serde_json::from_value::<Instance>(serde_json::to_value(&instance)?)?,
        instance
    );
    Ok(())
}
#[test]
fn refuses_cycles_missing_outputs_paths_targets_and_incompatible_policies(
) -> Result<(), Box<dyn std::error::Error>> {
    let targets = BTreeSet::from(["local".into(), "cluster".into()]);
    let mut cases = Vec::new();
    let mut v = document();
    v["units"]["infra"]["dependsOn"] = json!([{"unit":"app","condition":"ready"}]);
    cases.push(v);
    let mut v = document();
    v["units"]["app"]["bindings"][0]["output"] = json!("missing");
    cases.push(v);
    let mut v = document();
    v["units"]["app"]["bindings"][0]["to"] = json!("/absent");
    cases.push(v);
    let mut v = document();
    v["units"]["app"]["target"] = json!("unknown");
    cases.push(v);
    let mut v = document();
    v["policy"] = json!({"mode":"observe","deletion":"delete","allowDelete":true});
    cases.push(v);
    for v in cases {
        let instance: Instance = serde_json::from_value(v)?;
        assert!(instance.validate(&targets).is_err());
    }
    let mut v = document();
    v["units"]["infra"]["backend"] = json!("shell");
    assert!(serde_json::from_value::<Instance>(v).is_err());
    Ok(())
}
#[test]
fn refuses_overlapping_bindings_and_path_escape() -> Result<(), Box<dyn std::error::Error>> {
    let mut v = document();
    v["units"]["app"]["configuration"] = json!({"url":{"value":"pending"}});
    v["units"]["app"]["bindings"]
        .as_array_mut()
        .ok_or("bindings")?
        .push(json!({"fromUnit":"infra","output":"endpoint","to":"/url/value"}));
    let instance: Instance = serde_json::from_value(v)?;
    assert!(instance
        .validate(&BTreeSet::from(["local".into(), "cluster".into()]))
        .is_err());
    assert!(pointer_parts("/a~2b").is_err());
    assert!(validate_id("../escape").is_err());
    Ok(())
}
#[test]
fn strict_json_rejects_duplicate_unit_ids_before_deserialization() {
    let input = br#"{"units":{"same":{},"same":{}}}"#;
    assert!(nickel_util::json::parse(input).is_err());
}

#[test]
fn bindings_cannot_overwrite_opentofu_marker_internals() -> Result<(), Box<dyn std::error::Error>> {
    let mut v = document();
    v["units"]["app"] = json!({
        "backend":"opentofu","schema":"local","target":"second",
        "configuration":{"locals":{"a":{"__nickel_tf":{"kind":"expression","source":"1"}}}},
        "bindings":[{"fromUnit":"infra","output":"endpoint","to":"/locals/a/__nickel_tf/source"}]
    });
    let instance: Instance = serde_json::from_value(v)?;
    assert!(instance
        .validate(&BTreeSet::from(["local".into(), "second".into()]))
        .is_err());
    Ok(())
}

#[test]
fn catalog_rejects_embedded_backend_credentials_before_evaluation(
) -> Result<(), Box<dyn std::error::Error>> {
    let targets: nickel_plane::targets::Targets = serde_json::from_value(json!({
        "version":1,"targets":{"local":{"backend":"opentofu","config":{
            "binary":"/not-executed","stack":"fixture",
            "backendConfig":{"kind":"s3","configuration":{
                "bucket":"state","key":"demo","use_lockfile":true,"sse_customer_key":"private-marker"
            }}
        }}}
    }))?;
    let error = targets
        .validate()
        .err()
        .ok_or("accepted an inline secret")?;
    assert!(!error.to_string().contains("private-marker"));
    Ok(())
}

#[cfg(not(feature = "edge"))]
#[test]
fn edge_requires_an_explicit_build_feature() {
    assert!(serde_json::from_value::<BackendKind>(json!("edge")).is_err());
    let target = json!({"backend":"edge","config":{
        "tenant":"tenant","deployment":"service","edge":"edge","directory":"/srv/assignments"
    }});
    assert!(serde_json::from_value::<nickel_plane::targets::Target>(target).is_err());
}
