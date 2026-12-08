# The Factory Vault issuer and client certificate profiles for cert-manager v1.21.3.
let Nonempty = std.string.Matches "^.+$" in
let DnsName = std.string.Matches "^[a-z0-9]([a-z0-9.-]*[a-z0-9])?$" in
let HttpsOrigin = std.string.Matches "^https://[a-zA-Z0-9.-]+(:[0-9]{1,5})?$" in
let Metadata = {
  name | String,
  namespace | String,
  labels | { _ : String } | optional,
  annotations | { _ : String } | optional,
} in
let IssuerRef = {
  group | std.contract.from_predicate (fun group => group == "cert-manager.io") | optional,
  kind | std.contract.from_predicate (fun kind => kind == "Issuer") | optional,
  name | DnsName,
} in
{
  Issuer = {
    apiVersion | String,
    kind | String,
    metadata | Metadata,
    spec | {
      vault | {
        server | HttpsOrigin,
        path | Nonempty,
        caBundleSecretRef | {name | DnsName, key | Nonempty},
        auth | {
          kubernetes | {
            mountPath | Nonempty | optional,
            role | Nonempty,
            serviceAccountRef | {name | DnsName},
          },
        },
      },
    },
  },
  Certificate = {
    apiVersion | String,
    kind | String,
    metadata | Metadata,
    spec | {
      issuerRef | IssuerRef,
      secretName | DnsName,
      commonName | String | optional,
      dnsNames | Array String | optional,
      ipAddresses | Array String | optional,
      uris | Array String | optional,
      emailAddresses | Array String | optional,
      usages | Array String | optional,
      duration | String | optional,
      renewBefore | String | optional,
      privateKey | {
        algorithm | std.contract.from_predicate (fun algorithm =>
          algorithm == "RSA" || algorithm == "ECDSA" || algorithm == "Ed25519") | optional,
        size | Number | optional,
        encoding | std.contract.from_predicate (fun encoding =>
          encoding == "PKCS1" || encoding == "PKCS8") | optional,
        rotationPolicy | std.contract.from_predicate (fun policy =>
          policy == "Always" || policy == "Never") | optional,
      } | optional,
      encodeUsagesInRequest | Bool | optional,
    },
  },
}
