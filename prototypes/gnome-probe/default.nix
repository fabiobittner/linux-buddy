# Used by install.sh on NixOS, where gjs and GTK are not on the default path.
{
  pkgs ? import <nixpkgs> { },
}:
pkgs.stdenv.mkDerivation {
  name = "buddy-probe";
  src = pkgs.lib.fileset.toSource {
    root = ./.;
    fileset = pkgs.lib.fileset.unions [
      ./probe.js
      ./xwayland.js
    ];
  };
  nativeBuildInputs = [
    pkgs.wrapGAppsHook4
    pkgs.gobject-introspection
  ];
  buildInputs = [
    pkgs.gjs
    pkgs.gtk4
    pkgs.gtk3
  ];
  installPhase = ''
    install -Dm644 -t $out/share/buddy-probe probe.js xwayland.js
    mkdir -p $out/bin
    cat > $out/bin/buddy-probe <<EOF
    #!${pkgs.runtimeShell}
    exec ${pkgs.gjs}/bin/gjs -m $out/share/buddy-probe/probe.js "\$@"
    EOF
    chmod +x $out/bin/buddy-probe
  '';
  preFixup = ''
    gappsWrapperArgs+=(--prefix PATH : ${pkgs.lib.makeBinPath [ pkgs.gjs ]})
  '';
}
