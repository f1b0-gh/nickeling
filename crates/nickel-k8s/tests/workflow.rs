use nickel_k8s::{lock, render, Request};
use nickel_util::files;
use serde_json::json;
use std::{error::Error, fs, path::PathBuf};

fn resources() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn config(text: &str) -> Result<(tempfile::TempDir, Request), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("app.ncl");
    fs::write(&path, text)?;
    Ok((
        temp,
        Request {
            config: path,
            resources: resources(),
        },
    ))
}
const GENERIC: &str = r#"
let profiles = import "/libraries/nickel-k8s/profiles.ncl" in
{ target = profiles.kubernetes {}, resources = [
 {apiVersion="v1",kind="ConfigMap",metadata={name="settings",namespace="demo"},data={mode="safe"}}
] }
"#;

#[test]
fn renders_standard_resources_and_locks_actual_inputs() -> Result<(), Box<dyn Error>> {
    let (temp, request) = config(GENERIC)?;
    let expected = json!({"apiVersion":"v1","kind":"List","items":[{
        "apiVersion":"v1","kind":"ConfigMap","metadata":{"name":"settings","namespace":"demo"},"data":{"mode":"safe"}
    }]});
    assert_eq!(render(&request, None)?, expected);
    let locked = lock(&request)?;
    let path = temp.path().join("app.lock.json");
    files::publish_json(&path, &locked, false)?;
    assert_eq!(render(&request, Some(&path))?, expected);
    fs::write(&request.config, GENERIC.replace("safe", "changed"))?;
    assert!(render(&request, Some(&path)).is_err());
    Ok(())
}

#[test]
fn renders_a_single_pod_job_with_kubernetes_defaults() -> Result<(), Box<dyn Error>> {
    let text = r#"let p=import "/libraries/nickel-k8s/profiles.ncl" in
    {target=p.kubernetes {},resources=[{
        apiVersion="batch/v1",kind="Job",metadata={name="timestamp",namespace="demo"},
        spec.template.spec={
            restartPolicy="OnFailure",
            containers=[{name="clock",image="registry.example.com/tools:1",command=["date","-u"]}]
        }
    }]}"#;
    let (_temp, request) = config(text)?;
    let manifest = render(&request, None)?;
    assert_eq!(
        manifest["items"][0]["spec"],
        json!({"template": {"spec": {
            "restartPolicy": "OnFailure",
            "containers": [{"name": "clock", "image": "registry.example.com/tools:1", "command": ["date", "-u"]}]
        }}})
    );
    Ok(())
}

#[test]
fn indexed_job_uses_the_batch_contract() -> Result<(), Box<dyn Error>> {
    let text = r#"let p=import "/libraries/nickel-k8s/profiles.ncl" in
    {target=p.kubernetes {},resources=[{
        apiVersion="batch/v1",kind="Job",metadata={name="worker",namespace="demo"},
        spec={completionMode="Indexed",completions=4,parallelism=2,
            template.spec={restartPolicy="Never",containers=[{name="worker",image="worker:1"}]}}
    }]}"#;
    let (_temp, request) = config(text)?;
    let manifest = render(&request, None)?;
    assert_eq!(manifest["items"][0]["spec"]["completionMode"], "Indexed");
    assert_eq!(manifest["items"][0]["spec"]["completions"], 4);
    assert_eq!(manifest["items"][0]["spec"]["parallelism"], 2);
    fs::write(
        &request.config,
        text.replace("parallelism=2", "parallelism=\"two\""),
    )?;
    assert!(matches!(
        render(&request, None),
        Err(nickel_util::error::Error::Nickel { .. })
    ));
    Ok(())
}

#[test]
fn upstream_contract_rejects_wrong_service_port_type() -> Result<(), Box<dyn Error>> {
    let text = r#"let p = import "/libraries/nickel-k8s/profiles.ncl" in
    {target=p.kubernetes {},resources=[{apiVersion="v1",kind="Service",metadata={name="api",namespace="demo"},spec={ports=[{port="eighty"}]}}]}"#;
    let (_temp, request) = config(text)?;
    let error = render(&request, None)
        .err()
        .ok_or("invalid port accepted")?;
    assert!(
        matches!(error, nickel_util::error::Error::Nickel { .. }),
        "{error}"
    );
    Ok(())
}

#[test]
fn rejects_duplicates_missing_namespaces_unknown_kinds_and_inline_secrets(
) -> Result<(), Box<dyn Error>> {
    for resources in [
        r#"[{apiVersion="v1",kind="ConfigMap",metadata={name="x",namespace="demo"}}, {apiVersion="v1",kind="ConfigMap",metadata={name="x",namespace="demo"}}]"#,
        r#"[{apiVersion="v1",kind="ConfigMap",metadata={name="x"}}]"#,
        r#"[{apiVersion="v1",kind="ConfigMap",metadata={name="Invalid_Name",namespace="demo"}}]"#,
        r#"[{apiVersion="example.test/v1",kind="Unknown",metadata={name="x",namespace="demo"}}]"#,
        r#"[{apiVersion="v1",kind="Secret",metadata={name="x",namespace="demo"},stringData={password="secret"}}]"#,
    ] {
        let text = format!(
            r#"let p=import "/libraries/nickel-k8s/profiles.ncl" in {{target=p.kubernetes {{}},resources={resources}}}"#
        );
        let (_temp, request) = config(&text)?;
        assert!(render(&request, None).is_err(), "accepted: {resources}");
    }
    Ok(())
}

#[test]
fn refuses_unsupported_versions_and_misspelled_profile_fields() -> Result<(), Box<dyn Error>> {
    for target in [
        r#"{distribution="kubernetes",kubernetesVersion="1.99.0",schemaVersion="1.34.0",ingressClass=null,storageClass=null,networkPolicy=false}"#,
        r#"{distribution="k3s",kubernetesVersion="1.34.0",schemaVersion="1.34.0",k3sVersion="v1.33.0+k3s1",ingressClass=null,storageClass=null,networkPolicy=false}"#,
        r#"{distribution="kubernetes",kubernetesVersion="1.34.0",schemaVersion="1.34.0",ingresClass="typo",storageClass=null,networkPolicy=false}"#,
    ] {
        let text = format!("{{target={target},resources=[]}}");
        let (_temp, request) = config(&text)?;
        assert!(render(&request, None).is_err());
    }
    Ok(())
}

#[test]
fn composes_http_application_for_k3s_with_explicit_capabilities() -> Result<(), Box<dyn Error>> {
    let request = Request {
        config: resources().join("examples/http-k3s.ncl"),
        resources: resources(),
    };
    let manifest = render(&request, None)?;
    let items = manifest["items"].as_array().ok_or("items missing")?;
    for kind in [
        "Deployment",
        "Service",
        "ConfigMap",
        "Ingress",
        "PersistentVolumeClaim",
        "NetworkPolicy",
    ] {
        assert!(items.iter().any(|r| r["kind"] == kind), "missing {kind}");
    }
    let deploy = items
        .iter()
        .find(|r| r["kind"] == "Deployment")
        .ok_or("deployment missing")?;
    assert_eq!(
        deploy["spec"]["template"]["spec"]["containers"][0]["envFrom"][1]["secretRef"]["name"],
        "web-secrets"
    );
    let ingress = items
        .iter()
        .find(|r| r["kind"] == "Ingress")
        .ok_or("ingress missing")?;
    assert_eq!(ingress["spec"]["ingressClassName"], "traefik");
    let pvc = items
        .iter()
        .find(|r| r["kind"] == "PersistentVolumeClaim")
        .ok_or("PVC missing")?;
    assert_eq!(pvc["spec"]["storageClassName"], "local-path");
    Ok(())
}

#[test]
fn locks_cover_imported_modules_and_transitive_library_files() -> Result<(), Box<dyn Error>> {
    let text = GENERIC.replace("mode=\"safe\"", "mode=import \"mode.ncl\"");
    let (temp, mut request) = config(&text)?;
    fs::write(temp.path().join("mode.ncl"), "\"safe\"")?;
    let path = temp.path().join("app.lock.json");
    files::publish_json(&path, &lock(&request)?, false)?;
    fs::write(temp.path().join("mode.ncl"), "\"changed\"")?;
    assert!(render(&request, Some(&path)).is_err());
    fs::write(temp.path().join("mode.ncl"), "\"safe\"")?;
    let library = tempfile::tempdir()?;
    nickel_util::sources::snapshot(
        &resources(),
        &nickel_util::sources::Sources {
            include: vec!["flake.nix".into(), "flake.lock".into(), "nickel".into()],
            exclude: vec![],
        },
        Some(library.path()),
    )?;
    request.resources = library.path().to_path_buf();
    assert!(render(&request, Some(&path)).is_ok());
    let helper = library.path().join("nickel/helpers.ncl");
    fs::write(
        &helper,
        format!(
            "{}\n# Changed library revision\n",
            fs::read_to_string(&helper)?
        ),
    )?;
    assert!(render(&request, Some(&path)).is_err());
    Ok(())
}

#[test]
fn resource_order_is_deterministic_and_profiles_share_composition() -> Result<(), Box<dyn Error>> {
    let original = fs::read_to_string(resources().join("examples/http-k3s.ncl"))?;
    let (_first, request1) = config(&original)?;
    let (_second, request2) =
        config(&original.replace("profiles.v1_37.k3s", "profiles.v1_37.kubernetes"))?;
    let first = nickel_k8s::check(&request1)?;
    let second = nickel_k8s::check(&request2)?;
    assert_eq!(first.target.distribution, "k3s");
    assert_eq!(second.target.distribution, "kubernetes");
    assert_eq!(first.manifest, second.manifest);
    let prefix = r#"let p=import "/libraries/nickel-k8s/profiles.ncl" in {target=p.kubernetes {},resources="#;
    let one = r#"{apiVersion="v1",kind="ConfigMap",metadata={name="a",namespace="demo"}}"#;
    let two = one.replace("name=\"a\"", "name=\"b\"");
    let (_a, a) = config(&format!("{prefix}[{one},{two}]}}"))?;
    let (_b, b) = config(&format!("{prefix}[{two},{one}]}}"))?;
    assert_eq!(render(&a, None)?, render(&b, None)?);
    Ok(())
}

#[test]
fn profile_capabilities_are_checked_for_raw_resources() -> Result<(), Box<dyn Error>> {
    let text = r#"let p=import "/libraries/nickel-k8s/profiles.ncl" in
    {target=p.k3s {},resources=[{apiVersion="networking.k8s.io/v1",kind="NetworkPolicy",metadata={name="deny",namespace="demo"},spec={podSelector={},policyTypes=["Ingress","Egress"]}}]}"#;
    let (_temp, request) = config(text)?;
    let error = render(&request, None)
        .err()
        .ok_or("missing capability accepted")?;
    assert!(
        error.to_string().contains("networkPolicy capability"),
        "{error}"
    );
    Ok(())
}

#[test]
fn rejects_service_names_that_begin_with_a_digit() -> Result<(), Box<dyn Error>> {
    let text = r#"let p=import "/libraries/nickel-k8s/profiles.ncl" in
    {target=p.kubernetes {},resources=[{apiVersion="v1",kind="Service",metadata={name="1api",namespace="demo"},spec={ports=[{port=80}]}}]}"#;
    let (_temp, request) = config(text)?;
    assert!(
        render(&request, None).is_err(),
        "Service names must start with a letter on the pinned default API"
    );
    Ok(())
}

#[test]
fn accepts_kubernetes_subdomain_names_longer_than_one_dns_label() -> Result<(), Box<dyn Error>> {
    let name = "a".repeat(64);
    let text = GENERIC.replace("settings", &name);
    let (_temp, request) = config(&text)?;
    let manifest = render(&request, None)?;
    assert_eq!(manifest["items"][0]["metadata"]["name"], name);
    Ok(())
}

#[test]
fn claim_templates_obey_storage_capabilities() -> Result<(), Box<dyn Error>> {
    let stateful = r#"{
        apiVersion="apps/v1",kind="StatefulSet",metadata={name="db",namespace="demo"},
        spec={serviceName="db",selector.matchLabels.app="db",
            template={metadata.labels.app="db",spec.containers=[{name="db",image="registry.example.com/db:1"}]},
            volumeClaimTemplates=[{metadata.name="data",spec={accessModes=["ReadWriteOnce"],storageClassName="local-path",resources.requests.storage="1Gi"}}]}
    }"#;
    let ephemeral = r#"{
        apiVersion="apps/v1",kind="Deployment",metadata={name="api",namespace="demo"},
        spec={selector.matchLabels.app="api",template={metadata.labels.app="api",spec={
            containers=[{name="api",image="registry.example.com/api:1"}],
            volumes=[{name="scratch",ephemeral.volumeClaimTemplate={spec={accessModes=["ReadWriteOnce"],storageClassName="local-path",resources.requests.storage="1Gi"}}}]
        }}}
    }"#;
    let job = r#"{
        apiVersion="batch/v1",kind="Job",metadata={name="worker",namespace="demo"},
        spec.template.spec={
            restartPolicy="Never",containers=[{name="worker",image="registry.example.com/worker:1"}],
            volumes=[{name="scratch",ephemeral.volumeClaimTemplate={spec={accessModes=["ReadWriteOnce"],storageClassName="local-path",resources.requests.storage="1Gi"}}}]
        }
    }"#;
    for resource in [stateful, ephemeral, job] {
        let text = format!(
            r#"let p=import "/libraries/nickel-k8s/profiles.ncl" in {{target=p.k3s {{}},resources=[{resource}]}}"#
        );
        let (_temp, request) = config(&text)?;
        assert!(
            render(&request, None).is_err(),
            "claim creation requires a declared storage class"
        );
        let declared = text.replace("p.k3s {}", "p.k3s {storageClass=\"local-path\"}");
        fs::write(&request.config, &declared)?;
        assert!(
            render(&request, None).is_ok(),
            "matching declared claim class must work"
        );
        fs::write(
            &request.config,
            declared.replace(
                "storageClassName=\"local-path\"",
                "storageClassName=\"undeclared\"",
            ),
        )?;
        assert!(render(&request, None).is_err());
        fs::write(
            &request.config,
            declared.replace("storageClassName=\"local-path\",", ""),
        )?;
        assert!(
            render(&request, None).is_err(),
            "implicit default storage classes must be explicit"
        );
    }
    Ok(())
}

#[test]
fn profiles_select_distinct_contracts_and_bind_the_version_to_the_lock(
) -> Result<(), Box<dyn Error>> {
    let source = r#"let profiles = import "/libraries/nickel-k8s/profiles.ncl" in
    {target=profiles.v1_37.kubernetes {},resources=[{
        apiVersion="apps/v1",kind="Deployment",metadata={name="probe",namespace="demo"},
        spec={selector.matchLabels.app="probe",template={
            metadata.labels.app="probe",
            spec.containers=[{name="probe",image="web:1",
                readinessProbe.httpGet={path="/",port=8080,protocol="HTTP1"}}]
        }}
    }]}"#;
    let (temp, request) = config(source)?;
    let checked = nickel_k8s::check(&request)?;
    assert_eq!(checked.target.kubernetes_version, "1.37.0");
    assert_eq!(checked.target.schema_version, "1.37.0");
    assert_eq!(checked.target.k3s_version, None);
    let path = temp.path().join("probe.lock.json");
    files::publish_json(&path, &checked.lock, false)?;
    assert_eq!(render(&request, Some(&path))?, checked.manifest);

    fs::write(&request.config, source.replace("kubernetes {}", "k3s {}"))?;
    let k3s = nickel_k8s::check(&request)?;
    assert_eq!(k3s.target.k3s_version.as_deref(), Some("v1.37.0+k3s1"));
    assert_eq!(k3s.manifest, checked.manifest);
    assert!(render(&request, Some(&path)).is_err());

    for invalid in [
        source.replace("v1_37.", ""),
        source.replace("v1_37.kubernetes", "k3s"),
        source.replace("protocol=\"HTTP1\"", "protocol=1"),
        source.replace("protocol=", "protcol="),
    ] {
        fs::write(&request.config, invalid)?;
        assert!(matches!(
            render(&request, None),
            Err(nickel_util::error::Error::Nickel { .. })
        ));
    }
    Ok(())
}

#[test]
fn mismatched_schema_or_distribution_is_refused_even_for_empty_bundles() {
    for (distribution, api, schema, build) in [
        ("kubernetes", "1.37.0", "1.34.0", None),
        ("kubernetes", "1.34.0", "1.37.0", None),
        ("kubernetes", "1.37.0", "1.37.0", Some("v1.37.0+k3s1")),
        ("k3s", "1.37.0", "1.37.0", Some("v1.34.1+k3s1")),
        ("k3s", "1.37.0", "1.37.0", None),
        ("kubernetes", "1.38.0", "1.38.0", None),
    ] {
        let mut target = json!({"distribution":distribution,"kubernetesVersion":api,
            "schemaVersion":schema,"ingressClass":null,"storageClass":null,"networkPolicy":false});
        if let Some(version) = build {
            target["k3sVersion"] = json!(version);
        }
        let value = json!({"target":target,"resources":[]});
        assert!(
            nickel_k8s::check_value(&value, &resources()).is_err(),
            "{target}"
        );
    }
}

#[test]
fn altered_generated_contracts_and_incomplete_provenance_are_refused() -> Result<(), Box<dyn Error>>
{
    let (_temp, mut request) =
        config(&GENERIC.replace("profiles.kubernetes", "profiles.v1_37.kubernetes"))?;
    let library = tempfile::tempdir()?;
    nickel_util::sources::snapshot(
        &resources(),
        &nickel_util::sources::Sources {
            include: vec!["flake.nix".into(), "flake.lock".into(), "nickel".into()],
            exclude: vec![],
        },
        Some(library.path()),
    )?;
    request.resources = library.path().into();
    let dir = library.path().join("nickel/contracts/v1.37.0");
    let file = dir.join("deployment-apps-v1.ncl");
    let original = fs::read(&file)?;
    fs::write(&file, "Dyn")?;
    assert!(matches!(
        lock(&request),
        Err(nickel_util::error::Error::InvalidInput { .. })
    ));
    fs::write(&file, original)?;
    let provenance = dir.join("provenance.json");
    let mut record: serde_json::Value = serde_json::from_slice(&fs::read(&provenance)?)?;
    record["files"]
        .as_object_mut()
        .ok_or("files")?
        .remove("deployment-apps-v1.ncl")
        .ok_or("entry")?;
    fs::write(provenance, serde_json::to_vec(&record)?)?;
    assert!(matches!(
        lock(&request),
        Err(nickel_util::error::Error::InvalidInput { .. })
    ));
    Ok(())
}
