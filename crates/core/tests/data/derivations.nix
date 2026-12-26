# The .drv files next to this one come from here, by `nix-instantiate derivations.nix`.
let
  make =
    name: more:
    derivation (
      {
        inherit name;
        system = "x86_64-linux";
        builder = "/bin/sh";
      }
      // more
    );
  fixed =
    mode: algorithm: hash:
    make "${mode}-${algorithm}" {
      outputHashMode = mode;
      outputHashAlgo = algorithm;
      outputHash = hash;
    };
in
make "program" {
  __structuredAttrs = true;
  outputs = [
    "out"
    "doc"
  ];
  library = make "library" {
    outputs = [
      "out"
      "dev"
    ];
    text = "a\n\"b\"\t\\";
  };
  flat = fixed "flat" "sha256" (builtins.hashString "sha256" "flat");
  recursive = fixed "recursive" "sha256" (builtins.hashString "sha256" "recursive");
  old = fixed "recursive" "sha1" (builtins.hashString "sha1" "old");
}
