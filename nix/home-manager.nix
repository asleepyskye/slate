self:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.slate;
  toml = pkgs.formats.toml { };
in
{
  options.services.slate = {
    enable = lib.mkEnableOption "the slate touch deck host";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      description = "slate package to run.";
    };

    settings = lib.mkOption {
      type = toml.type;
      default = { };
      description = ''
        contents of ~/.config/slate/config.toml. left empty, slate uses its built-in default
        layout. see software/default-config.toml for the format.
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    xdg.configFile."slate/config.toml" = lib.mkIf (cfg.settings != { }) {
      source = toml.generate "slate-config.toml" cfg.settings;
    };

    systemd.user.services.slate = {
      Unit = {
        Description = "slate touch deck";
        After = [ "pipewire.service" ];
        Wants = [ "pipewire.service" ];
      };
      Service = {
        ExecStart = lib.getExe cfg.package;
        Restart = "on-failure";
        RestartSec = 3;
      };
      Install.WantedBy = [ "default.target" ];
    };
  };
}
