{
  description = "Disintegrate development shell";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    systems.url = "github:nix-systems/default";
  };

  outputs = { nixpkgs, systems, ... }:
    let
      eachSystem = f: nixpkgs.lib.genAttrs (import systems) (system: f nixpkgs.legacyPackages.${system});
    in {
      devShells = eachSystem (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            rustc
            rustfmt
            clippy
            rust-analyzer
            cargo-edit
            cargo-audit
            pkg-config
            protobuf
          ];

          RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
          PROTOC = "${pkgs.protobuf}/bin/protoc";
        };
      });
    };
}
