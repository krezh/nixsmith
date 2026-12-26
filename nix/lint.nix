{ pkgs, workspace }:

workspace.overrideAttrs (previous: {
  pname = "nixsmith-lint";
  nativeBuildInputs = previous.nativeBuildInputs ++ [
    pkgs.clippy
    pkgs.rustfmt
  ];
  buildPhase = ''
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets --locked --offline --keep-going -- -D warnings
  '';
  doCheck = false;
  installPhase = "touch $out";
})
