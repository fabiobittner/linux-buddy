{
  description = "Hold a key, ask out loud, and an arrow shows you where to click";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllSystems (pkgs: {
        default = pkgs.callPackage ./nix/package.nix { };
        automatic-test = pkgs.callPackage ./nix/automatic-test.nix { };
        dev-window = pkgs.callPackage ./nix/desktop.nix { } {
          name = "linux-buddy-dev-window";
          script = "tests/dev/window.py";
        };
      });

      # Installs the app and its GNOME extension for every user.
      nixosModules.default =
        { pkgs, ... }:
        {
          environment.systemPackages = [ self.packages.${pkgs.stdenv.hostPlatform.system}.default ];
        };

      devShells = forAllSystems (
        pkgs:
        let
          tools = with pkgs; [
            biome
            cargo
            cargo-deny
            check-jsonschema
            gitleaks
            gitlint
            glab
            just
            markdownlint-cli2
            nixfmt
            prek
            reuse
            ruff
            rumdl
            rustc
            rustfmt
            yamllint
          ];
        in
        {
          default = pkgs.mkShell {
            inputsFrom = [ self.packages.${pkgs.stdenv.hostPlatform.system}.default ];
            packages = tools ++ [
              pkgs.cargo-llvm-cov
              pkgs.clippy
            ];
            SHERPA_ONNX_LIB_DIR = "${pkgs.lib.getLib pkgs.sherpa-onnx}/lib";
            # The coverage tools have to match the compiler.
            LLVM_COV = "${pkgs.rustc.llvmPackages.llvm}/bin/llvm-cov";
            LLVM_PROFDATA = "${pkgs.rustc.llvmPackages.llvm}/bin/llvm-profdata";
          };
          # Without the libraries of the app, so that the pipeline downloads less.
          lint = pkgs.mkShellNoCC { packages = tools; };
        }
      );
    };
}
