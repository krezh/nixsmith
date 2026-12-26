{ lib, pkgs }:

let
  version = (lib.importTOML ../Cargo.toml).workspace.package.version;
in
pkgs.runCommand "nixsmith-chart-${version}.tgz"
  {
    nativeBuildInputs = [ pkgs.kubernetes-helm ];
    meta.license = lib.licenses.agpl3Only;
  }
  ''
    export HOME=$TMPDIR
    cp -r ${../deploy/chart} nixsmith
    for values in ${../tests/chart}/*.yaml; do
      helm lint --strict nixsmith --values "$values"
      helm template nixsmith nixsmith --namespace nixsmith --values "$values" > /dev/null
    done
    if helm template nixsmith nixsmith > /dev/null 2> problem; then
      echo "the chart accepts missing settings" >&2
      exit 1
    fi
    grep publicUrl problem
    helm package nixsmith --version ${version} --app-version ${version}
    mv *.tgz "$out"
  ''
