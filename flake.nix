{
  description = "Nix shell for Rust `spyland` development";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  inputs.crane.url = "github:ipetkov/crane";
  inputs.flake-utils.url = "github:numtide/flake-utils";

  outputs =
    {
      nixpkgs,
      crane,
      flake-utils,
      ...
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      mkRust = pkgs: import ./res/nix/crane.nix { inherit pkgs crane; };
    in
    flake-utils.lib.eachSystem systems (
      system:
      let
        pkgs = nixpkgs.legacyPackages.${system};
        rust = mkRust pkgs;
        devShell = import ./res/nix/dev-shell.nix { inherit pkgs; };
      in
      {
        packages = rust.packages;
        checks = rust.checks;
        apps = rust.apps;
        devShells.default = devShell;
      }
    )
    // {
      homeManagerModules.default =
        { pkgs, ... }:
        let
          rust = mkRust pkgs;
        in
        {
          imports = [ ./res/nix/hm.nix ];
          _module.args.defaultPkg = rust.packages.cli;
        };
      nixosModules.default =
        { pkgs, ... }:
        let
          rust = mkRust pkgs;
        in
        {
          imports = [ ./res/nix/module.nix ];
          _module.args = {
            defaultDaemonPkg = rust.packages.daemon;
            defaultCliPkg = rust.packages.cli;
            defaultNiriPkg = rust.packages.niri;
          };
        };
    };
}
