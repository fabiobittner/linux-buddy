# For Nix without flakes. Uses the nixpkgs version that flake.lock names.
let
  inherit ((builtins.fromJSON (builtins.readFile ./flake.lock)).nodes.nixpkgs) locked;
  nixpkgs = fetchTarball {
    url = "https://github.com/${locked.owner}/${locked.repo}/archive/${locked.rev}.tar.gz";
    sha256 = locked.narHash;
  };
in
{
  pkgs ? import nixpkgs { },
}:
pkgs.callPackage ./nix/package.nix { }
// {
  automatic-test = pkgs.callPackage ./nix/automatic-test.nix { };
}
