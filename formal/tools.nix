let
  pkgs = import (builtins.getFlake (toString ../.)).inputs.nixpkgs {
    system = builtins.currentSystem;
  };
in
{
  java = pkgs.jre_headless;
  inherit (pkgs) tlaps z3;
  # nixpkgs ships tlapm without its PTL backend. Build the translator
  # and LS4 using the compiler compatibility patch from upstream TLAPM.
  ptl = pkgs.stdenv.mkDerivation {
    name = "tlaps-ptl";
    src = pkgs.fetchurl {
      name = "tlapm.tar.gz";
      url = "https://codeload.github.com/tlaplus/tlapm/tar.gz/7f1d135690205487eeeead1c26f71be25bc72eaa";
      hash = "sha256-8roT+g/zdy0+QzuzeC7meqpd8921jaeDByA/dc9APFc=";
    };
    ls4 = pkgs.fetchurl {
      url = "https://codeload.github.com/quickbeam123/ls4/tar.gz/refs/tags/v1.0";
      hash = "sha256-ebvu22y+n0qUnRkpblUdQAcvJydkRuesyjHb+/qhgnI=";
    };
    nativeBuildInputs = [
      pkgs.ocaml
      pkgs.ocamlPackages.findlib
    ];
    buildInputs = [
      pkgs.zlib
      pkgs.ocamlPackages.cmdliner
    ];
    buildPhase = ''
      (
        cd translate
        ocamllex folex.mll
        ocamlyacc foyacc.mly
        ocamlfind ocamlopt -package cmdliner -linkpkg -o translate.bin \
          fotypes.mli fofunctions.ml foyacc.mli folex.ml foyacc.ml main.ml
      )
      tar xzf "$ls4"
      patch -p0 < deps/ls4/ls4.patch
      (cd ls4-1.0/core && cc -c aiger.c && make -j"$NIX_BUILD_CORES")
    '';
    installPhase = ''
      install -Dm755 translate/translate.bin "$out/bin/ptl_to_trp"
      install -Dm755 ls4-1.0/core/ls4 "$out/bin/ls4"
    '';
  };
  jar = builtins.fetchurl {
    url = "https://github.com/tlaplus/tlaplus/releases/download/v1.8.0/tla2tools.jar";
    sha256 = "660e7b331afbf57249801377f8352d12d953c838bf94e1dedd6b4c42bc6766c8";
  };
}
