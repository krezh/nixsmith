{ lib, pkgs }:

pkgs.rustPlatform.buildRustPackage {
  pname = "nixsmith";
  version = (lib.importTOML ../Cargo.toml).workspace.package.version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../crates
      ../vendor
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;

  buildAndTestSubdir = "crates/cli";

  nativeBuildInputs = [ pkgs.pkg-config ];
  buildInputs = [
    pkgs.aws-lc
    pkgs.zstd
  ];
  nativeCheckInputs = [ pkgs.cacert ];

  # Nix itself is not included, since it has to match the machine's daemon.
  meta = {
    description = "Command line program of Nixsmith, a Kubernetes-native CI, builder and cache for Nix";
    license = lib.licenses.agpl3Only;
    mainProgram = "nixsmith";
    platforms = lib.platforms.linux;
  };
}
