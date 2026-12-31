let Nullable = (import "helpers.ncl").Nullable in
# Both schema versions generate byte-identical contracts for these kinds.
let shared = {
  "v1/Service" = import "contracts/upstream/v1.34.0/service-v1.ncl",
  "v1/ConfigMap" = import "contracts/upstream/v1.34.0/configmap-v1.ncl",
  "v1/Namespace" = import "contracts/upstream/v1.34.0/namespace-v1.ncl",
  "v1/ServiceAccount" = import "contracts/upstream/v1.34.0/serviceaccount-v1.ncl",
  "networking.k8s.io/v1/Ingress" = import "contracts/upstream/v1.34.0/ingress-networking-v1.ncl",
  "networking.k8s.io/v1/NetworkPolicy" = import "contracts/upstream/v1.34.0/networkpolicy-networking-v1.ncl",
} in
let contracts = {
  "1.34.0" = shared & {
    "apps/v1/Deployment" = import "contracts/upstream/v1.34.0/deployment-apps-v1.ncl",
    "apps/v1/StatefulSet" = import "contracts/upstream/v1.34.0/statefulset-apps-v1.ncl",
    "batch/v1/Job" = import "contracts/upstream/v1.34.0/job-batch-v1.ncl",
    "v1/PersistentVolumeClaim" = import "contracts/upstream/v1.34.0/persistentvolumeclaim-v1.ncl",
  },
  "1.37.0" = shared & {
    "apps/v1/Deployment" = import "contracts/v1.37.0/deployment-apps-v1.ncl",
    "apps/v1/StatefulSet" = import "contracts/v1.37.0/statefulset-apps-v1.ncl",
    "batch/v1/Job" = import "contracts/v1.37.0/job-batch-v1.ncl",
    "v1/PersistentVolumeClaim" = import "contracts/v1.37.0/persistentvolumeclaim-v1.ncl",
  },
} in
let Resource = fun schema => std.contract.custom (fun label resource =>
  if !(std.record.has_field schema contracts) then
    'Error {message = "Unsupported Kubernetes schema version"}
  else if !(std.is_record resource) then
    'Error {message = "A Kubernetes resource must be a record"}
  else if !(std.record.has_field "apiVersion" resource && std.record.has_field "kind" resource) then
    'Error {message = "apiVersion and kind are required"}
  else
    let selected = std.record.get schema contracts in
    let key = "%{resource.apiVersion}/%{resource.kind}" in
    if std.record.has_field key selected then
      std.contract.check (std.record.get key selected) label resource
    else
      'Error {message = "Unsupported Kubernetes resource: %{key}"}
) in
{
  target | {
    distribution | String,
    kubernetesVersion | String,
    schemaVersion | String,
    k3sVersion | String | optional,
    ingressClass | Nullable String,
    storageClass | Nullable String,
    networkPolicy | Bool,
  },
  resources | Array (Resource target.schemaVersion),
}
