{
  lib,
  pkgs,
  postgresql,
  web,
}:

pkgs.rustPlatform.buildRustPackage {
  pname = "nixsmith-workspace";
  version = (lib.importTOML ../Cargo.toml).workspace.package.version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../crates
      ../deploy/chart/crds
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;

  nativeBuildInputs = [ pkgs.pkg-config ];
  buildInputs = [
    pkgs.aws-lc
    pkgs.zstd
  ];

  nativeCheckInputs = [
    pkgs.cacert
    pkgs.chromedriver
    pkgs.chromium
    pkgs.forgejo
    pkgs.gitMinimal
    pkgs.gitea
    postgresql
    pkgs.postgresqlTestHook
  ];
  env.WEB_DIR = web;
  # Chromium draws no text without any system font.
  env.FONTCONFIG_FILE = pkgs.makeFontsConf { fontDirectories = [ pkgs.dejavu_fonts ]; };
  env.postgresqlTestUserOptions = "LOGIN CREATEDB";
  # Chromium writes to its home directory.
  postgresqlTestSetupPost = ''
    export HOME=$TMPDIR
    export DATABASE_URL="postgres:///$PGDATABASE?host=$PGHOST"
  '';

  meta = {
    description = "Kubernetes-native CI, builder and cache for Nix";
    license = lib.licenses.agpl3Only;
    platforms = lib.platforms.linux;
  };
}
