//! Namespaced Kubernetes execution with UID ownership and optimistic concurrency.
use crate::{backend::*, model::BackendKind, require, targets::KubernetesTarget, Error, Result};
use nickel_util::files;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, os::unix::fs::MetadataExt, path::Path, time::Duration};
mod creation;
mod private_diagnostics;
mod quantity;
pub trait Api {
    fn request(&mut self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Value)>;
    /// Per-unit requests can retain private diagnostics. Watch requests have no unit workspace.
    fn request_for_unit(
        &mut self,
        _work: &Path,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value)> {
        self.request(method, path, body)
    }
    fn validate_target(&self, _target: &KubernetesTarget) -> Result<()> {
        Ok(())
    }
    fn execution_fingerprint(&self, target: &KubernetesTarget) -> Result<String> {
        ConnectionSnapshot::read(target)?.fingerprint()
    }
    fn legacy_fingerprint(&self, target: &KubernetesTarget) -> Result<String> {
        ConnectionSnapshot::read(target)?.legacy_fingerprint()
    }
}
pub struct Kubernetes<A: Api> {
    pub api: A,
    pub target: KubernetesTarget,
}
pub struct Http {
    agent: ureq::Agent,
    snapshot: ConnectionSnapshot,
}
struct ConnectionSnapshot {
    target: KubernetesTarget,
    ca: Option<Vec<u8>>,
    token: Option<String>,
}
impl ConnectionSnapshot {
    fn read(target: &KubernetesTarget) -> Result<Self> {
        let ca = target
            .ca_file
            .as_ref()
            .map(|path| files::read_limited(path, 1024 * 1024))
            .transpose()?;
        let token = target
            .token_file
            .as_ref()
            .map(|path| {
                let opened = files::open_regular(path)?;
                require(
                    opened.metadata()?.mode() & 0o077 == 0,
                    "Credential file must be private",
                )?;
                let token = String::from_utf8(files::read_file(opened, 64 * 1024)?)
                    .map_err(|_| Error::Invalid("Invalid bearer token encoding".into()))?;
                require(
                    !token.trim().is_empty() && !token.trim().contains(['\r', '\n']),
                    "Invalid bearer token",
                )?;
                Ok::<_, Error>(token)
            })
            .transpose()?;
        Ok(Self {
            target: target.clone(),
            ca,
            token,
        })
    }
    fn validate(&self, target: &KubernetesTarget) -> Result<()> {
        require(
            self.target == *target,
            "Kubernetes target changed; reconnect before continuing",
        )?;
        let current = Self::read(target)?;
        require(
            self.ca == current.ca && self.token == current.token,
            "Kubernetes trust or credentials changed; reconnect before continuing",
        )
    }
    fn fingerprint(&self) -> Result<String> {
        let trust = if let Some(ca) = &self.ca {
            json!({"mode":"explicit","sha256":files::hash(ca)})
        } else {
            // These are the same roots ureq's rustls connector uses for WebPki.
            let anchors: Vec<_> = webpki_roots::TLS_SERVER_ROOTS
                .iter()
                .map(|root| {
                    (
                        root.subject.as_ref(),
                        root.subject_public_key_info.as_ref(),
                        root.name_constraints.as_ref().map(|value| value.as_ref()),
                    )
                })
                .collect();
            json!({"mode":"webpki","sha256":files::hash(&serde_json::to_vec(&anchors)?)})
        };
        Ok(files::hash(&serde_json::to_vec(&json!({
            "domain":"nickel-plane/kubernetes-execution/v1",
            "server":self.target.server,"namespace":self.target.namespace,
            "allowHttpLoopback":self.target.allow_http_loopback,
            "trust":trust,"token":self.token.as_ref().map(|token| files::hash(token.as_bytes()))
        }))?))
    }
    fn legacy_fingerprint(&self) -> Result<String> {
        Ok(files::hash(&serde_json::to_vec(&json!({
            "server":self.target.server,"namespace":self.target.namespace,
            "ca":self.ca.as_ref().map(|bytes| files::hash(bytes))
        }))?))
    }
}
// Never forward server text, object names, field paths or custom reason strings
// into the journal. Both transport and third-party Api implementations can
// supply untrusted diagnostics.
fn status_reason(value: &Value) -> Option<&str> {
    value.as_str().filter(|reason| {
        matches!(
            *reason,
            "Unauthorized"
                | "Forbidden"
                | "NotFound"
                | "AlreadyExists"
                | "Conflict"
                | "Gone"
                | "Invalid"
                | "ServerTimeout"
                | "Timeout"
                | "TooManyRequests"
                | "BadRequest"
                | "MethodNotAllowed"
                | "NotAcceptable"
                | "RequestEntityTooLarge"
                | "UnsupportedMediaType"
                | "InternalError"
                | "ServiceUnavailable"
                | "Expired"
        )
    })
}

fn cause_reason(value: &Value) -> Option<&str> {
    value.as_str().filter(|reason| {
        matches!(
            *reason,
            "FieldValueNotFound"
                | "FieldValueRequired"
                | "FieldValueDuplicate"
                | "FieldValueInvalid"
                | "FieldValueNotSupported"
                | "FieldValueForbidden"
                | "FieldValueTooLong"
                | "FieldValueTooMany"
                | "FieldManagerConflict"
                | "UnexpectedServerResponse"
        )
    })
}

fn status_categories(bytes: &[u8], status: u16, work: Option<&Path>) -> Value {
    let Ok(body) = nickel_util::json::parse_with_limits(bytes, 64 * 1024, 256) else {
        return Value::Null;
    };
    if body["kind"] != "Status" {
        return Value::Null;
    }
    if let Some(work) = work {
        // A storage failure must not change the result of the API operation
        // or include its untrusted details in public status.
        let _ = private_diagnostics::retain(work, status, &body);
    }
    let Some(reason) = status_reason(&body["reason"]) else {
        return Value::Null;
    };
    let mut safe = json!({"reason":reason});
    if let Some(cause) = cause_reason(&body["details"]["causes"][0]["reason"]) {
        safe["cause"] = json!(cause);
    }
    safe
}

fn status_failure(action: &str, status: u16, value: &Value) -> Error {
    let mut message = format!("Kubernetes {action} HTTP {status}");
    if let Some(reason) = status_reason(&value["reason"]) {
        message.push_str(&format!(" {reason}"));
        if let Some(cause) = cause_reason(&value["cause"]) {
            message.push_str(&format!(" ({cause})"));
        }
    }
    if status == 409 {
        Error::Conflict(message)
    } else {
        Error::Backend(message)
    }
}

impl Api for Http {
    fn validate_target(&self, target: &KubernetesTarget) -> Result<()> {
        self.snapshot.validate(target)
    }
    fn execution_fingerprint(&self, target: &KubernetesTarget) -> Result<String> {
        self.snapshot.validate(target)?;
        self.snapshot.fingerprint()
    }
    fn legacy_fingerprint(&self, target: &KubernetesTarget) -> Result<String> {
        self.snapshot.validate(target)?;
        self.snapshot.legacy_fingerprint()
    }
    fn request(&mut self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Value)> {
        self.send(None, method, path, body)
    }
    fn request_for_unit(
        &mut self,
        work: &Path,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value)> {
        let work = self.snapshot.target.private_diagnostics.then_some(work);
        self.send(work, method, path, body)
    }
}
impl Http {
    fn send(
        &mut self,
        work: Option<&Path>,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value)> {
        self.snapshot.validate(&self.snapshot.target)?;
        require(
            path.starts_with('/') && !path.starts_with("//"),
            "Invalid API path",
        )?;
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(format!(
                "{}{path}",
                self.snapshot.target.server.trim_end_matches('/')
            ))
            .header("Accept", "application/json")
            .header(
                "Content-Type",
                if method == "PATCH" && body.is_some_and(Value::is_array) {
                    "application/json-patch+json"
                } else if method == "PATCH" {
                    "application/apply-patch+yaml"
                } else {
                    "application/json"
                },
            );
        if let Some(token) = &self.snapshot.token {
            request = request.header("Authorization", format!("Bearer {}", token.trim()));
        }
        let bytes = body
            .map(serde_json::to_vec)
            .transpose()?
            .unwrap_or_default();
        let request = request
            .body(bytes)
            .map_err(|_| Error::Backend("Kubernetes request encoding".into()))?;
        let request = self
            .agent
            .configure_request(request)
            .timeout_global(Some(Duration::from_secs(if path.contains("watch=true") {
                3
            } else {
                30
            })))
            .build();
        let mut response = self.agent.run(request).map_err(|error| {
            Error::Backend(
                match error {
                    ureq::Error::Timeout(_) => "Kubernetes transport timeout",
                    ureq::Error::Io(_) => "Kubernetes transport I/O",
                    ureq::Error::Protocol(_) => "Kubernetes transport protocol",
                    ureq::Error::HostNotFound => "Kubernetes transport DNS",
                    ureq::Error::Tls(_) | ureq::Error::Rustls(_) => "Kubernetes transport TLS",
                    _ => "Kubernetes transport",
                }
                .into(),
            )
        })?;
        let status = response.status().as_u16();
        let bytes = response
            .body_mut()
            .with_config()
            .limit(4 * 1024 * 1024)
            .read_to_vec()
            .map_err(|_| Error::Backend("Kubernetes response limit/transport".into()))?;
        if !(200..300).contains(&status) {
            return Ok((status, status_categories(&bytes, status, work)));
        }
        let value = if bytes.is_empty() {
            Value::Null
        } else if path.contains("watch=true") {
            let mut events = Vec::new();
            for line in bytes.split(|b| *b == b'\n').filter(|line| !line.is_empty()) {
                require(events.len() < 4096, "Kubernetes watch event limit")?;
                events.push(
                    nickel_util::json::parse(line)
                        .map_err(|_| Error::Backend("Kubernetes watch JSON".into()))?,
                );
            }
            Value::Array(events)
        } else {
            nickel_util::json::parse(&bytes)
                .map_err(|_| Error::Backend("Kubernetes response JSON".into()))?
        };
        Ok((status, value))
    }
}
fn ca_roots(bytes: &[u8]) -> Result<ureq::tls::RootCerts> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let invalid = || Error::Invalid("Invalid Kubernetes CA bundle".into());
    let mut rest = std::str::from_utf8(bytes)
        .map_err(|_| invalid())?
        .trim_ascii();
    let mut certificates = Vec::new();
    // parse_pem can skip unknown sections. Require every nonblank section
    // to be a certificate and reject partial rotations and private keys.
    while !rest.is_empty() {
        require(
            certificates.len() < 256,
            "Kubernetes CA certificate count exceeds 256",
        )?;
        let body = rest.strip_prefix(BEGIN).ok_or_else(invalid)?;
        let (payload, tail) = body.split_once(END).ok_or_else(invalid)?;
        if payload.contains('-') || payload.trim_ascii().is_empty() {
            return Err(invalid());
        }
        let block = &rest.as_bytes()[..rest.len() - tail.len()];
        let cert = ureq::tls::Certificate::from_pem(block).map_err(|_| invalid())?;
        certificates.push(cert);
        rest = tail.trim_ascii_start();
    }
    require(!certificates.is_empty(), "Empty Kubernetes CA bundle")?;
    Ok(ureq::tls::RootCerts::from(certificates))
}

impl Kubernetes<Http> {
    pub fn connect(target: KubernetesTarget) -> Result<Self> {
        let uri: ureq::http::Uri = target
            .server
            .parse()
            .map_err(|_| Error::Invalid("Invalid Kubernetes server URL".into()))?;
        let local = target.allow_http_loopback
            && uri.scheme_str() == Some("http")
            && matches!(uri.host(), Some("127.0.0.1" | "[::1]"));
        require((uri.scheme_str()==Some("https")||local)&&!target.server.contains(['@','?','#'])&&matches!(uri.path(),""|"/"),"Kubernetes requires an explicit HTTPS server; HTTP is restricted to opted-in loopback fixtures")?;
        validate_name(&target.namespace)?;
        let snapshot = ConnectionSnapshot::read(&target)?;
        let mut config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(30)));
        if let Some(bytes) = &snapshot.ca {
            config = config.tls_config(
                ureq::tls::TlsConfig::builder()
                    .root_certs(ca_roots(bytes)?)
                    .build(),
            );
        }
        let api = Http {
            agent: config.build().new_agent(),
            snapshot,
        };
        Ok(Self { api, target })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Entry {
    path: String,
    uid: String,
    resource_version: String,
    kind: String,
    name: String,
    #[serde(default)]
    missing: bool,
    #[serde(default)]
    pending_apply: bool,
    #[serde(default)]
    pending_initialization: bool,
    #[serde(default)]
    deferred_changes: bool,
    #[serde(default)]
    initialization_artifact_sha256: Option<String>,
    #[serde(default)]
    creation_operation: Option<String>,
    #[serde(default)]
    creation_fields_sha256: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Action {
    method: String,
    path: String,
    body: Value,
}
const TRANSFER_PHASE: &str = "ownership-transfer";

fn is_transfer(change: &PreparedChange) -> Result<bool> {
    match change.payload.get("phase") {
        None => Ok(false), // Historical ordinary apply plans have no phase field.
        Some(Value::String(phase)) if phase == TRANSFER_PHASE => Ok(true),
        _ => Err(Error::Invalid("Unknown Kubernetes change phase".into())),
    }
}

/// POST and SSA use distinct managed-field identities even with the same manager.
/// Transfer only an unambiguous existing owner; never reset or acquire fields.
fn ownership_transfer(object: &Value, manager: &str) -> Result<Option<Value>> {
    let Some(fields) = object["metadata"].get("managedFields") else {
        return Ok(None);
    };
    let fields = fields
        .as_array()
        .ok_or_else(|| Error::Backend("Invalid Kubernetes managed fields".into()))?;
    let own: Vec<_> = fields
        .iter()
        .enumerate()
        .filter(|(_, field)| {
            field["manager"] == manager
                && field["subresource"].as_str().unwrap_or_default().is_empty()
        })
        .collect();
    if !own.iter().any(|(_, field)| field["operation"] == "Update") {
        return Ok(None);
    }
    require(
        own.len() == 1,
        "Ambiguous Kubernetes field ownership; explicit managed-fields migration is required",
    )?;
    let (index, field) = own[0];
    require(
        field["apiVersion"] == object["apiVersion"]
            && field["fieldsType"] == "FieldsV1"
            && field["fieldsV1"].is_object(),
        "Unsupported Kubernetes field ownership; explicit managed-fields migration is required",
    )?;
    require(
        serde_json::to_vec(field)?.len() <= 256 * 1024,
        "Kubernetes field ownership entry exceeds 256 KiB",
    )?;
    Ok(Some(json!([
        {"op":"test","path":"/metadata/uid","value":text(object,"/metadata/uid")?},
        {"op":"test","path":"/metadata/resourceVersion","value":text(object,"/metadata/resourceVersion")?},
        {"op":"test","path":format!("/metadata/managedFields/{index}"),"value":field},
        {"op":"replace","path":format!("/metadata/managedFields/{index}/operation"),"value":"Apply"}
    ])))
}

fn verify_transfer(before: &Value, after: &Value, patch: &Value) -> Result<()> {
    let mut expected = before.clone();
    let pointer = text(&patch[3], "/path")?;
    *expected
        .pointer_mut(pointer)
        .ok_or_else(|| Error::Invalid("Invalid ownership transfer path".into()))? = json!("Apply");
    let normalize = |mut object: Value| -> Result<Value> {
        let metadata = object["metadata"]
            .as_object_mut()
            .ok_or_else(|| Error::Backend("Invalid Kubernetes transfer metadata".into()))?;
        metadata.remove("resourceVersion");
        // The API may reorder entries while encoding its internal manager map.
        let fields = metadata
            .get_mut("managedFields")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| Error::Backend("Missing Kubernetes transfer ownership".into()))?;
        let mut sorted: Vec<_> = fields
            .iter()
            .map(serde_json::to_string)
            .collect::<std::result::Result<_, _>>()?;
        sorted.sort();
        *fields = sorted.into_iter().map(Value::String).collect();
        Ok(object)
    };
    require(
        normalize(expected)? == normalize(after.clone())?,
        "Kubernetes ownership transfer changed unexpected fields",
    )
}
fn validate_name(name: &str) -> Result<()> {
    require(
        !name.is_empty()
            && name.len() <= 253
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.'),
        "Invalid Kubernetes object name",
    )
}
fn text<'a>(value: &'a Value, pointer: &str) -> Result<&'a str> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Backend(format!("Kubernetes field absent: {pointer}")))
}
fn prefix(api: &str, kind: &str) -> Result<(&'static str, &'static str)> {
    match (api, kind) {
        ("v1", "ConfigMap") => Ok(("/api/v1", "configmaps")),
        ("v1", "Service") => Ok(("/api/v1", "services")),
        ("v1", "ServiceAccount") => Ok(("/api/v1", "serviceaccounts")),
        ("v1", "PersistentVolumeClaim") => Ok(("/api/v1", "persistentvolumeclaims")),
        ("apps/v1", "Deployment") => Ok(("/apis/apps/v1", "deployments")),
        ("apps/v1", "StatefulSet") => Ok(("/apis/apps/v1", "statefulsets")),
        ("networking.k8s.io/v1", "NetworkPolicy") => {
            Ok(("/apis/networking.k8s.io/v1", "networkpolicies"))
        }
        ("networking.k8s.io/v1", "Ingress") => Ok(("/apis/networking.k8s.io/v1", "ingresses")),
        _ => Err(Error::Unsupported(
            "Kubernetes execution supports the documented namespaced kinds only".into(),
        )),
    }
}
fn ownership(context: &Context) -> String {
    files::hash(format!("{}/{}/{}", context.owner, context.instance, context.unit_id).as_bytes())
        [..32]
        .into()
}
fn manager(context: &Context) -> String {
    format!("nickel-plane-{}", ownership(context))
}
fn inventory(value: &Value) -> Result<BTreeMap<String, Entry>> {
    if value.is_null() {
        Ok(BTreeMap::new())
    } else {
        Ok(serde_json::from_value(value.clone())?)
    }
}
fn desired(context: &Context, namespace: &str) -> Result<BTreeMap<String, Value>> {
    let items = context.artifact["items"]
        .as_array()
        .ok_or_else(|| Error::Invalid("Expected Kubernetes List".into()))?;
    require(items.len() <= 256, "Too many Kubernetes objects")?;
    let mut result = BTreeMap::new();
    for item in items {
        let name = text(item, "/metadata/name")?;
        validate_name(name)?;
        require(
            text(item, "/metadata/namespace")? == namespace,
            "Kubernetes object is outside target namespace",
        )?;
        let (base, plural) = prefix(text(item, "/apiVersion")?, text(item, "/kind")?)?;
        let path = format!("{base}/namespaces/{namespace}/{plural}/{name}");
        let mut item = item.clone();
        for key in [
            "uid",
            "resourceVersion",
            "managedFields",
            "creationTimestamp",
            "deletionTimestamp",
            "generation",
        ] {
            require(
                item["metadata"].get(key).is_none(),
                "Server-owned metadata cannot be configured",
            )?;
        }
        for group in ["labels", "annotations"] {
            if let Some(fields) = item["metadata"][group].as_object() {
                require(
                    !fields.keys().any(|key| key.starts_with("nickel-plane.io/")),
                    "Reserved controller metadata",
                )?;
            }
        }
        item["metadata"]["labels"]["nickel-plane.io/owner"] = json!(ownership(context));
        require(
            result.insert(path, item).is_none(),
            "Duplicate Kubernetes object identity",
        )?;
    }
    Ok(result)
}
fn subset(desired: &Value, actual: &Value) -> bool {
    fn compare(want: &Value, have: &Value, path: &str, kind: &str) -> bool {
        match want {
            Value::Object(fields) => have.as_object().is_some_and(|object| {
                fields.iter().all(|(key, value)| {
                    let next = format!("{path}/{key}");
                    if let Some(actual) = object.get(key) {
                        return compare(value, actual, &next, kind);
                    }
                    // Supported native APIs omit empty slices and these empty maps.
                    // Do not erase empty selector/affinity structs: omission can have
                    // different semantics, even though both serialize as records.
                    value.is_null()
                        || value.as_array().is_some_and(Vec::is_empty)
                        || (value.as_object().is_some_and(serde_json::Map::is_empty)
                            && (matches!(
                                key.as_str(),
                                "labels"
                                    | "annotations"
                                    | "matchLabels"
                                    | "nodeSelector"
                                    | "limits"
                                    | "requests"
                            ) || (kind == "ConfigMap"
                                && matches!(next.as_str(), "/data" | "/binaryData"))
                                || (kind == "Service" && next == "/spec/selector")))
                })
            }),
            Value::Array(items) => have.as_array().is_some_and(|actual| {
                items.len() == actual.len()
                    && items
                        .iter()
                        .zip(actual)
                        .enumerate()
                        .all(|(i, (a, b))| compare(a, b, &format!("{path}/{i}"), kind))
            }),
            _ => {
                if want == have {
                    return true;
                }
                let want = match want {
                    Value::String(value) => std::borrow::Cow::Borrowed(value.as_str()),
                    Value::Number(value) => std::borrow::Cow::Owned(value.to_string()),
                    _ => return false,
                };
                let have = match have {
                    Value::String(value) => std::borrow::Cow::Borrowed(value.as_str()),
                    Value::Number(value) => std::borrow::Cow::Owned(value.to_string()),
                    _ => return false,
                };
                quantity::equivalent(kind, path, &want, &have)
            }
        }
    }
    compare(
        desired,
        actual,
        "",
        desired["kind"].as_str().unwrap_or_default(),
    )
}

fn ready(object: &Value) -> Result<Readiness> {
    if !object["metadata"]["deletionTimestamp"].is_null() {
        return Ok(Readiness::NotReady);
    }
    let kind = object["kind"].as_str().unwrap_or_default();
    let yes = match kind {
        "ConfigMap" | "ServiceAccount" | "NetworkPolicy" => true,
        "PersistentVolumeClaim" => object["status"]["phase"] == "Bound",
        "Ingress" => object["status"]["loadBalancer"]["ingress"]
            .as_array()
            .is_some_and(|a| !a.is_empty()),
        "Service" => {
            if object["spec"]["type"] == "ExternalName" {
                object["spec"]["externalName"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
            } else if object["spec"]["type"] == "LoadBalancer" {
                object["status"]["loadBalancer"]["ingress"]
                    .as_array()
                    .is_some_and(|a| !a.is_empty())
            } else {
                object["spec"]["clusterIP"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
            }
        }
        "Deployment" => {
            if object["status"]["observedGeneration"].as_u64().unwrap_or(0)
                < object["metadata"]["generation"].as_u64().unwrap_or(1)
            {
                return Ok(Readiness::NotReady);
            }
            if object["status"]["conditions"]
                .as_array()
                .is_some_and(|conditions| {
                    conditions.iter().any(|condition| {
                        condition["type"] == "Progressing" && condition["status"] == "False"
                    })
                })
            {
                return Ok(Readiness::Failed);
            }
            let replicas = object["spec"]["replicas"].as_u64().unwrap_or(1);
            [
                "replicas",
                "readyReplicas",
                "updatedReplicas",
                "availableReplicas",
            ]
            .iter()
            .all(|field| object["status"][field].as_u64().unwrap_or(0) == replicas)
        }
        "StatefulSet" => {
            let replicas = object["spec"]["replicas"].as_u64().unwrap_or(1);
            object["status"]["observedGeneration"].as_u64().unwrap_or(0)
                >= object["metadata"]["generation"].as_u64().unwrap_or(1)
                && object["status"]["readyReplicas"].as_u64().unwrap_or(0) >= replicas
                && object["status"]["updatedReplicas"].as_u64().unwrap_or(0) >= replicas
        }
        _ => return Ok(Readiness::Unsupported),
    };
    Ok(if yes {
        Readiness::Ready
    } else {
        Readiness::NotReady
    })
}
impl<A: Api> Kubernetes<A> {
    fn get(&mut self, context: &Context, path: &str) -> Result<Option<Value>> {
        self.api.validate_target(&self.target)?;
        let (status, value) = self
            .api
            .request_for_unit(&context.work, "GET", path, None)?;
        match status {
            200 => Ok(Some(value)),
            404 => Ok(None),
            _ => Err(status_failure("GET", status, &value)),
        }
    }
    fn mutate(
        &mut self,
        context: &Context,
        method: &str,
        path: &str,
        body: &Value,
    ) -> Result<Value> {
        self.api.validate_target(&self.target)?;
        let (status, value) = self
            .api
            .request_for_unit(&context.work, method, path, Some(body))?;
        match status {
            200..=299 => Ok(value),
            _ => Err(status_failure(method, status, &value)),
        }
    }
    fn owned(
        &self,
        context: &Context,
        path: &str,
        object: &Value,
        previous: &BTreeMap<String, Entry>,
    ) -> Result<()> {
        let intended_create = context.interrupted.as_ref().is_some_and(|operation| {
            object["metadata"]["annotations"]["nickel-plane.io/operation"] == operation.operation
                && operation.payload["creates"]
                    .as_array()
                    .is_some_and(|keys| keys.iter().any(|k| k.as_str() == Some(path)))
        });
        let matches = previous.get(path).map_or(intended_create, |old| {
            object["metadata"]["uid"] == old.uid || (old.missing && intended_create)
        });
        if !matches || object["metadata"]["labels"]["nickel-plane.io/owner"] != ownership(context) {
            return Err(Error::Conflict(
                "Kubernetes object is unowned or its UID changed".into(),
            ));
        }
        Ok(())
    }
}
impl<A: Api> Backend for Kubernetes<A> {
    fn kind(&self) -> BackendKind {
        BackendKind::Kubernetes
    }
    fn fingerprint(&self) -> Result<String> {
        self.api.validate_target(&self.target)?;
        self.api.legacy_fingerprint(&self.target)
    }
    fn target_identity(&self) -> Result<String> {
        self.api.validate_target(&self.target)?;
        Ok(files::hash(&serde_json::to_vec(&json!({
            "domain":"nickel-plane/kubernetes-target/v1",
            "server":self.target.server,"namespace":self.target.namespace
        }))?))
    }
    fn execution_fingerprint(&self) -> Result<String> {
        self.api.execution_fingerprint(&self.target)
    }
    fn legacy_fingerprint(&self) -> Result<String> {
        self.api.validate_target(&self.target)?;
        let Some(path) = &self.target.previous_ca_file else {
            return self.fingerprint();
        };
        let ca = files::hash(&files::read_limited(path, 1024 * 1024)?);
        Ok(files::hash(&serde_json::to_vec(&json!({
            "server":self.target.server,"namespace":self.target.namespace,"ca":ca
        }))?))
    }
    fn poll_events(&mut self, value: &Value) -> Result<bool> {
        self.api.validate_target(&self.target)?;
        // Watch one known object as a scheduling hint, bounded by server timeout.
        // Full periodic observation covers every object and missed/expired events.
        let entries = inventory(value)?;
        let Some(entry) = entries.values().find(|e| !e.missing) else {
            return Ok(false);
        };
        require(
            entry
                .resource_version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "Invalid resourceVersion",
        )?;
        validate_name(&entry.name)?;
        let collection = entry
            .path
            .rsplit_once('/')
            .ok_or_else(|| Error::Invalid("Invalid inventory path".into()))?
            .0;
        let path=format!("{collection}?watch=true&timeoutSeconds=1&allowWatchBookmarks=true&fieldSelector=metadata.name%3D{}&resourceVersion={}",entry.name,entry.resource_version);
        let (status, events) = self.api.request("GET", &path, None)?;
        if status == 410 {
            return Ok(true);
        }
        if status != 200 {
            return Err(status_failure("watch", status, &events));
        }
        Ok(events
            .as_array()
            .is_some_and(|a| a.iter().any(|e| e["type"] != "BOOKMARK")))
    }
    fn observe(&mut self, context: &Context) -> Result<Observation> {
        self.api.validate_target(&self.target)?;
        let wanted = desired(context, &self.target.namespace)?;
        let previous = inventory(&context.inventory)?;
        let interrupted_transfer = context
            .interrupted
            .as_ref()
            .map(is_transfer)
            .transpose()?
            .unwrap_or(false);
        let journal_actions: Vec<Action> = context
            .interrupted
            .as_ref()
            .map(|change| serde_json::from_value(change.payload["actions"].clone()))
            .transpose()?
            .unwrap_or_default();
        let mut actual = BTreeMap::new();
        let mut preconditions = BTreeMap::<String, Value>::new();
        let mut outputs = json!({"resources":{}});
        let mut exists = true;
        let mut drifted = false;
        let mut readiness = Readiness::Ready;
        let mut keys: std::collections::BTreeSet<_> =
            wanted.keys().chain(previous.keys()).cloned().collect();
        if let Some(operation) = &context.interrupted {
            if let Some(creates) = operation.payload["creates"].as_array() {
                for path in creates {
                    keys.insert(
                        path.as_str()
                            .ok_or_else(|| {
                                Error::Invalid("Invalid interrupted creation path".into())
                            })?
                            .to_string(),
                    );
                }
            }
        }
        for path in keys {
            if let Some(object) = self.get(context, &path)? {
                self.owned(context, &path, &object, &previous)?;
                let mut pending_apply = previous.get(&path).is_some_and(|e| e.pending_apply);
                if let Some(change) = &context.interrupted {
                    if journal_actions.iter().any(|action| {
                        action.method == "PATCH" && action.path.split('?').next() == Some(&path)
                    }) {
                        if interrupted_transfer {
                            // The journal proves this path was already owned; a
                            // lost transfer response must not lose the next SSA.
                            pending_apply = true;
                        } else if object["metadata"]["annotations"]["nickel-plane.io/operation"]
                            == change.operation
                        {
                            pending_apply = false;
                        }
                    }
                }
                let entry = Entry {
                    path: path.clone(),
                    uid: text(&object, "/metadata/uid")?.into(),
                    resource_version: text(&object, "/metadata/resourceVersion")?.into(),
                    kind: text(&object, "/kind")?.into(),
                    name: text(&object, "/metadata/name")?.into(),
                    missing: false,
                    pending_apply,
                    pending_initialization: previous
                        .get(&path)
                        .is_some_and(|entry| entry.pending_initialization),
                    deferred_changes: previous
                        .get(&path)
                        .is_some_and(|entry| entry.deferred_changes),
                    initialization_artifact_sha256: previous
                        .get(&path)
                        .and_then(|entry| entry.initialization_artifact_sha256.clone()),
                    creation_operation: previous
                        .get(&path)
                        .and_then(|entry| entry.creation_operation.clone()),
                    creation_fields_sha256: previous
                        .get(&path)
                        .and_then(|entry| entry.creation_fields_sha256.clone()),
                };
                preconditions.insert(
                    path.clone(),
                    json!({"uid":entry.uid,"resourceVersion":entry.resource_version}),
                );
                outputs["resources"][&entry.kind][&entry.name] = object.clone();
                if let Some(want) = wanted.get(&path) {
                    drifted |= (entry.pending_apply || entry.pending_initialization)
                        || !subset(want, &object);
                    let mut r = ready(&object)?;
                    if (entry.pending_apply || entry.pending_initialization)
                        && r != Readiness::Failed
                    {
                        r = Readiness::NotReady;
                    }
                    if r != Readiness::Ready && readiness != Readiness::Failed {
                        readiness = r;
                    }
                } else {
                    drifted = true;
                }
                actual.insert(path, entry);
            } else {
                preconditions.insert(path.clone(), Value::Null);
                if wanted.contains_key(&path) {
                    exists = false;
                    drifted = true;
                    if readiness != Readiness::Failed {
                        readiness = Readiness::NotReady;
                    }
                    if let Some(old) = previous.get(&path) {
                        let mut history = old.clone();
                        history.missing = true;
                        actual.insert(path, history);
                    }
                }
            }
        }
        Ok(Observation {
            exists,
            drifted,
            readiness,
            outputs: select_outputs(
                &outputs,
                &context.unit.outputs,
                &[],
                &format!("kubernetes://{}/{}", context.instance, context.unit_id),
            )?,
            inventory: serde_json::to_value(actual)?,
            preconditions: serde_json::to_value(preconditions)?,
        })
    }
    fn prepare_change(
        &mut self,
        context: &Context,
        observed: &Observation,
        operation: &str,
    ) -> Result<PreparedChange> {
        self.api.validate_target(&self.target)?;
        if let Some(change) = creation::prepare(self, context, observed, operation)? {
            return Ok(change);
        }
        let wanted = desired(context, &self.target.namespace)?;
        let old = inventory(&context.inventory)?;
        let present = inventory(&observed.inventory)?;
        let mut actions = Vec::new();
        let mut creates = Vec::new();
        let mut summary = ChangeSummary::default();
        let mut transfer_bytes =
            serde_json::to_vec(&json!({"phase":TRANSFER_PHASE,"actions":[],"creates":[]}))?.len();
        for path in wanted.keys() {
            let Some(entry) = present.get(path).filter(|entry| !entry.missing) else {
                continue;
            };
            let object = self.get(context, path)?.ok_or_else(|| {
                Error::Conflict("Kubernetes ownership transfer snapshot is stale".into())
            })?;
            self.owned(context, path, &object, &present)?;
            require(
                text(&object, "/metadata/uid")? == entry.uid
                    && text(&object, "/metadata/resourceVersion")? == entry.resource_version,
                "Kubernetes ownership transfer snapshot is stale",
            )?;
            if let Some(body) = ownership_transfer(&object, &manager(context))? {
                let route = format!("{path}?fieldManager={}", manager(context));
                let action = Action {
                    method: "PATCH".into(),
                    path: route,
                    body,
                };
                // Account for action metadata and separators as well as fieldsets
                // before retaining another patch in the prepared payload.
                transfer_bytes = transfer_bytes
                    .saturating_add(serde_json::to_vec(&action)?.len())
                    .saturating_add(1);
                require(
                    transfer_bytes <= 4 * 1024 * 1024,
                    "Kubernetes ownership transfer plan exceeds 4 MiB",
                )?;
                let result = self.mutate(
                    context,
                    "PATCH",
                    &format!("{}&dryRun=All", action.path),
                    &action.body,
                )?;
                verify_transfer(&object, &result, &action.body)?;
                actions.push(action);
            }
        }
        if !actions.is_empty() {
            summary.field_ownership_transfers = actions.len();
            return Ok(PreparedChange {
                operation: operation.into(),
                revision: context.revision.clone(),
                artifact_sha256: context.artifact_sha256.clone(),
                target_sha256: self.execution_fingerprint()?,
                summary,
                payload: json!({"phase":TRANSFER_PHASE,"actions":actions,"creates":[]}),
                preconditions: observed.preconditions.clone(),
            });
        }
        for (path, body) in &wanted {
            let mut body = body.clone();
            body["metadata"]["annotations"]["nickel-plane.io/operation"] = json!(operation);
            let (method, route) = if let Some(entry) = present.get(path).filter(|e| !e.missing) {
                body["metadata"]["uid"] = json!(entry.uid);
                body["metadata"]["resourceVersion"] = json!(entry.resource_version);
                summary.updates += 1;
                ("PATCH", path.clone())
            } else {
                summary.creates += 1;
                summary.replacements += usize::from(old.contains_key(path));
                creates.push(path.clone());
                (
                    "POST",
                    path.rsplit_once('/')
                        .ok_or_else(|| Error::Invalid("Invalid object path".into()))?
                        .0
                        .into(),
                )
            };
            let route = format!("{route}?fieldManager={}&dryRun=All", manager(context));
            self.mutate(context, method, &route, &body)?;
            actions.push(Action {
                method: method.into(),
                path: route.replace("&dryRun=All", ""),
                body,
            });
        }
        for (path, entry) in &present {
            if !wanted.contains_key(path) && !entry.missing {
                summary.deletes += 1;
                actions.push(Action{method:"DELETE".into(),path:path.clone(),body:json!({"apiVersion":"v1","kind":"DeleteOptions","preconditions":{"uid":entry.uid,"resourceVersion":entry.resource_version},"propagationPolicy":"Background"})});
            }
        }
        Ok(PreparedChange {
            operation: operation.into(),
            revision: context.revision.clone(),
            artifact_sha256: context.artifact_sha256.clone(),
            target_sha256: self.execution_fingerprint()?,
            summary,
            payload: json!({"actions":actions,"creates":creates}),
            preconditions: observed.preconditions.clone(),
        })
    }
    fn recover_change(
        &mut self,
        context: &Context,
        change: &PreparedChange,
        journal: &mut dyn OperationJournal,
    ) -> Result<RecoveryDisposition> {
        if creation::handles(change) {
            creation::recover(self, context, change, journal)
        } else {
            Ok(RecoveryDisposition::Legacy)
        }
    }
    fn execute_change_with_journal(
        &mut self,
        context: &Context,
        change: &PreparedChange,
        journal: &mut dyn OperationJournal,
    ) -> Result<Observation> {
        if creation::handles(change) {
            creation::execute(self, context, change, journal)
        } else {
            self.execute_change(context, change)
        }
    }
    fn execute_change(
        &mut self,
        context: &Context,
        change: &PreparedChange,
    ) -> Result<Observation> {
        require(
            !creation::handles(change),
            "Compound creation requires a durable operation journal",
        )?;
        let transfer = is_transfer(change)?;
        require(
            change.revision == context.revision
                && change.artifact_sha256 == context.artifact_sha256
                && change.target_sha256 == self.execution_fingerprint()?,
            "Stale Kubernetes change",
        )?;
        let observed = self.observe(context)?;
        require(
            observed.preconditions == change.preconditions,
            "Kubernetes change preconditions are stale",
        )?;
        let actions: Vec<Action> = serde_json::from_value(change.payload["actions"].clone())?;
        let mut updated = inventory(&observed.inventory)?;
        for action in actions {
            let before = if transfer {
                let path = action
                    .path
                    .split('?')
                    .next()
                    .ok_or_else(|| Error::Invalid("Invalid transfer action path".into()))?;
                Some(self.get(context, path)?.ok_or_else(|| {
                    Error::Conflict("Kubernetes transfer object disappeared".into())
                })?)
            } else {
                None
            };
            let result = self.mutate(context, &action.method, &action.path, &action.body)?;
            if let Some(before) = before {
                verify_transfer(&before, &result, &action.body)?;
            }
            if action.method == "DELETE" {
                if self.get(context, &action.path)?.is_none() {
                    updated.remove(&action.path);
                }
                continue;
            }
            let name = text(&result, "/metadata/name")?;
            let path = action
                .path
                .split('?')
                .next()
                .ok_or_else(|| Error::Invalid("Invalid action path".into()))?;
            let path = if action.method == "POST" {
                format!("{path}/{name}")
            } else {
                path.into()
            };
            updated.insert(
                path.clone(),
                Entry {
                    path,
                    uid: text(&result, "/metadata/uid")?.into(),
                    resource_version: text(&result, "/metadata/resourceVersion")?.into(),
                    kind: text(&result, "/kind")?.into(),
                    name: name.into(),
                    missing: false,
                    pending_apply: transfer,
                    pending_initialization: false,
                    deferred_changes: false,
                    initialization_artifact_sha256: None,
                    creation_operation: None,
                    creation_fields_sha256: None,
                },
            );
        }
        let mut after = context.clone();
        after.inventory = serde_json::to_value(updated)?;
        after.interrupted = Some(change.clone());
        self.observe(&after)
    }
    fn observe_removal(&mut self, context: &Context) -> Result<Observation> {
        let mut empty = context.clone();
        empty.artifact["items"] = json!([]);
        let mut result = self.observe(&empty)?;
        // Missing historical objects have no delete action or retained inventory.
        // Excluding them keeps the saved preconditions stable on the next read.
        if let Some(preconditions) = result.preconditions.as_object_mut() {
            preconditions.retain(|_, value| !value.is_null());
        }
        result.exists = result.inventory.as_object().is_some_and(|m| !m.is_empty());
        Ok(result)
    }
    fn prepare_removal(
        &mut self,
        context: &Context,
        observed: &Observation,
        operation: &str,
    ) -> Result<PreparedChange> {
        let mut empty = context.clone();
        empty.artifact["items"] = json!([]);
        self.prepare_change(&empty, observed, operation)
    }
    fn execute_removal(
        &mut self,
        context: &Context,
        change: &PreparedChange,
    ) -> Result<Observation> {
        let actions: Vec<Action> = serde_json::from_value(change.payload["actions"].clone())?;
        require(
            actions.iter().all(|a| a.method == "DELETE"),
            "Expected a deletion plan",
        )?;
        let mut empty = context.clone();
        empty.artifact["items"] = json!([]);
        let observed = self.observe_removal(context)?;
        require(
            observed.preconditions == change.preconditions,
            "Kubernetes removal preconditions are stale",
        )?;
        // execute_change checks the same inventory snapshot, with absent objects
        // already excluded just as they were during removal planning.
        empty.inventory = observed.inventory;
        empty.interrupted = None;
        let mut result = self.execute_change(&empty, change)?;
        result.exists = result.inventory.as_object().is_some_and(|m| !m.is_empty());
        Ok(result)
    }
    fn remove(&mut self, context: &Context, _observed: &Observation) -> Result<Observation> {
        let observed = self.observe_removal(context)?;
        let plan = self.prepare_removal(context, &observed, "remove")?;
        self.execute_removal(context, &plan)
    }
}
