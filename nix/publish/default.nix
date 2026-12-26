{
  lib,
  pkgs,
  chart,
  images,
}:

let
  version = (lib.importTOML ../../Cargo.toml).workspace.package.version;
in
pkgs.writeShellApplication {
  name = "publish";
  runtimeInputs = [
    pkgs.kubernetes-helm
    pkgs.skopeo
  ];
  text = ''
    if [ $# != 1 ]; then
      echo "usage: publish <registry>/<owner>" >&2
      exit 2
    fi
    target=$1
    config=$(mktemp -d)
    trap 'rm -rf "$config"' EXIT
    export REGISTRY_AUTH_FILE=$config/images.json HELM_REGISTRY_CONFIG=$config/chart.json

    # Only for tests.
    skopeo_options=() login_options=() helm_options=()
    if [ -n "''${PLAIN_HTTP:-}" ]; then
      skopeo_options=(--dest-tls-verify=false)
      login_options=(--tls-verify=false)
      helm_options=(--plain-http)
    fi

    skopeo login "''${login_options[@]}" "''${target%%/*}" \
      --username "$REGISTRY_USER" --password-stdin <<< "$REGISTRY_PASSWORD"
    helm registry login "''${helm_options[@]}" "''${target%%/*}" \
      --username "$REGISTRY_USER" --password-stdin <<< "$REGISTRY_PASSWORD"

    ${lib.concatStrings (
      lib.mapAttrsToList (name: image: ''
        skopeo --tmpdir "$config" --insecure-policy copy "''${skopeo_options[@]}" \
          docker-archive:${image} "docker://$target/nixsmith-${name}:${version}"
      '') images
    )}
    # Last, so that there is never a chart without its images.
    helm push "''${helm_options[@]}" ${chart} "oci://$target/charts"
  '';
}
