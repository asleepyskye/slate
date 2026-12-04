{
  description = "flake for esp-slate";

  inputs = {
    nixpkgs.url = "https://channels.nixos.org/nixpkgs-unstable/nixexprs.tar.xz";
    parts.url = "github:hercules-ci/flake-parts";
    systems.url = "github:nix-systems/default";
    # rust
    d2n.url = "github:nix-community/dream2nix";
    d2n.inputs.nixpkgs.follows = "nixpkgs";
    nci.url = "github:90-008/nix-cargo-integration";
    nci.inputs.parts.follows = "parts";
    nci.inputs.nixpkgs.follows = "nixpkgs";
    nci.inputs.dream2nix.follows = "d2n";
    nci.inputs.treefmt.follows = "treefmt";
    nci.inputs.rust-overlay.follows = "rust-overlay";
    rust-overlay.url = "github:oxalica/rust-overlay";
    rust-overlay.inputs.nixpkgs.follows = "nixpkgs";
    # esp
    nixpkgs-esp.url = "https://releases.nixos.org/nixpkgs/nixpkgs-26.11pre1078010.b6c98e9e6633/nixexprs.tar.xz";
    esp-dev.url = "github:mirrexagon/nixpkgs-esp-dev";
    # misc
    treefmt.url = "github:numtide/treefmt-nix";
    treefmt.inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs =
    inp:
    inp.parts.lib.mkFlake { inputs = inp; } {
      systems = import inp.systems;
      flake = {
        homeManagerModules.default = import ./nix/home-manager.nix inp.self;
        nixosModules.default = import ./nix/nixos.nix;
      };
      imports = [
        inp.nci.flakeModule
        inp.treefmt.flakeModule
      ];
      perSystem =
        {
          config,
          pkgs,
          system,
          ...
        }:
        let
          pkgsEsp = import inp.nixpkgs-esp {
            inherit system;
            overlays = [
              inp.rust-overlay.overlays.default
              inp.esp-dev.overlays.default
              (final: prev: {
                python310 = prev.python314;
              })
            ];
            config.permittedInsecurePackages = [
              "python3.14-ecdsa-0.19.2"
            ];
          };
          esp-idf = pkgsEsp.esp-idf-full.override {
            rev = "v5.5.2";
            toolsToInclude = [
              "riscv32-esp-elf"
              "openocd-esp32"
              "esp-rom-elfs"
              "esp-clang"
            ];
          };
        in
        {
          _module.args.pkgs = import inp.nixpkgs {
            inherit system;
            overlays = [
              inp.rust-overlay.overlays.default
            ];
          };
          nci = {
            toolchainConfig = ./rust-toolchain.toml;
            projects."esp-slate" = {
              path = inp.self;
              export = true;
            };
            crates.software.export = false;
          };

          packages.default =
            let
              toolchain = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
              rustPlatform = pkgs.makeRustPlatform {
                cargo = toolchain;
                rustc = toolchain;
              };
            in
            rustPlatform.buildRustPackage {
              pname = "slate";
              version = "0.1.0";
              src = pkgs.lib.fileset.toSource {
                root = ./.;
                fileset = pkgs.lib.fileset.unions [
                  ./Cargo.toml
                  ./Cargo.lock
                  ./lib
                  ./software
                  ./widgets
                  ./plugin-api
                ];
              };
              cargoLock = {
                lockFile = ./Cargo.lock;
                allowBuiltinFetchGit = true;
              };
              cargoBuildFlags = [
                "-p"
                "software"
              ];
              doCheck = false;
              nativeBuildInputs = [
                pkgs.pkg-config
                pkgs.makeWrapper
              ];
              buildInputs = with pkgs; [
                wayland
                libxkbcommon
                aws-lc
                zstd
              ];
              postInstall = ''
                wrapProgram $out/bin/slate \
                  --prefix LD_LIBRARY_PATH : ${
                    pkgs.lib.makeLibraryPath [
                      pkgs.vulkan-loader
                      pkgs.wayland
                      pkgs.libxkbcommon
                    ]
                  } \
                  --suffix PATH : ${
                    pkgs.lib.makeBinPath [
                      pkgs.pipewire
                      pkgs.wireplumber
                    ]
                  }
              '';
              meta.mainProgram = "slate";
              meta.license = pkgs.lib.licenses.agpl3Plus;
            };
          treefmt = {
            projectRootFile = "flake.nix";
            programs.nixfmt.enable = true;
            programs.rustfmt.enable = true;
          };

          devShells.default = pkgs.mkShell {
            inputsFrom = [
              config.nci.outputs."esp-slate".devShell
            ];
            buildInputs = with pkgs; [
              wayland
              libxkbcommon
              libGL
              vulkan-loader
              pkg-config
              dbus
              pipewire
              wireplumber
            ];
            shellHook = ''
              export LD_LIBRARY_PATH=${
                pkgs.lib.makeLibraryPath [
                  pkgs.wayland
                  pkgs.libxkbcommon
                  pkgs.libGL
                  pkgs.vulkan-loader
                ]
              }:$LD_LIBRARY_PATH
            '';
          };

          devShells.firmware = pkgsEsp.mkShell {
            buildInputs = with pkgsEsp; [
              (rust-bin.fromRustupToolchainFile ./firmware/rust-toolchain.toml)
              esp-idf
              espflash
              ldproxy
              cmake
              ninja
              pkg-config
              python314
            ];
            shellHook = ''
              export LIBCLANG_PATH="${pkgsEsp.libclang.lib}/lib"
              export ESP_IDF_TOOLS_INSTALL_DIR=fromenv
              export ESP_IDF_VERSION=5.5.2
              export MCU=esp32p4
            '';
          };
        };
    };
}
