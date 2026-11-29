#include "shim.h"

esp_lcd_dpi_panel_config_t rs_hx8394_dpi_config(void) {
    esp_lcd_dpi_panel_config_t cfg =
        HX8394_720_1280_PANEL_30HZ_DPI_CONFIG(LCD_COLOR_PIXEL_FORMAT_RGB565);
    cfg.num_fbs = 2;
    return cfg;
}

static const tusb_desc_device_t desc_device = {
    .bLength            = sizeof(tusb_desc_device_t),
    .bDescriptorType    = TUSB_DESC_DEVICE,
    .bcdUSB             = 0x0200,
    .bDeviceClass       = TUSB_CLASS_VENDOR_SPECIFIC,
    .bDeviceSubClass    = 0x00,
    .bDeviceProtocol    = 0x00,
    .bMaxPacketSize0    = CFG_TUD_ENDPOINT0_SIZE,
    .idVendor           = 0x303A,
    .idProduct          = 0x4001,
    .bcdDevice          = 0x0100,
    .iManufacturer      = 0x01,
    .iProduct           = 0x02,
    .iSerialNumber      = 0x03,
    .bNumConfigurations = 0x01,
};

static const uint8_t desc_fs_cfg[] = {
    TUD_CONFIG_DESCRIPTOR(1, ITF_NUM_TOTAL, 0, CFG_TOTAL_LEN, 0x00, 100),
    TUD_VENDOR_DESCRIPTOR(ITF_NUM_VENDOR, 4, EPNUM_VENDOR_OUT, EPNUM_VENDOR_IN, 64),
};

static const uint8_t desc_hs_cfg[] = {
    TUD_CONFIG_DESCRIPTOR(1, ITF_NUM_TOTAL, 0, CFG_TOTAL_LEN, 0x00, 100),
    TUD_VENDOR_DESCRIPTOR(ITF_NUM_VENDOR, 4, EPNUM_VENDOR_OUT, EPNUM_VENDOR_IN, 512),
};

static const char *desc_str[] = {
    (char[]){0x09, 0x04},   // en-US
    "vulpe systems",
    "usb display",
    "000000",
    "Vendor Bulk",
};

// we do this in C rather than on the rust side because
// the strings are a pain in the ass to declare in rust
// this should stay the same anyways, so it's fine
tinyusb_config_t rs_tusb_conf(void) {
    tinyusb_desc_config_t desc = {
        .device            = &desc_device,
        .string            = desc_str,
        .string_count      = 5,
        .full_speed_config = desc_fs_cfg,
        .high_speed_config = desc_hs_cfg,
    };
    tinyusb_config_t tusb_cfg = TINYUSB_DEFAULT_CONFIG();
    tusb_cfg.descriptor = desc;
    return tusb_cfg;
}
