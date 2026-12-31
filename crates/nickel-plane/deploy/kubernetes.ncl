# Enroll eligible nodes with the matching profile first. See SECCOMP.md.
# Supply a pinned image with /usr/bin/install.
let profiles = import "/libraries/nickel-k8s/profiles.ncl" in
let controller_image = "registry.example.com/nickel-plane@sha256:0000000000000000000000000000000000000000000000000000000000000000" in
let restricted = {allowPrivilegeEscalation=false,capabilities.drop=["ALL"]} in
{
 target=profiles.v1_37.kubernetes {},
 resources=[{
  apiVersion="apps/v1",kind="Deployment",metadata={name="nickel-plane",namespace="control"},
  spec={replicas=1,strategy.type="Recreate",selector.matchLabels.app="nickel-plane",template={
   metadata.labels.app="nickel-plane",spec={
    nodeSelector={
     "kubernetes.io/os"="linux","kubernetes.io/arch"="amd64",
     "nickeling.io.node-restriction.kubernetes.io/seccomp"="amd64-v1-4844229d57812212",
    },
    serviceAccountName="nickel-plane",automountServiceAccountToken=false,
    securityContext={runAsNonRoot=true,runAsUser=1000,runAsGroup=1000,fsGroup=1000,
                     fsGroupChangePolicy="OnRootMismatch",seccompProfile.type="RuntimeDefault"},
    # Only the initializer sees the group-readable Secret. Use regular subPath
    # mounts and create private copies owned by the controller's UID.
    initContainers=[{name="stage-credentials",image=controller_image,securityContext=restricted,
     command=["/usr/bin/install"],args=["-m","0600","/source/ca.pem","/source/token","/credentials/"],
     volumeMounts=[
      {name="source",mountPath="/source/ca.pem",subPath="ca.pem",readOnly=true},
      {name="source",mountPath="/source/token",subPath="token",readOnly=true},
      {name="credentials",mountPath="/credentials"},
     ],
    }],
    containers=[{name="controller",image=controller_image,
     securityContext=restricted & {
      seccompProfile={type="Localhost",localhostProfile="nickeling/nickel-plane-amd64-v1.json"},
     },
     args=["serve","--config","/config/instance/main.ncl","--resources","/opt/nickel-plane","--targets","/config/targets.json","--k8s-resources","/opt/nickel-k8s","--store","/state/store"],
     volumeMounts=[
      {name="state",mountPath="/state"},
      {name="config",mountPath="/config/instance/main.ncl",subPath="main.ncl",readOnly=true},
      {name="config",mountPath="/config/targets.json",subPath="targets.json",readOnly=true},
      {name="credentials",mountPath="/credentials",readOnly=true},
     ],
    }],
    volumes=[
     {name="state",persistentVolumeClaim.claimName="nickel-plane"},
     {name="config",configMap.name="nickel-plane-config"},
     {name="source",secret={secretName="nickel-plane-credentials",defaultMode=256}},
     {name="credentials",emptyDir={medium="Memory",sizeLimit="2Mi"}},
    ],
   },
  }},
 }],
}
