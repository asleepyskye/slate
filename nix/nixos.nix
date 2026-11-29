{ config, lib, ... }:
{
  options.hardware.slate.enable = lib.mkEnableOption "user access to the slate usb device";

  config = lib.mkIf config.hardware.slate.enable {
    services.udev.extraRules = ''
      SUBSYSTEM=="usb", ATTRS{idVendor}=="303a", ATTRS{idProduct}=="4001", TAG+="uaccess"
    '';
  };
}
