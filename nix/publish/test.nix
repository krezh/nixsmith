{
  lib,
  pkgs,
  chart,
  images,
  publish,
}:

let
  version = (lib.importTOML ../../Cargo.toml).workspace.package.version;
  config = pkgs.writeText "registry.json" (
    builtins.toJSON {
      version = "0.1";
      storage.filesystem.rootdirectory = "/build/registry";
      http.addr = "localhost:5000";
      auth.htpasswd = {
        realm = "test";
        path = "/build/passwords";
      };
    }
  );
in
pkgs.runCommand "nixsmith-publish-test"
  {
    nativeBuildInputs = [
      pkgs.apacheHttpd
      pkgs.curl
      pkgs.distribution
      pkgs.kubernetes-helm
      pkgs.skopeo
      publish
    ];
  }
  ''
    export HOME=$TMPDIR PLAIN_HTTP=1 REGISTRY_USER=ci
    htpasswd -Bbc /build/passwords ci only-for-tests
    registry serve ${config} > registry.log 2>&1 &
    curl -s --retry 20 --retry-connrefused --retry-delay 1 -o /dev/null http://localhost:5000/v2/

    if REGISTRY_PASSWORD=wrong publish localhost:5000/krezh; then
      echo "publishing worked with a wrong password" >&2
      exit 1
    fi
    REGISTRY_PASSWORD=only-for-tests publish localhost:5000/krezh

    for image in ${toString (lib.attrNames images)}; do
      skopeo inspect --tls-verify=false --creds ci:only-for-tests \
        docker://localhost:5000/krezh/nixsmith-$image:${version} > /dev/null
    done
    helm pull oci://localhost:5000/krezh/charts/nixsmith --version ${version} \
      --plain-http --username ci --password only-for-tests
    cmp nixsmith-${version}.tgz ${chart}
    touch "$out"
  ''
