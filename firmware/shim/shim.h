#pragma once

#include "esp_chip_info.h"
#include "esp_ldo_regulator.h"
#include "esp_lcd_hx8394.h"
#include "esp_lcd_touch_gt911.h"
#include "esp_lcd_mipi_dsi.h"
#include "esp_lcd_panel_io.h"
#include "esp_lcd_panel_ops.h"
#include "esp_cache.h"
#include "driver/jpeg_decode.h"

esp_lcd_dpi_panel_config_t rs_hx8394_dpi_config(void);

enum rs_cache_flags {
    RS_CACHE_MSYNC_FLAG_DIR_C2M = ESP_CACHE_MSYNC_FLAG_DIR_C2M,
    RS_CACHE_MSYNC_FLAG_DIR_M2C = ESP_CACHE_MSYNC_FLAG_DIR_M2C,
    RS_CACHE_MSYNC_FLAG_UNALIGNED = ESP_CACHE_MSYNC_FLAG_UNALIGNED,
};

// tusb stuff
#include "tinyusb.h"
#include "tinyusb_default_config.h"
#include "tusb.h"

#define EPNUM_VENDOR_OUT 0x01
#define EPNUM_VENDOR_IN  0x81

enum { ITF_NUM_VENDOR = 0, ITF_NUM_TOTAL };
#define CFG_TOTAL_LEN (TUD_CONFIG_DESC_LEN + TUD_VENDOR_DESC_LEN)

tinyusb_config_t rs_tusb_conf(void);
