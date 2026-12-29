{
  lib,
  pkgs,
  config,
  defaultPkg,
  ...
}:

let
  inherit (lib)
    mkEnableOption
    mkIf
    mkOption
    types
    ;

  cfg = config.programs.spyland;

  toml = pkgs.formats.toml { };
  configToml = toml.generate "config.toml" {
    frontend.cli = cfg.settings;
  };

  wrappedPackage = pkgs.symlinkJoin {
    name = "spyland-wrapped";

    paths = [ cfg.package ];

    nativeBuildInputs = [ pkgs.makeWrapper ];

    postBuild = ''
            wrapProgram $out/bin/spyland \
      	--set-default SPYLAND_CONFIG ${configToml}
    '';
  };
in
{
  options.programs.spyland = {
    enable = mkEnableOption "The spyland command-line interface";

    package = mkOption {
      type = types.package;
      default = defaultPkg;
      defaultText = "The flake's CLI package";
      description = "Package providing the spyland (CLI) executable.";
    };

    settings = mkOption {
      type = types.attrsOf types.anything;
      default = { };
      description = "Configuration for spyland CLI; sets `frontend.cli` section in TOML configuration.";
    };
  };

  config = mkIf cfg.enable {
    home.packages = [ wrappedPackage ];
  };
}
