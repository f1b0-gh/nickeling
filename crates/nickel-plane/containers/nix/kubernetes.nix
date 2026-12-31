# Kubernetes-only image for the rendered Deployment and the kind fixture.
# Use the same frozen resources and Cargo source selection as the service images.
{ pkgs }:
let
  packages = import ./packages.nix {
    inherit pkgs;
    profile.adapters = [ "kubernetes" ];
  };
  path = pkgs.lib.makeBinPath [ packages.plane pkgs.nix pkgs.bubblewrap pkgs.util-linux ];
in
pkgs.dockerTools.buildLayeredImage {
  name = "localhost/nickel-plane-kubernetes";
  # dockerTools derives the tag from the immutable build inputs.
  tag = null;
  maxLayers = 8;
  contents = [ pkgs.nickel ];
  includeNixDB = true;
  extraCommands = ''
    mkdir -p etc/nix usr/bin tmp opt home/plane config/instance credentials source state
    chmod 1777 tmp
    chmod 0700 home/plane nix/var/nix
    ln -s ${pkgs.coreutils}/bin/install usr/bin/install
    cp -r ${packages.planeResources} opt/nickel-plane
    cp -r ${packages.k8sResources} opt/nickel-k8s
    echo 'plane:x:1000:1000:controller:/home/plane:/bin/false' > etc/passwd
    echo 'plane:x:1000:' > etc/group
    echo 'hosts: files dns' > etc/nsswitch.conf
    cat > etc/nix/nix.conf <<'EOF'
    store = local
    build-users-group =
    substituters =
    flake-registry =
    experimental-features = nix-command flakes
    accept-flake-config = false
    EOF
  '';
  # Only the private store root and local database need to accept new staged
  # paths. The locked closure itself remains owned by root.
  fakeRootCommands = ''
    chown -R 1000:1000 home/plane nix/var/nix
    chown 1000:1000 nix/store
  '';
  config = {
    Entrypoint = [ "${packages.plane}/bin/nickel-plane" ];
    User = "1000:1000";
    Env = [ "PATH=${path}" "HOME=/home/plane" "NIX_REMOTE=local" ];
  };
}
