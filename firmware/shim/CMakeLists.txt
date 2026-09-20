idf_component_register(
    SRCS "shim.c"
    INCLUDE_DIRS "."
    REQUIRES esp_lcd esp_lcd_hx8394 esp_lcd_touch_gt911 esp_driver_gpio esp_mm esp_driver_jpeg esp_tinyusb
)
