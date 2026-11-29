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
    # esp
    esp-dev.url = "github:mirrexagon/nixpkgs-esp-dev";
    # misc
    treefmt.url = "github:numtide/treefmt-nix";
    treefmt.inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs =
    inp:
    inp.parts.lib.mkFlake { inputs = inp; } {
      systems = import inp.systems;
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
          esp-idf =
            (pkgs.esp-idf-full.override {
              rev = "v6.1";
              sha256 = "sha256-6+mPhof81Yrre8CFar33ufzmPHedSnVfTG5G9A6MbYM=";
              toolsToInclude = [
                "riscv32-esp-elf"
                "openocd-esp32"
                "esp-rom-elfs"
                "esp-clang"
              ];
              extraPythonPackages = ps: [ ps.rich-click ];
            }).overrideAttrs
              (old: {
                postPatch = (old.postPatch or "") + ''
                  sed -i '/^esp-idf-sbom$/d; /^idf_drivers_gdb$/d' tools/requirements/requirements.core.txt
                '';
              });
        in
        {
          _module.args.pkgs = import inp.nixpkgs {
            inherit system;
            overlays = [
              inp.esp-dev.overlays.default
              (final: prev: {
                python310 = prev.python314;
              })
            ];
            config.permittedInsecurePackages = [
              "python3.14-ecdsa-0.19.2"
            ];
          };
          nci = {
            toolchainConfig = ./rust-toolchain.toml;
            projects."esp-slate" = {
              path = inp.self;
              export = true;
            };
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

              esp-idf
              espflash
              ldproxy
              cmake
              ninja
              pkg-config
              python314
            ];
            shellHook = ''
              export LD_LIBRARY_PATH=${pkgs.lib.makeLibraryPath [ pkgs.wayland pkgs.libxkbcommon pkgs.libGL ]}:$LD_LIBRARY_PATH
              export LIBCLANG_PATH="${pkgs.libclang.lib}/lib"
              export ESP_IDF_TOOLS_INSTALL_DIR=fromenv
              export ESP_IDF_VERSION=6.1
              export MCU=esp32p4
            '';
          };
        };
    };
}
