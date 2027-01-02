# A tool that runs a Python script with everything that a GNOME desktop of its own needs, see
# tests/automatic/desktop.py.
{
  lib,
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
{
  name,
  # The path of the script. One inside the repository can also be relative.
  script,
  # Packages that the desktop shows as installed.
  apps ? [ ],
  # More lines for the shell.
  setup ? "",
}:
let
  python = python3.withPackages (packages: [
    packages.jeepney
    packages.pillow
  ]);
  shared = apps ++ [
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
in
writeShellApplication {
  inherit name;
  runtimeInputs = [
    dbus
    glib
    gnome-shell
    pipewire
    wireplumber
    zenity
  ];
  text = ''
    ${setup}
    export CRESCO_TEST_DATA_DIRS=${
      lib.concatMapStringsSep ":" (
        package: "${package}/share:${glib.getSchemaDataDirPath package}"
      ) shared
    }
    export CRESCO_TEST_PORTALS=${xdg-desktop-portal-gnome}/share/xdg-desktop-portal/portals
    export CRESCO_TEST_PORTAL=${xdg-desktop-portal}/libexec/xdg-desktop-portal
    export CRESCO_TEST_PORTAL_GNOME=${xdg-desktop-portal-gnome}/libexec/xdg-desktop-portal-gnome
    export CRESCO_TEST_BUS_CONFIG=${dbus}/share/dbus-1/session.conf
    exec ${python}/bin/python3 ${script} "$@"
  '';
}
