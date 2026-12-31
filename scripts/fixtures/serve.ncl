# Only for the disposable kind service test.
let profiles = import "/libraries/nickel-k8s/profiles.ncl" in
{
  apiVersion = "nickel-plane/v1",
  id = "serve-test",
  composition = { name = "settings", version = "1" },
  policy.mode = "manage",
  units.settings = {
    backend = "kubernetes",
    target = "cluster",
    configuration = {
      target = profiles.v1_37.kubernetes {},
      resources = [{
        apiVersion = "v1",
        kind = "ConfigMap",
        metadata = { name = "settings", namespace = "demo" },
        data.message = "first",
      }],
    },
  },
}
