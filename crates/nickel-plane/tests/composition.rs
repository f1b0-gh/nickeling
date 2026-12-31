#![cfg(all(feature = "opentofu", feature = "kubernetes"))]
use nickel_plane::composition::{compile, CompileRequest};
use nickel_util::files;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs,
    path::PathBuf,
};
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
#[test]
fn composed_domains_validate_and_lock_transitive_inputs() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    let tf = root().parent().ok_or("parent")?.join("nickel-tf");
    let k8s = root().parent().ok_or("parent")?.join("nickel-k8s");
    let bundle = temp.path().join("bundle");
    nickel_tf::bundle::import_schema(
        &tf.join("examples/local/schema.json"),
        &tf.join("examples/local/selection.json"),
        None,
        &bundle,
    )?;
    fs::write(project.join("parameters.ncl"), "{name=\"demo\"}")?;
    fs::write(
        project.join("main.ncl"),
        r#"
 let t=import "/libraries/nickel-tf/composition.ncl" in
 let k=import "/libraries/nickel-k8s/composition.ncl" in
 let profiles=import "/libraries/nickel-k8s/profiles.ncl" in
 let p=import "parameters.ncl" in
 {apiVersion="nickel-plane/v1",id=p.name,composition={name="example",version="1"},parameters=p,units={
  infra={backend="opentofu",target="local",schema="local",configuration=t.compose {
   a={resource.terraform_data.a.input="literal"},b={resource.terraform_data.b={}}
  }},
  app={backend="kubernetes",target="cluster",configuration=k.compose (profiles.v1_37.kubernetes {}) {
   application=[{apiVersion="v1",kind="ConfigMap",metadata={name=p.name,namespace="test"},data={url="pending"}}]
  }}
 }}
 "#,
    )?;
    let req = CompileRequest {
        config: project.join("main.ncl"),
        resources: root(),
        tf_resources: Some(tf),
        k8s_resources: Some(k8s),
        schemas: BTreeMap::from([("local".into(), bundle)]),
        targets: BTreeSet::from(["local".into(), "cluster".into()]),
    };
    let one = compile(&req)?;
    let two = compile(&req)?;
    assert_eq!(one.revision, two.revision);
    assert_eq!(
        one.units["app"].receipt["target"]["schemaVersion"],
        "1.37.0"
    );
    assert_eq!(
        one.units["infra"].artifact["resource"]["terraform_data"]["b"],
        json!({})
    );
    assert_eq!(
        one.units["app"].artifact["items"][0]["metadata"]["name"],
        "demo"
    );
    fs::write(project.join("parameters.ncl"), "{name=\"updated\"}")?;
    assert_ne!(compile(&req)?.revision, one.revision);
    assert_eq!(one.revision.len(), 64);
    let lock = temp.path().join("lock.json");
    files::publish_json(&lock, &one, false)?;
    Ok(())
}
#[test]
fn data_bridge_cannot_interpret_nickel_strings_as_source() -> Result<(), Box<dyn Error>> {
    let root = root();
    let tf = root.parent().ok_or("parent")?.join("nickel-tf");
    let tmp = tempfile::tempdir()?;
    let bundle = tmp.path().join("bundle");
    nickel_tf::bundle::import_schema(
        &tf.join("examples/local/schema.json"),
        &tf.join("examples/local/selection.json"),
        None,
        &bundle,
    )?;
    let value = json!({"resource":{"terraform_data":{"test":{"input":"%{import \"/etc/passwd\"}\u{0}\n"}}}});
    let checked = nickel_tf::check_value(&value, &tf, &bundle)?;
    assert_eq!(
        checked.configuration["resource"]["terraform_data"]["test"]["input"],
        "%%{import \"/etc/passwd\"}\u{0}\n"
    );
    assert!(nickel_tf::check_value(
        &json!({"resource":{"terraform_data":{"test":{"output":1}}}}),
        &tf,
        &bundle
    )
    .is_err());
    Ok(())
}
#[test]
fn reusable_compositions_enforce_inputs_and_reject_duplicate_resource_identities(
) -> Result<(), Box<dyn Error>> {
    use nickel_util::evaluation::{evaluate_bundled, BundleEvaluationRequest, LibraryBundle};
    let temp = tempfile::tempdir()?;
    let entry = temp.path().join("main.ncl");
    let tf = root().parent().ok_or("parent")?.join("nickel-tf/nickel");
    let k8s = root().parent().ok_or("parent")?.join("nickel-k8s/nickel");
    let resources = root();
    let libraries = [
        LibraryBundle {
            name: "nickel-tf",
            root: &tf,
        },
        LibraryBundle {
            name: "nickel-k8s",
            root: &k8s,
        },
    ];
    let req = BundleEvaluationRequest {
        entry: &entry,
        nix: &resources,
        libraries: &libraries,
        contract: None,
    };
    fs::write(
        &entry,
        r#"let c=import "/libraries/nickel-tf/composition.ncl" in c.compose {one={resource.terraform_data.item={}},two={resource.terraform_data.item={}}}"#,
    )?;
    assert!(evaluate_bundled(&req).is_err());
    for name in ["nickel-tf", "nickel-k8s"] {
        fs::write(
            &entry,
            format!(
                r#"let c=import "/libraries/{name}/composition.ncl" in (c.define {{name | String}} (fun p => p.name)) {{name=1}}"#
            ),
        )?;
        assert!(evaluate_bundled(&req).is_err());
    }
    let source = r#"let c=import "/libraries/nickel-k8s/composition.ncl" in let p=import "/libraries/nickel-k8s/profiles.ncl" in let item={apiVersion="v1",kind="ConfigMap",metadata={name="same",namespace="demo"}} in c.compose (p.kubernetes {}) {one=[item],two=[item]}"#;
    fs::write(&entry, source)?;
    let checked = evaluate_bundled(&req)?;
    assert!(nickel_k8s::check_value(
        &checked.evaluation.value,
        &root().parent().ok_or("parent")?.join("nickel-k8s")
    )
    .is_err());
    Ok(())
}

#[test]
fn deployment_projects_regular_files_and_uses_a_private_store_below_the_mount(
) -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let config = tmp.path().join("deployment.ncl");
    fs::copy(root().join("deploy/kubernetes.ncl"), &config)?;
    let checked = nickel_k8s::check(&nickel_k8s::Request {
        config,
        resources: root().parent().ok_or("parent")?.join("nickel-k8s"),
    })?;
    let spec = &checked.manifest["items"][0]["spec"]["template"]["spec"];
    let controller = &spec["containers"][0];
    let init = &spec["initContainers"][0];
    let mounts = controller["volumeMounts"].as_array().ok_or("mounts")?;
    let sources = init["volumeMounts"].as_array().ok_or("init mounts")?;
    assert_eq!(spec["securityContext"]["runAsUser"], 1000);
    assert_eq!(spec["securityContext"]["runAsNonRoot"], true);
    assert_eq!(
        spec["securityContext"]["seccompProfile"]["type"],
        "RuntimeDefault"
    );
    assert!(init["securityContext"].get("seccompProfile").is_none());
    for container in [controller, init] {
        let security = &container["securityContext"];
        assert_eq!(security["allowPrivilegeEscalation"], false);
        assert_eq!(security["capabilities"], json!({"drop":["ALL"]}));
        assert!(security.get("procMount").is_none());
        assert!(security.get("privileged").is_none());
    }
    let profile = "nickel-plane-amd64-v1.json";
    assert_eq!(
        controller["securityContext"]["seccompProfile"],
        json!({"type":"Localhost","localhostProfile":format!("nickeling/{profile}")})
    );
    let bytes = fs::read(root().join("deploy").join(profile))?;
    let digest = files::hash(&bytes);
    assert_eq!(
        spec["nodeSelector"],
        json!({
            "kubernetes.io/os": "linux",
            "kubernetes.io/arch": "amd64",
            "nickeling.io.node-restriction.kubernetes.io/seccomp": format!("amd64-v1-{}", &digest[..16]),
        })
    );
    let filter: serde_json::Value = serde_json::from_slice(&bytes)?;
    assert_eq!(filter["defaultAction"], "SCMP_ACT_ERRNO");
    assert_eq!(filter["architectures"], json!(["SCMP_ARCH_X86_64"]));
    for rule in filter["syscalls"].as_array().ok_or("syscalls")? {
        if rule["action"] != "SCMP_ACT_ALLOW" {
            continue;
        }
        for call in rule["names"].as_array().ok_or("syscall names")? {
            match call.as_str().ok_or("syscall name")? {
                "clone" | "unshare" | "mount" | "umount2" => {
                    assert!(!rule["args"]
                        .as_array()
                        .ok_or("missing argument filter")?
                        .is_empty());
                }
                "clone3" | "setns" | "ptrace" => return Err("unsafe syscall allowed".into()),
                _ => {}
            }
        }
    }
    assert_eq!(spec["securityContext"]["fsGroup"], 1000);
    assert_eq!(
        spec["securityContext"]["fsGroupChangePolicy"],
        "OnRootMismatch"
    );
    assert_eq!(init["image"], controller["image"]);
    assert_eq!(init["command"], json!(["/usr/bin/install"]));
    assert_eq!(
        init["args"],
        json!([
            "-m",
            "0600",
            "/source/ca.pem",
            "/source/token",
            "/credentials/"
        ])
    );
    assert!(mounts.iter().all(|m| m["name"] != "source"));
    assert!(mounts.iter().any(|m| m["name"] == "credentials"
        && m["mountPath"] == "/credentials"
        && m["readOnly"] == true));
    assert!(spec["volumes"]
        .as_array()
        .ok_or("volumes")?
        .iter()
        .any(|v| v["name"] == "credentials" && v["emptyDir"]["medium"] == "Memory"));
    for (files, path, key) in [
        (mounts, "/config/instance/main.ncl", "main.ncl"),
        (mounts, "/config/targets.json", "targets.json"),
        (sources, "/source/ca.pem", "ca.pem"),
        (sources, "/source/token", "token"),
    ] {
        assert!(
            files
                .iter()
                .any(|m| m["mountPath"] == path && m["subPath"] == key && m["readOnly"] == true),
            "{path}"
        );
    }
    assert!(controller["args"]
        .as_array()
        .ok_or("args")?
        .windows(2)
        .any(|pair| pair[0] == "--store" && pair[1] == "/state/store"));
    assert!(mounts
        .iter()
        .any(|m| m["mountPath"] == "/state" && m["name"] == "state"));
    Ok(())
}
