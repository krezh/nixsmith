{
  lib,
  pkgs,
  workspace,
  postgresql,
  web,
}:

workspace.overrideAttrs (previous: {
  pname = "nixsmith-tests";

  # The tests compile what they need.
  dontCargoBuild = true;
  doCheck = true;
  cargoCheckType = "debug";
  installPhase = "touch $out";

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
  env = previous.env // {
    WEB_DIR = web;
    # Chromium draws no text without any system font.
    FONTCONFIG_FILE = pkgs.makeFontsConf { fontDirectories = [ pkgs.dejavu_fonts ]; };
    postgresqlTestUserOptions = "LOGIN CREATEDB";
    postgresqlExtraSettings = lib.generators.toKeyValue { } (import ./test-database.nix);
  };
  # Chromium writes to its home directory.
  postgresqlTestSetupPost = ''
    export HOME=$TMPDIR
    export DATABASE_URL="postgres:///$PGDATABASE?host=$PGHOST"
  '';
})
