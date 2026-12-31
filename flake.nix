{
  description = "Development shell and tasks for veyveytool";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { nixpkgs, rust-overlay, ... }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs {
        inherit system;
        overlays = [ rust-overlay.overlays.default ];
      };
      inherit (pkgs) lib;

      # mise.toml names the Rust version for every system and for CI. A version
      # newer than the locked rust-overlay needs `nix flake update rust-overlay`.
      pinned = (lib.importTOML ./mise.toml).tools.rust;
      rust = pkgs.rust-bin.fromRustupToolchain {
        channel = pinned.version;
        profile = "minimal";
        components = pinned.components ++ [
          "rust-analyzer"
          "rust-src"
        ];
        inherit (pinned) targets;
      };

      # Builds the overlay DLL for Rust's x86_64-pc-windows-gnu target, which
      # uses the msvcrt C runtime.
      mingw = pkgs.pkgsCross.mingw-msvcrt-x86_64;

      # `nix run .#dev` does what `mise run dev` does in the shell below. The
      # tasks are only in mise.toml, so there's one list of them.
      app = name: task: {
        type = "app";
        meta.description = task.description or "mise run ${name}";
        program = lib.getExe (
          pkgs.writeShellApplication {
            name = "veyveytool-" + lib.replaceStrings [ ":" ] [ "-" ] name;
            runtimeInputs = [ pkgs.git ];
            text = ''
              root=$(git rev-parse --show-toplevel)
              export MISE_TRUSTED_CONFIG_PATHS="$root"
              exec nix develop "$root" --command mise run ${lib.escapeShellArg name} "$@"
            '';
          }
        );
      };
      tasks = lib.mapAttrs app (lib.importTOML ./mise.toml).tasks;

      # In the shell, `veyveytool dev` and the like run this checkout's code.
      command = pkgs.writeShellScriptBin "veyveytool" ''
        root=$(git rev-parse --show-toplevel) || exit
        exec cargo run --quiet --locked --manifest-path "$root/Cargo.toml" -- "$@"
      '';
    in
    {
      apps.${system} = tasks // {
        default = tasks.run;
      };

      devShells.${system}.default = pkgs.mkShell {
        packages = [
          command
          rust
          pkgs.jq
          pkgs.mise
          pkgs.pkg-config
        ];

        buildInputs = [
          pkgs.fontconfig
          pkgs.libxcb
          pkgs.libxkbcommon
          pkgs.udev
        ];

        # The MinGW compiler and its libraries. In these two lists, and with
        # strictDeps, they stay out of CC and the search paths for Linux builds.
        strictDeps = true;
        depsBuildTarget = [ mingw.stdenv.cc ];
        depsTargetTarget = [
          mingw.windows.mcfgthreads
          mingw.windows.pthreads
        ];

        env = {
          # mise runs the project's tasks with the Rust from this shell instead
          # of installing its own.
          MISE_DISABLE_TOOLS = "rust";

          # The app opens these libraries by name while it runs. With their
          # paths in the binary, it also starts outside this shell, for example
          # from a global hotkey.
          NIX_LDFLAGS = "-rpath ${
            lib.makeLibraryPath [
              pkgs.vulkan-loader
              pkgs.wayland
            ]
          }";

          # Without these, the DLL's C and C++ dependencies would be built with
          # CC, the Linux compiler.
          CC_x86_64_pc_windows_gnu = "x86_64-w64-mingw32-gcc";
          CXX_x86_64_pc_windows_gnu = "x86_64-w64-mingw32-g++";
          AR_x86_64_pc_windows_gnu = "x86_64-w64-mingw32-ar";

          # crates/overlay-host/build.rs links libwinpthread, but nixpkgs' MinGW
          # GCC gets its threads from mcfgthread. Link that statically as well,
          # so that the DLL needs no other files next to the game. The system
          # libraries after it are what it uses itself, and have to follow it.
          NIX_LDFLAGS_FOR_TARGET = toString [
            "-l:libmcfgthread.a"
            "-lntdll"
            "-lmingwex"
            "-lmsvcrt"
            "-lkernel32"
          ];
        };
      };

      formatter.${system} = pkgs.nixfmt-tree;
    };
}
