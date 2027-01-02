# Runs every feature by itself in a desktop that nobody sees. See docs/automatic-test.md.
{
  lib,
  callPackage,
}:
let
  app = (callPackage ./package.nix { }).overrideAttrs (old: {
    pname = "cresco-with-test-tools";
    postInstall = old.postInstall + ''
      for tool in compare listen speak; do
        install -Dm755 target/*/release/examples/$tool -t $out/libexec
      done
    '';
    cargoBuildFlags = [
      "--bins"
      "--examples"
    ];
  });
  scripts = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../tests/automatic
      ../data/test-screen.png
    ];
  };
in
callPackage ./desktop.nix { } {
  name = "cresco-automatic-test";
  script = "${scripts}/tests/automatic/run.py";
  apps = [ app ];
  setup = ''
    export CRESCO_TEST_APP=${app}/bin/cresco
    export CRESCO_TEST_EXAMPLES=${app}/libexec
  '';
}
