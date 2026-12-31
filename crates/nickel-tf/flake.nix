{
  description = "Pinned evaluator for nickel-tf and OpenTofu";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/1c89083e451e891152365b799595cf7790a43325";
  outputs = { nixpkgs, ... }: let
    system = "x86_64-linux";
    pkgs = import nixpkgs { inherit system; };
  in {
    packages.${system} = {
      nickel = pkgs.nickel;
      opentofu = pkgs.opentofu;
      opentofu-local = pkgs.opentofu.withPlugins (p: [ p.hashicorp_random ]);
    };
    devShells.${system}.default = pkgs.mkShell {
      RUSTUP_TOOLCHAIN = "1.101.0";
      packages = [ pkgs.nickel pkgs.opentofu pkgs.rustup pkgs.bubblewrap pkgs.util-linux pkgs.openssl ];
    };
  };
}
