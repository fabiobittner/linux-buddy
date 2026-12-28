# Runs every feature by itself in a desktop that nobody sees. See docs/automatic-test.md.
{
  lib,
  callPackage,
  writeShellApplication,
  python3,
  adwaita-icon-theme,
  at-spi2-core,
  dbus,
  glib,
  gnome-control-center,
  gnome-shell,
  gsettings-desktop-schemas,
  gtk4,
  mutter,
  pipewire,
  wireplumber,
  xdg-desktop-portal,
  xdg-desktop-portal-gnome,
  zenity,
}:
let
  app = (callPackage ./package.nix { }).overrideAttrs (old: {
    pname = "lucilius-with-test-tools";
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
  python = python3.withPackages (packages: [
    packages.jeepney
    packages.pillow
  ]);
  shared = [
    app
    adwaita-icon-theme
    at-spi2-core
    dbus
    gnome-control-center
    gnome-shell
    gsettings-desktop-schemas
    gtk4
    mutter
    xdg-desktop-portal
    xdg-desktop-portal-gnome
  ];
  scripts = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../tests/automatic
      ../data/test-screen.png
    ];
  };
in
writeShellApplication {
  name = "lucilius-automatic-test";
  runtimeInputs = [
    dbus
    glib
    gnome-shell
    pipewire
    wireplumber
    zenity
  ];
  text = ''
    export LUCILIUS_TEST_APP=${app}/bin/lucilius
    export LUCILIUS_TEST_EXAMPLES=${app}/libexec
    export LUCILIUS_TEST_DATA_DIRS=${
      lib.concatMapStringsSep ":" (
        package: "${package}/share:${glib.getSchemaDataDirPath package}"
      ) shared
    }
    export LUCILIUS_TEST_PORTALS=${xdg-desktop-portal-gnome}/share/xdg-desktop-portal/portals
    export LUCILIUS_TEST_PORTAL=${xdg-desktop-portal}/libexec/xdg-desktop-portal
    export LUCILIUS_TEST_PORTAL_GNOME=${xdg-desktop-portal-gnome}/libexec/xdg-desktop-portal-gnome
    export LUCILIUS_TEST_BUS_CONFIG=${dbus}/share/dbus-1/session.conf
    exec ${python}/bin/python3 ${scripts}/tests/automatic/run.py "$@"
  '';
}
