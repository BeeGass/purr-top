{
  description = "purr-top native job monitor";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { nixpkgs, ... }:
    let
      lib = nixpkgs.lib;
      forLinux = lib.genAttrs [ "x86_64-linux" "aarch64-linux" ];
      manifest = lib.importTOML ./Cargo.toml;
      widgetManifest = lib.importTOML ./widget/Cargo.toml;
      extensionId = "purr-top@beegass.github.io";
      src = lib.cleanSourceWith {
        src = ./.;
        filter = path: type: lib.cleanSourceFilter path type &&
          !(builtins.elem (baseNameOf path) [ "target" ".playwright-mcp" "result" ]);
      };
      perSystem = forLinux (system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          # winit and wgpu load several of these at runtime using dlopen.
          libraries = [
            pkgs.wayland
            pkgs.libxkbcommon
            (pkgs.libx11 or pkgs.xorg.libX11)
            (pkgs.libxcursor or pkgs.xorg.libXcursor)
            (pkgs.libxi or pkgs.xorg.libXi)
            (pkgs.libxrandr or pkgs.xorg.libXrandr)
            (pkgs.libxcb or pkgs.xorg.libxcb)
            (pkgs.libxfixes or pkgs.xorg.libXfixes)
            (pkgs.libxrender or pkgs.xorg.libXrender)
            pkgs.vulkan-loader
            pkgs.libGL
          ];
          libraryPath = lib.makeLibraryPath libraries;
        in
        {
          package = pkgs.rustPlatform.buildRustPackage {
            pname = manifest.package.name;
            inherit (manifest.package) version;
            inherit src;
            cargoLock.lockFile = ./Cargo.lock;
            cargoBuildFlags = [ "--package" manifest.package.name ];
            cargoTestFlags = [ "--package" manifest.package.name ];
            nativeBuildInputs = [ pkgs.pkg-config pkgs.makeWrapper ];
            buildInputs = libraries;
            postInstall = ''
              wrapProgram "$out/bin/purr-top" --prefix LD_LIBRARY_PATH : "${libraryPath}"
              install -Dm644 assets/fonts/OFL.txt "$out/share/licenses/purr-top/OFL.txt"
              install -m644 LICENSE assets/fonts/{Apache-2.0,FALLBACK-NOTICES}.txt "$out/share/licenses/purr-top/"
            '';
            meta.mainProgram = "purr-top";
          };

          widget = pkgs.rustPlatform.buildRustPackage {
            pname = widgetManifest.package.name;
            inherit (widgetManifest.package) version;
            inherit src;
            cargoLock.lockFile = ./Cargo.lock;
            cargoBuildFlags = [ "--package" widgetManifest.package.name ];
            cargoTestFlags = [ "--package" widgetManifest.package.name ];
            postInstall = ''
              install -Dm644 LICENSE "$out/share/licenses/purr-top-widget/LICENSE"
              extension="$out/share/gnome-shell/extensions/${extensionId}"
              for file in extension.js metadata.json preview.js stylesheet.css cat.svg; do
                install -Dm644 "gnome/$file" "$extension/$file"
              done
              ln -s "$out/bin/purr-top-widget" "$extension/purr-top-widget"

              examples="$out/share/purr-top/examples"
              install -Dm644 examples/waybar/config.jsonc "$examples/waybar/config.jsonc"
              install -Dm644 examples/waybar/style.css "$examples/waybar/style.css"
              install -Dm644 gnome/cat.svg "$examples/waybar/cat.svg"
              install -Dm644 examples/polybar/config.ini "$examples/polybar/config.ini"
            '';
            passthru.extensionUuid = extensionId;
            meta.mainProgram = "purr-top-widget";
          };

          shell = pkgs.mkShell {
            packages = with pkgs; [
              rustc cargo clippy rustfmt pkg-config nodejs actionlint shellcheck
              (python3.withPackages (ps: [ ps.pyyaml ]))
            ];
            buildInputs = libraries;
            LD_LIBRARY_PATH = libraryPath;
          };
        });
    in
    {
      packages = forLinux (system: {
        default = perSystem.${system}.package;
        inherit (perSystem.${system}) widget;
      });
      devShells = forLinux (system: { default = perSystem.${system}.shell; });
    };
}
