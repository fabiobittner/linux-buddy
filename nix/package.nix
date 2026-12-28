{
  lib,
  aws-lc,
  rustPlatform,
  pkg-config,
  wrapGAppsHook4,
  gtk4,
  libadwaita,
  onnxruntime,
  pipewire,
  sherpa-onnx,
}:
let
  extension = "lucilius@fabio-totti-05.gitlab.io";
  inherit (lib.importTOML ../Cargo.toml) dependencies;
  speechVersion = lib.removePrefix "=" dependencies.sherpa-onnx.version;
in
# The app would crash with any other version, because the library's data layout changes.
assert lib.assertMsg (
  sherpa-onnx.version == speechVersion
) "Lucilius Jr. needs sherpa-onnx ${speechVersion}, but this nixpkgs has ${sherpa-onnx.version}.";
rustPlatform.buildRustPackage {
  pname = "lucilius";
  version = (lib.importTOML ../Cargo.toml).package.version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../clippy.toml
      ../data
      ../examples
      ../extension
      ../src
    ];
  };
  cargoLock.lockFile = ../Cargo.lock;

  nativeBuildInputs = [
    pkg-config
    wrapGAppsHook4
  ];
  buildInputs = [
    aws-lc # the TLS library
    gtk4
    libadwaita
    onnxruntime
    sherpa-onnx
  ];
  env.SHERPA_ONNX_LIB_DIR = "${lib.getLib sherpa-onnx}/lib";

  # The tests run in the dev shell. Here they would compile everything a second time.
  doCheck = false;

  postInstall = ''
    # GNOME ignores an app whose command it can't find, and its services don't search every profile.
    substituteInPlace data/io.gitlab.fabio_totti_05.Lucilius.desktop \
      --replace-fail "Exec=lucilius" "Exec=$out/bin/lucilius"
    install -Dm644 data/io.gitlab.fabio_totti_05.Lucilius.desktop -t $out/share/applications
    install -Dm644 data/io.gitlab.fabio_totti_05.Lucilius.svg -t $out/share/icons/hicolor/scalable/apps
    install -Dm644 extension/* -t $out/share/gnome-shell/extensions/${extension}
  '';
  # The microphone and the loudspeaker are used through pw-cat.
  preFixup = ''
    gappsWrapperArgs+=(--prefix PATH : ${lib.makeBinPath [ pipewire ]})
  '';

  meta = {
    description = "Hold a key, ask out loud, and an arrow shows you where to click";
    license = lib.licenses.gpl3Plus;
    mainProgram = "lucilius";
    platforms = [
      "x86_64-linux"
      "aarch64-linux"
    ];
  };
}
