{ lib, pkgs }:

let
  bindings = import ./bindings.nix { inherit lib pkgs; };
in
pkgs.rustPlatform.buildRustPackage {
  pname = "nixsmith-programs";
  version = (lib.importTOML ../Cargo.toml).workspace.package.version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../crates
      ../deploy/chart/crds
      ../vendor
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;

  nativeBuildInputs = [ pkgs.pkg-config ];
  buildInputs = [
    pkgs.aws-lc
    pkgs.zstd
  ]
  ++ bindings.buildInputs;

  inherit (bindings) env;
  # See tests.nix.
  doCheck = false;

  meta = {
    description = "Kubernetes-native CI, builder and cache for Nix";
    license = lib.licenses.agpl3Only;
    platforms = lib.platforms.linux;
  };
}
