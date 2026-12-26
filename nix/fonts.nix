{ lib, pkgs }:

let
  plex = pkgs.ibm-plex.override { families = [ "mono" ]; };
in
pkgs.runCommand "nixsmith-fonts"
  {
    nativeBuildInputs = [ pkgs.woff2 ];
    meta.license = lib.licenses.ofl;
  }
  ''
    mkdir "$out"
    cp "${pkgs.figtree}/share/fonts/truetype/Figtree[wght].ttf" figtree.ttf
    find -L ${plex} -name IBMPlexMono-Regular.ttf -exec cp {} plex-mono-400.ttf \;
    find -L ${plex} -name IBMPlexMono-Medium.ttf -exec cp {} plex-mono-500.ttf \;
    for font in *.ttf; do
      woff2_compress "$font"
    done
    cp *.woff2 "$out"
  ''
