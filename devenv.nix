{
  config,
  lib,
  pkgs,
  ...
}:

let
  bindings = import ./nix/bindings.nix { inherit lib pkgs; };
in
{
  services.postgres = {
    enable = true;
    package = pkgs.postgresql_18;
    settings = import ./nix/test-database.nix;
  };
  env.DATABASE_URL = "postgres:///postgres?host=${config.env.PGHOST}";

  env.LIBCLANG_PATH = bindings.env.LIBCLANG_PATH;
  env.BINDGEN_EXTRA_CLANG_ARGS = bindings.env.BINDGEN_EXTRA_CLANG_ARGS;
  env.NIXSMITH_FONTS = import ./nix/fonts.nix { inherit lib pkgs; };
  env.WEB_DIR = "${config.devenv.root}/target/site";

  packages = [
    # The tests of the git hosts start their own.
    pkgs.forgejo
    pkgs.gitMinimal
    pkgs.gitea
    # For the web UI and its tests.
    pkgs.binaryen
    pkgs.chromedriver
    pkgs.chromium
    pkgs.lld
    pkgs.trunk
    (import ./nix/wasm-bindgen-cli.nix { inherit lib pkgs; })
    pkgs.pkg-config
  ]
  ++ bindings.buildInputs;

  languages.rust = {
    enable = true;
    channel = "stable";
    targets = [ "wasm32-unknown-unknown" ];
    components = [
      "rustc"
      "cargo"
      "clippy"
      "rustfmt"
      "rust-analyzer"
      "rust-src"
    ];
  };

  scripts = {
    cluster.exec = ''
      machines=$(mktemp -d /var/tmp/nixsmith-cluster.XXXXXX)
      trap 'rm -rf "$machines"' EXIT
      trap : INT
      mkdir -p "$DEVENV_STATE/cluster"
      echo "Kubernetes: $DEVENV_STATE/cluster/kubeconfig"
      echo "Forgejo:    http://localhost:13000 (nixsmith / only-for-tests)"
      echo "S3:         http://localhost:13900"
      echo "PostgreSQL: postgresql://nixsmith:nixsmith@localhost:15432/nixsmith"
      XDG_RUNTIME_DIR=$machines nix run "path:$DEVENV_ROOT#cluster" -- --output_directory "$DEVENV_STATE/cluster"
    '';
    e2e.exec = ''
      [[ $# -gt 0 ]] || set -- builds cache memory
      for part; do
        nix build --no-link -L "path:$DEVENV_ROOT#checks.x86_64-linux.e2e-$part" || exit
      done
    '';
  };

  tasks = {
    "test:format".exec = "cargo fmt --all -- --check";
    "test:lint".exec = "cargo clippy --workspace --all-targets --locked -- -D warnings";
    "web:build".exec = "cd crates/web && trunk build";
    "test:cargo" = {
      exec = "cargo test --workspace --locked";
      after = [ "web:build" ];
    };
  };

  enterTest = ''
    devenv tasks run test:format test:lint test:cargo
  '';
}
