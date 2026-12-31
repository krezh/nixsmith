{ lib, pkgs }:

pkgs.stdenv.mkDerivation {
  pname = "nixsmith-web";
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

  cargoDeps = pkgs.rustPlatform.importCargoLock { lockFile = ../Cargo.lock; };

  nativeBuildInputs = [
    pkgs.binaryen
    pkgs.brotli
    pkgs.cargo
    pkgs.lld
    pkgs.rustPlatform.cargoSetupHook
    pkgs.rustc
    pkgs.trunk
    (import ./wasm-bindgen-cli.nix { inherit lib pkgs; })
  ];

  env.NIXSMITH_FONTS = import ./fonts.nix { inherit lib pkgs; };

  buildPhase = ''
    runHook preBuild
    export HOME=$TMPDIR
    (cd crates/web && trunk build --offline=true --dist "$out")
    runHook postBuild
  '';

  # The server sends these when the browser can read them.
  installPhase = ''
    runHook preInstall
    find "$out" -name '*.html' -o -name '*.js' -o -name '*.css' -o -name '*.wasm' -o -name '*.svg' |
      while read -r file; do
        gzip -9 -n -k "$file"
        brotli -q 11 "$file"
      done
    runHook postInstall
  '';

  meta = {
    description = "Web UI of Nixsmith";
    license = [
      lib.licenses.agpl3Only
      lib.licenses.ofl
    ];
    platforms = lib.platforms.linux;
  };
}
