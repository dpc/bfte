let
  pkgs = import (builtins.getFlake (toString ../.)).inputs.nixpkgs {
    system = builtins.currentSystem;
  };
in
{
  java = pkgs.jre_headless;
  inherit (pkgs) tlaps z3;
  jar = builtins.fetchurl {
    url = "https://github.com/tlaplus/tlaplus/releases/download/v1.8.0/tla2tools.jar";
    sha256 = "660e7b331afbf57249801377f8352d12d953c838bf94e1dedd6b4c42bc6766c8";
  };
}
